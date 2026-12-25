//! The thread stream, decoded off the UI thread.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::{Row, Visibility};
use crate::model::*;
use crate::wire::{Id, Timestamp, record, take_list, utf16_len};

pub(crate) enum DetailEvent {
    Snapshot(Box<Snapshot>),
    Change { sequence: u64, thread: Id, at: Option<Timestamp>, change: Change },
    Delta(Delta),
    Synchronized,
}

pub(crate) struct Snapshot {
    pub sequence: u64,
    pub detail: Loaded,
    pub rows: Vec<Row>,
    /// Older entries exist that this leaves out.
    pub has_more: bool,
    pub cursor: Option<Id>,
    pub latest_ordinal: Option<i64>,
}

/// Everything about a thread but its timeline order.
#[derive(Default)]
pub(crate) struct Loaded {
    pub thread: Thread,
    pub updated_at: Timestamp,
    pub runs: Vec<Run>,
    pub attempts: Vec<Attempt>,
    pub nodes: Vec<Node>,
    pub subagents: Vec<Subagent>,
    pub provider_sessions: Vec<ProviderSession>,
    pub provider_threads: Vec<ProviderThread>,
    pub provider_turns: Vec<ProviderTurn>,
    pub requests: Vec<RuntimeRequest>,
    pub messages: Vec<Message>,
    pub plans: Vec<Plan>,
    pub checkpoint_scopes: Vec<CheckpointScope>,
    pub checkpoints: Vec<Checkpoint>,
    pub transfers: Vec<ContextTransfer>,
    pub items: Vec<Item>,
}

pub(crate) enum Change {
    /// The thread's own fields. None as time leaves the activity time alone.
    Thread(Box<Thread>),
    Visited {
        at: Option<Timestamp>,
        opens: Option<Opens>,
    },
    PullRequest(Box<PullRequestLink>),
    Run(Box<Run>),
    RunOutput(Id, Value),
    Attempt(Attempt),
    Node(Node),
    Subagent(Box<Subagent>),
    Session(Box<ProviderSession>),
    SessionEnded(Id),
    ProviderThread {
        thread: Box<ProviderThread>,
        placeholder: bool,
    },
    ProviderTurn(Box<ProviderTurn>),
    Request(Box<RuntimeRequest>),
    Message(Box<Message>),
    Plan(Box<Plan>),
    Item(Box<Item>),
    Scope(CheckpointScope),
    Checkpoint(Checkpoint),
    Transfer(ContextTransfer),
    /// Nothing to show for it, or sent by a newer server.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Target {
    Message,
    TurnItem,
    Plan,
}

/// More text for a message, item or plan that is still being written.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Delta {
    pub sequence: u64,
    pub target: Target,
    pub id: Id,
    /// The timeline item that shows the same text.
    pub mirror_item_id: Option<Id>,
    /// The length so far, as JavaScript counts it.
    pub offset: usize,
    pub chunk: String,
    pub occurred_at: Timestamp,
    pub updated_at: Option<Timestamp>,
    pub mirror_updated_at: Option<Timestamp>,
    #[serde(default)]
    pub done: bool,
}

pub(crate) fn subscribe_payload(thread: &str, bounded: bool) -> Value {
    let mut payload = json!({
        "threadId": thread,
        "requestCompletionMarker": true,
        "acceptTextDeltas": true,
        "acceptCompactItemBodies": true,
        "acceptPrunedOffWindowMessages": true,
    });
    if bounded {
        payload["acceptBoundedSnapshot"] = true.into();
    }
    payload
}

impl DetailEvent {
    pub(crate) fn read(mut value: Value) -> Option<Self> {
        match value.get("kind")?.as_str()? {
            "snapshot" => Snapshot::read(value).map(|it| Self::Snapshot(Box::new(it))),
            "event" => {
                let sequence = value.get("sequence")?.as_u64()?;
                let mut event = value.get_mut("event")?.take();
                let thread = event.get("threadId")?.as_str()?.into();
                let kind = event.get("type")?.as_str()?.to_owned();
                let payload = event.get_mut("payload").map(Value::take).unwrap_or_default();
                let updated = time(&payload, "updatedAt");
                // Reading, tagging and housekeeping are not activity.
                let at = match kind.as_str() {
                    _ if event.get("cleanup") == Some(&true.into()) => None,
                    "thread.visited"
                    | "thread.visit-recorded"
                    | "thread.tags-updated"
                    | "thread.tool-overrides-updated"
                    | "thread.marked-unread"
                    | "thread.pull-request-link-updated"
                    | "provider-session.attached"
                    | "provider-session.updated"
                    | "provider-session.detached" => None,
                    "thread.active-reordered"
                    | "thread.pull-request-synced"
                    | "thread.issue-synced" => updated,
                    _ => time(&event, "occurredAt"),
                };
                let change = Change::read(&kind, payload).unwrap_or(Change::Other);
                Some(Self::Change { sequence, thread, at, change })
            }
            "text-delta" => record(value).map(Self::Delta),
            "synchronized" => Some(Self::Synchronized),
            _ => None,
        }
    }
}

fn time(value: &Value, key: &str) -> Option<Timestamp> {
    Timestamp::parse(value.get(key)?.as_str()?)
}

fn read<T: DeserializeOwned>(payload: Value) -> Option<Box<T>> {
    record(payload).map(Box::new)
}

fn message(mut message: Message) -> Message {
    message.utf16 = utf16_len(&message.text);
    message
}

fn plan(mut plan: Plan) -> Plan {
    plan.utf16 = utf16_len(&plan.markdown);
    plan
}

impl Change {
    fn read(kind: &str, payload: Value) -> Option<Self> {
        let id = |key: &str| payload.get(key).and_then(Value::as_str).map(Id::from);
        Some(match kind {
            "thread.visit-recorded" => Self::Visited {
                at: time(&payload, "lastVisitedAt"),
                opens: payload.get("opens").and_then(|opens| Opens::deserialize(opens).ok()),
            },
            "thread.pull-request-link-updated" => Self::PullRequest(read(payload)?),
            // Every field is optional to the model, so a payload that is no thread would read as
            // an empty one.
            _ if kind.starts_with("thread.") && id("id").is_some() => Self::Thread(read(payload)?),
            "run.created" | "run.updated" => Self::Run(read(payload)?),
            "run.output-submitted" => {
                Self::RunOutput(id("runId")?, payload.get("output").cloned().unwrap_or_default())
            }
            "run-attempt.created" | "run-attempt.updated" => Self::Attempt(record(payload)?),
            "node.updated" => Self::Node(record(payload)?),
            "subagent.updated" => Self::Subagent(read(payload)?),
            "provider-session.attached" | "provider-session.updated" => {
                Self::Session(read(payload)?)
            }
            "provider-session.detached" => Self::SessionEnded(id("providerSessionId")?),
            "provider-thread.updated" => {
                let missing = |key: &str| payload.get(key).is_none_or(Value::is_null);
                let placeholder = payload.get("status") == Some(&"not_loaded".into())
                    && missing("firstRunOrdinal")
                    && missing("nativeThreadRef")
                    && missing("providerSessionId");
                Self::ProviderThread { thread: read(payload)?, placeholder }
            }
            "provider-turn.updated" => Self::ProviderTurn(read(payload)?),
            "runtime-request.updated" => Self::Request(read(payload)?),
            "message.updated" => Self::Message(Box::new(message(record(payload)?))),
            "plan.updated" => Self::Plan(Box::new(plan(record(payload)?))),
            "turn-item.updated" => Self::Item(Box::new(Item::from_wire(payload)?)),
            "checkpoint-scope.created" => Self::Scope(record(payload)?),
            "checkpoint.captured" => Self::Checkpoint(record(payload)?),
            "context-transfer.created" | "context-transfer.updated" => {
                Self::Transfer(record(payload)?)
            }
            _ => return None,
        })
    }
}

/// Takes `ProjectedTurnItem`s apart into rows and the items they show.
pub(crate) fn read_rows(rows: Vec<Value>) -> (Vec<Row>, Vec<Item>) {
    let row = |mut value: Value| {
        let item = Item::from_wire(value.get_mut("item")?.take())?;
        let visibility = value.get("visibility").and_then(Value::as_str).unwrap_or("local");
        let source = value.get("sourceThreadId").and_then(Value::as_str);
        let row = Row {
            item: item.id.clone(),
            visibility: Visibility::parse(visibility),
            source_thread: source.map_or_else(|| item.thread_id.clone(), Id::from),
            ordinal: item.ordinal,
        };
        Some((row, item))
    };
    rows.into_iter().filter_map(row).unzip()
}

pub(crate) fn read_messages(from: &mut Value) -> Vec<Message> {
    take_list(from, "messages").into_iter().map(message).collect()
}

fn read_array(from: &mut Value, key: &str) -> Vec<Value> {
    match from.get_mut(key).map(Value::take) {
        Some(Value::Array(rows)) => rows,
        _ => Vec::new(),
    }
}

impl Snapshot {
    fn read(mut value: Value) -> Option<Self> {
        let from = value.get_mut("projection")?;
        let (rows, mut items) = read_rows(read_array(from, "visibleTurnItems"));
        items.extend(read_array(from, "turnItems").into_iter().filter_map(Item::from_wire));
        let detail = Loaded {
            thread: record(from.get_mut("thread")?.take())?,
            updated_at: time(from, "updatedAt").unwrap_or_default(),
            runs: take_list(from, "runs"),
            attempts: take_list(from, "attempts"),
            nodes: take_list(from, "nodes"),
            subagents: take_list(from, "subagents"),
            provider_sessions: take_list(from, "providerSessions"),
            provider_threads: take_list(from, "providerThreads"),
            provider_turns: take_list(from, "providerTurns"),
            requests: take_list(from, "runtimeRequests"),
            messages: read_messages(from),
            plans: take_list(from, "plans").into_iter().map(plan).collect(),
            checkpoint_scopes: take_list(from, "checkpointScopes"),
            checkpoints: take_list(from, "checkpoints"),
            transfers: take_list(from, "contextTransfers"),
            items,
        };
        Some(Self {
            sequence: value.get("snapshotSequence")?.as_u64()?,
            detail,
            rows,
            has_more: value.get("hasMoreHistory") == Some(&true.into()),
            cursor: value.get("historyCursor").and_then(Value::as_str).map(Id::from),
            latest_ordinal: value.get("latestLocalTurnOrdinal").and_then(Value::as_i64),
        })
    }
}
