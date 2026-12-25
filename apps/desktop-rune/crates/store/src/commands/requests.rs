//! Answers to what agents and guests ask, and going back to an earlier state.

use rune::Tx;
use serde_json::{Map, Value, json};
use t3_core::{App, ThreadRef};

use super::{dispatch, some};
use crate::Done;
use crate::model::ModelSelection;
use crate::wire::{names, new_id};

names! {
    pub enum Decision {
        Accept = "accept",
        AcceptForSession = "acceptForSession",
        AcceptAlways = "acceptAlways",
        Decline = "decline",
        /// Declines and stops the run.
        Cancel = "cancel",
    }
}

/// Allows or refuses what a [`crate::PendingRequestItem`] asks. `feedback` tells the agent why, and
/// only goes along when the request's `response_capability` supports it.
pub fn respond(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    request: &str,
    decision: Decision,
    feedback: Option<&str>,
    done: impl Done,
) {
    let fields = some(json!({ "requestId": request, "decision": decision, "feedback": feedback }));
    dispatch(app, tx, thread, "runtime-request.respond", fields, done);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answers {
    /// By question id: a string, or a list of strings when several may be picked.
    pub answers: Map<String, Value>,
    /// Stored attachments by question id.
    pub attachments: Map<String, Value>,
    /// The model to go on with, when the answer starts a new run.
    pub model_selection: Option<ModelSelection>,
}

/// Answers a [`crate::PendingQuestion`].
pub fn answer_questions(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    request: &str,
    answers: Answers,
    done: impl Done,
) {
    app.emit(tx, super::MessageSending(thread.clone()));
    let attachments = Some(answers.attachments).filter(|it| !it.is_empty());
    let fields = some(json!({
        "requestId": request,
        "answers": answers.answers,
        "attachmentsByQuestionId": attachments,
        "modelSelection": answers.model_selection,
    }));
    dispatch(app, tx, thread, "runtime-request.respond", fields, done);
}

/// Closes questions without an answer. Only for those marked `dismissible`.
pub fn dismiss_questions(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    request: &str,
    done: impl Done,
) {
    let fields = json!({ "requestId": request });
    dispatch(app, tx, thread, "thread.user-input.dismiss", fields, done);
}

/// Hands a guest's message to the agent.
pub fn send_guest_message(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    guest_message: &str,
    done: impl Done,
) {
    let fields = json!({
        "messageId": new_id(),
        "guestMessageId": guest_message,
        "text": "",
        "attachments": [],
        "dispatchMode": { "type": "queue_after_active" },
        "createdBy": "user",
        "creationSource": "web",
    });
    dispatch(app, tx, thread, "message.dispatch", fields, done);
}

pub fn dismiss_guest_message(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    guest_message: &str,
    done: impl Done,
) {
    let fields = json!({ "guestMessageId": guest_message });
    dispatch(app, tx, thread, "thread.guest-message.dismiss", fields, done);
}

/// Ends the thread's guest link.
pub fn close_guest_share(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    dispatch(app, tx, thread, "thread.guest-share.close", json!({}), done);
}

/// Takes the conversation back to a checkpoint, and the files too when `restore_files` is set.
/// A rollback that fails later shows up as [`crate::Thread::rollback_failure`].
pub fn roll_back(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    checkpoint: &crate::Checkpoint,
    restore_files: bool,
    done: impl Done,
) {
    let fields = json!({
        "scopeId": checkpoint.scope_id,
        "checkpointId": checkpoint.id,
        "restoreFiles": restore_files,
    });
    dispatch(app, tx, thread, "checkpoint.rollback", fields, done);
}

/// Ends a provider process. The next message starts a new one.
pub fn detach_session(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    provider_session: &str,
    done: impl Done,
) {
    let fields = json!({ "providerSessionId": provider_session, "reason": "client-requested" });
    dispatch(app, tx, thread, "provider-session.detach", fields, done);
}
