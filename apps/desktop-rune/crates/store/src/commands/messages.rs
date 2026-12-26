//! Messages to the agent, the queue they wait in, and stopping what it does.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};

use super::{DISPATCH, command, dispatch, finished, some};
use crate::lanes::{self, Job};
use crate::model::{Attachment, ModelSelection, Subagent, Thread};
use crate::wire::{Id, Timestamp, new_id};
use crate::{Done, Store};

/// What happens to a message sent while a run is at work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SendMode {
    /// The server decides: it steers when the provider can, and queues otherwise.
    #[default]
    Auto,
    /// Waits for the run to end.
    Queue,
    /// Joins the run.
    Steer,
    /// Stops the run and starts over with this.
    Restart,
    /// Starts a run at once.
    Start,
}

/// A message to send. Build it from [`NewMessage::text`] and set what else applies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewMessage {
    pub text: String,
    /// Already stored on the server.
    pub attachments: Vec<Attachment>,
    /// Structured context such as mentions and pasted reviews: `version` and `records`.
    pub context: Option<Value>,
    pub mode: SendMode,
    /// The model to use from this message on. None keeps the thread's.
    pub model_selection: Option<ModelSelection>,
    /// What to title an untitled thread after.
    pub title_seed: Option<String>,
    /// The thread and plan this asks to carry out.
    pub source_plan: Option<(Id, Id)>,
    /// Carries on with a run that was cut off. The text may be empty then.
    pub continues_run: Option<Id>,
    /// Starts a new provider session. Needs the server's `freshContext` capability.
    pub fresh_context: bool,
    /// The message's id, when attachments were stored under it. None picks one.
    pub id: Option<Id>,
}

impl NewMessage {
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }
}

/// A message on its way, for the timeline to show meanwhile.
#[derive(Clone, Debug, PartialEq)]
pub struct SendingMessage {
    pub id: Id,
    pub text: String,
    pub attachments: Vec<Attachment>,
    pub context: Option<Value>,
    pub sent_at: Timestamp,
    /// It will wait in the queue rather than show in the timeline.
    pub queued: bool,
}

/// A local send that goes straight into the conversation. Waiting in the queue does not count.
pub struct MessageSending(pub ThreadRef);

/// Shows a message until the thread has it, and wraps `done` to take it back when it fails.
pub(super) fn show_sending(
    app: &mut App,
    thread: &ThreadRef,
    message: SendingMessage,
    done: impl Done,
) -> impl Done {
    let id = message.id.clone();
    app.get_mut::<Store>().sending.entry(thread.clone()).or_default().push(message);
    let thread = thread.clone();
    move |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
        let store = app.get_mut::<Store>();
        // An open thread drops it when the message arrives, which may be after this.
        let waits =
            result.is_ok() && store.detail(&thread).is_some_and(|it| it.message(&id).is_none());
        if !waits && let Some(sending) = store.sending.get_mut(&thread) {
            sending.retain(|message| message.id != id);
            if sending.is_empty() {
                store.sending.remove(&thread);
            }
        }
        done(app, tx, result);
    }
}

/// Sends a message and returns its id. [`Store::sending`] has it until the thread does. A dropped
/// connection does not lose it: it goes out again, once, when the server is back.
pub fn send_message(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    message: NewMessage,
    done: impl Done,
) -> Id {
    let id = message.id.clone().unwrap_or_else(new_id);
    let fields = message_fields(&id, &message);
    let sending = SendingMessage {
        id: id.clone(),
        text: message.text,
        attachments: message.attachments,
        context: message.context,
        sent_at: Timestamp::now(),
        queued: message.mode == SendMode::Queue,
    };
    if !sending.queued && lanes::is_connected(app, &thread.environment) {
        app.emit(tx, MessageSending(thread.clone()));
    }
    let done = show_sending(app, thread, sending, done);
    let payload = command(thread, "message.dispatch", fields);
    let job = Job::new(DISPATCH, payload, finished(done)).lasting();
    lanes::send(app, tx, thread, job, None::<fn(&mut Thread, Timestamp, bool)>);
    id
}

pub(crate) fn message_fields(id: &Id, message: &NewMessage) -> Value {
    let empty = message.text.trim().is_empty() && message.attachments.is_empty();
    let text = match message.continues_run {
        // Older servers send the text as it is; newer ones drop it.
        Some(_) if empty => "Continue where you left off.",
        _ => &message.text,
    };
    let (dispatch, intent) = match message.mode {
        SendMode::Auto => ("start_immediately", Some("auto")),
        SendMode::Steer => ("start_immediately", Some("steer")),
        SendMode::Restart => ("start_immediately", Some("restart")),
        SendMode::Start => ("start_immediately", None),
        SendMode::Queue => ("queue_after_active", None),
    };
    let plan = message.source_plan.as_ref();
    some(json!({
        "createdBy": "user",
        "creationSource": "web",
        "messageId": id,
        "text": text,
        "attachments": message.attachments,
        "context": message.context,
        "titleSeed": message.title_seed,
        "modelSelection": message.model_selection,
        "sourcePlanRef": plan.map(|(thread, plan)| json!({ "threadId": thread, "planId": plan })),
        "manualContinuationOfRunId": message.continues_run,
        "freshContext": message.fresh_context.then_some(true),
        "deliveryIntent": intent,
        "dispatchMode": { "type": dispatch },
    }))
}

/// Stops the agent. Naming the run holds the queue behind it until [`resume_queue`]; without one,
/// everything the thread does stops, background work included.
pub fn interrupt(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    run: Option<&str>,
    done: impl Done,
) {
    match run {
        Some(run) => {
            let fields = json!({ "runId": run, "holdQueue": true });
            dispatch(app, tx, thread, "run.interrupt", fields, done);
        }
        None => dispatch(app, tx, thread, "thread.stop", json!({}), done),
    }
}

/// Stops a subagent, and its own thread when it has one here.
pub fn stop_subagent(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    subagent: &Subagent,
    done: impl Done,
) {
    let fields = json!({ "runId": subagent.run_id, "subagentId": subagent.id });
    let child = subagent.child_thread_id.clone().filter(|_| &*subagent.origin == "app_owned");
    match child {
        // Older servers refuse the first for a subagent with a thread, so the second counts.
        Some(child) => {
            if subagent.run_id.is_some() {
                dispatch(app, tx, thread, "subagent.stop", fields, crate::quiet);
            }
            let environment = thread.environment.clone();
            interrupt(app, tx, &ThreadRef { environment, thread: child }, None, done);
        }
        None => dispatch(app, tx, thread, "subagent.stop", fields, done),
    }
}

/// Gives up on a provider that did not confirm a stop ([`crate::InterruptRequest`]).
pub fn force_stop(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    run: Option<&str>,
    done: impl Done,
) {
    let payload = some(json!({ "threadId": thread.thread, "runId": run }));
    // Not in the thread's lane: the command that hangs may be right ahead of it.
    let lane = (thread.environment.clone(), new_id());
    let job = Job::new("orchestration.forceStopThread", payload, finished(done));
    lanes::push(app, tx, lane, job);
}

/// Stops the workflow a subagent record stands for.
pub fn stop_workflow(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    subagent: &str,
    done: impl Done,
) {
    let payload = json!({ "threadId": thread.thread, "subagentId": subagent });
    let job = Job::new("orchestration.stopWorkflow", payload, finished(done));
    lanes::send(app, tx, thread, job, None::<fn(&mut Thread, Timestamp, bool)>);
}

fn dispatch_lasting(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    kind: &str,
    fields: Value,
    done: impl Done,
) {
    let job = Job::new(DISPATCH, command(thread, kind, fields), finished(done)).lasting();
    lanes::send(app, tx, thread, job, None::<fn(&mut Thread, Timestamp, bool)>);
}

/// Lets a queue held by a stop go on.
pub fn resume_queue(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    dispatch_lasting(app, tx, thread, "queue.resume", json!({}), done);
}

/// Starts a queued run now.
pub fn start_queued(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &str, done: impl Done) {
    app.emit(tx, MessageSending(thread.clone()));
    dispatch_lasting(app, tx, thread, "queued-run.start", json!({ "runId": run }), done);
}

/// Hands a queued message to the run at work instead.
pub fn steer_queued(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    queued_run: &str,
    active_run: &str,
    done: impl Done,
) {
    let fields = json!({ "queuedRunId": queued_run, "targetRunId": active_run });
    app.emit(tx, MessageSending(thread.clone()));
    dispatch_lasting(app, tx, thread, "queued-message.promote-to-steer", fields, done);
}

pub fn cancel_queued(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &str, done: impl Done) {
    dispatch(app, tx, thread, "queued-run.cancel", json!({ "runId": run }), done);
}

/// Moves a queued run before another, or to the end with None.
pub fn reorder_queued(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    run: &str,
    before: Option<&str>,
    done: impl Done,
) {
    let fields = json!({ "runId": run, "beforeRunId": before });
    dispatch(app, tx, thread, "queued-run.reorder", fields, done);
}

/// Changes a queued message. Its attachments, context and model become those of `message`; the
/// other fields are ignored.
pub fn edit_queued(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    run: &str,
    message: &NewMessage,
    done: impl Done,
) {
    let fields = some(json!({
        "runId": run,
        "text": message.text,
        "attachments": message.attachments,
        "context": message.context,
        "modelSelection": message.model_selection,
    }));
    dispatch(app, tx, thread, "queued-run.edit", fields, done);
}

/// Tries again to set up the worktree of a run that failed at it.
pub fn retry_preparation(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    run: &str,
    done: impl Done,
) {
    dispatch(app, tx, thread, "prepared-run.retry", json!({ "runId": run }), done);
}
