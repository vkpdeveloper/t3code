//! What waits in a thread's queue, and what can be done with it right now.

use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_store::{
    Actor, Attachment, Id, ItemBody, Message, ProviderSession, Run, Status, Store, ThreadDetail,
    Timestamp,
};

use crate::chips;

#[derive(Clone, Debug, PartialEq)]
pub enum Sender {
    Person,
    /// T3 Code itself.
    App,
    Guest(String),
    /// A scheduled task.
    Automation,
    /// Another thread's agent.
    Agent {
        thread: Option<ThreadRef>,
        title: Option<String>,
    },
}

/// One message above the composer.
#[derive(Clone, Debug)]
pub struct Queued {
    /// The message's id, the same while it is on its way and once it is queued.
    pub message: Id,
    /// None while it is on its way.
    pub run: Option<Id>,
    /// With its links, as the composer wrote it.
    pub text: String,
    pub preview: String,
    pub attachments: Vec<Attachment>,
    pub context: Option<Value>,
    pub sender: Sender,
    pub at: Timestamp,
    /// It clears the context first, so it cannot join a turn.
    pub starts_own_turn: bool,
    /// A command for the agent, such as `/compact`, which keeps its own turn.
    pub is_command: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Workflow {
    pub items: Vec<Queued>,
    pub active_run: Option<Id>,
    /// Nothing is running: a message can start a turn.
    pub can_start: bool,
    /// A message can join the turn at work.
    pub can_steer: bool,
    /// The turn at work is a compaction that a message may cut short.
    pub skips_compaction: bool,
    /// Stop was pressed and the turn has not ended yet.
    pub stopping: bool,
}

impl Workflow {
    pub fn can_send(&self, item: &Queued) -> bool {
        item.run.is_some()
            && (self.can_start
                || self.can_steer
                    && (!self.stopping || item.is_command)
                    && (!item.starts_own_turn || self.skips_compaction))
    }

    /// The ones the server has, in order.
    pub fn runs(&self) -> impl DoubleEndedIterator<Item = (&Queued, &Id)> {
        self.items.iter().filter_map(|item| Some((item, item.run.as_ref()?)))
    }

    pub fn find(&self, run: &str) -> Option<&Queued> {
        self.runs().find(|(_, id)| &***id == run).map(|(item, _)| item)
    }
}

/// `order` is a new order on its way to the server.
pub fn workflow(app: &App, thread: &ThreadRef, order: Option<&[Id]>) -> Workflow {
    let store = app.get::<Store>();
    let detail = store.detail(thread);
    let mut flow = detail.map(|detail| of_detail(detail, thread)).unwrap_or_default();
    if let Some(order) = order {
        let place = |item: &Queued| order.iter().position(|run| Some(run) == item.run.as_ref());
        flow.items.sort_by_key(|item| place(item).unwrap_or(usize::MAX));
    }
    let sending = store.sending(thread).filter(|message| message.queued).map(|message| {
        let text = chips::without_bootstrap(&message.text).to_owned();
        Queued {
            message: message.id.clone(),
            run: None,
            preview: chips::plain(&text),
            text,
            attachments: message.attachments.clone(),
            context: message.context.clone(),
            sender: Sender::Person,
            at: message.sent_at,
            starts_own_turn: false,
            is_command: false,
        }
    });
    flow.items.extend(sending);
    flow
}

fn of_detail(detail: &ThreadDetail, thread: &ThreadRef) -> Workflow {
    let queued = detail.queued_runs();
    if queued.is_empty() {
        return Workflow::default();
    }
    let items = queued.into_iter().filter_map(|run| {
        let message = detail.run_message(run);
        if message.is_some_and(|message| message.notification.is_some()) {
            return None;
        }
        Some(queued_item(run, message, thread))
    });
    let items = items.collect();

    let active = detail.active_run();
    let skips_compaction =
        active.and_then(|run| detail.run_message(run)).is_some_and(is_compaction);
    let stopping = active.is_some_and(|run| !skips_compaction && stop_requested(detail, run));
    let turns = session(detail, active).and_then(|session| session.capabilities.get("turns"));
    let supports = |name: &str| turns.and_then(|turns| turns.get(name)) == Some(&Value::Bool(true));
    let steers = supports("supportsActiveSteering")
        || supports("supportsInterrupt") && supports("supportsSteeringByInterruptRestart");
    let can_steer = active.is_some_and(|run| match run.status {
        // A message sent before the agent is up waits for its first turn.
        Status::Preparing | Status::Starting => turns.is_none() || steers,
        Status::Running => steers && has_running_turn(detail, run),
        _ => false,
    });
    let gone = detail.thread.archived_at.is_some() || detail.thread.deleted_at.is_some();
    Workflow {
        items,
        active_run: active.map(|run| run.id.clone()),
        can_start: active.is_none() && !gone,
        can_steer: skips_compaction || can_steer,
        skips_compaction,
        stopping,
    }
}

fn queued_item(run: &Run, message: Option<&Message>, thread: &ThreadRef) -> Queued {
    let context = message.and_then(|message| message.context.clone());
    let guest = context.as_ref().and_then(|context| context.get("guest"));
    let guest_field = |name: &str| guest.and_then(|guest| guest.get(name)).and_then(Value::as_str);
    let sent = message.map_or("Queued message", |message| &message.text);
    // The sent text names the guest for the agent; people see the guest's own words.
    let text = chips::without_bootstrap(guest_field("text").unwrap_or(sent)).to_owned();
    let attachments = message.map(|message| message.attachments.clone()).unwrap_or_default();
    let sender = match (guest_field("name"), message) {
        (Some(name), _) => Sender::Guest(name.to_owned()),
        (None, Some(message)) => sender(message, thread),
        (None, None) => Sender::Person,
    };
    Queued {
        message: message.map_or_else(|| run.id.clone(), |message| message.id.clone()),
        run: Some(run.id.clone()),
        preview: chips::plain(&text),
        is_command: attachments.is_empty() && is_command(sent),
        text,
        attachments,
        sender,
        context,
        at: message.map_or(run.requested_at, |message| message.created_at),
        starts_own_turn: run.fresh_context == Some(true),
    }
}

fn sender(message: &Message, thread: &ThreadRef) -> Sender {
    if message.scheduled_task_id.is_some() {
        return Sender::Automation;
    }
    if message.created_by != Actor::Agent {
        return Sender::Person;
    }
    if &*message.creation_source == "server" {
        return Sender::App;
    }
    let linked = message.linked_sender.as_ref();
    let environment = linked
        .and_then(|sender| sender.environment_id.clone())
        .unwrap_or_else(|| thread.environment.clone());
    let id = linked.map(|sender| &sender.thread_id).or(message.sender_thread_id.as_ref());
    Sender::Agent {
        thread: id.map(|id| ThreadRef { environment, thread: id.clone() }),
        title: linked.and_then(|sender| sender.title.clone()),
    }
}

/// The whole message invokes a command, such as `/context all`, not a path like `/src/a.ts`.
/// A goal command can stop the turn, so it does not count.
fn is_command(text: &str) -> bool {
    let Some(rest) = text.trim().strip_prefix('/') else { return false };
    let name = rest.split(char::is_whitespace).next().unwrap_or_default();
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-');
    !name.is_empty() && name.chars().all(is_name) && name != "goal"
}

fn is_compaction(message: &Message) -> bool {
    &*message.role == "user"
        && message.attachments.is_empty()
        && message.text.trim().eq_ignore_ascii_case("/compact")
}

fn stop_requested(detail: &ThreadDetail, run: &Run) -> bool {
    let mut own = detail.items().rev().filter(|item| item.run_id.as_ref() == Some(&run.id));
    own.any(|item| {
        matches!(item.body, ItemBody::RunInterruptRequest(_)) && item.status != Status::Cancelled
    })
}

fn has_running_turn(detail: &ThreadDetail, run: &Run) -> bool {
    run.active_attempt_id.is_some()
        && detail
            .provider_turns
            .iter()
            .any(|turn| turn.run_attempt_id == run.active_attempt_id && &*turn.status == "running")
}

fn session<'a>(detail: &'a ThreadDetail, active: Option<&Run>) -> Option<&'a ProviderSession> {
    let serving = active
        .and_then(|run| run.provider_thread_id.as_ref())
        .or(detail.thread.active_provider_thread_id.as_ref());
    let own = |thread: &&t3_store::ProviderThread| match serving {
        Some(id) => thread.id == *id,
        None => thread.app_thread_id.as_ref() == Some(&detail.thread.id),
    };
    let attached = detail.provider_threads.iter().rev().find(own);
    let id = attached.and_then(|thread| thread.provider_session_id.as_ref());
    let sessions = || detail.provider_sessions.iter().rev();
    sessions()
        .find(|session| Some(&session.id) == id)
        .or_else(|| sessions().find(|session| !matches!(&*session.status, "stopped" | "error")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_told_from_paths() {
        assert!(is_command(" /compact "));
        assert!(is_command("/context all"));
        assert!(!is_command("/src/a.ts is broken"));
        assert!(!is_command("/goal ship it"));
        assert!(!is_command("compact"));
    }

    #[test]
    fn stopping_lets_only_commands_through() {
        let item = |is_command, starts_own_turn| Queued {
            message: "m".into(),
            run: Some("r".into()),
            text: String::new(),
            preview: String::new(),
            attachments: Vec::new(),
            context: None,
            sender: Sender::Person,
            at: Timestamp(0),
            starts_own_turn,
            is_command,
        };
        let mut flow = Workflow { can_steer: true, stopping: true, ..Workflow::default() };
        assert!(!flow.can_send(&item(false, false)));
        assert!(flow.can_send(&item(true, false)));
        flow.stopping = false;
        assert!(flow.can_send(&item(false, false)));
        assert!(!flow.can_send(&item(false, true)));
        flow.can_start = true;
        assert!(flow.can_send(&item(false, true)));
    }
}
