//! Turns a thread's items into the rows of the timeline: finished turns folded to their answer,
//! tool calls grouped, live work on one line. Pure, and without words: rows carry ids and facts,
//! and the view words them. The rules are those of the other clients
//! (`apps/web/src/components/chat/MessagesTimeline.logic.ts`), so a thread reads the same on each.

pub mod entry;
mod fold;
mod replies;
mod setup;
#[cfg(test)]
mod tests;
mod walk;

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use t3_prefs::client::ToolCallVisibility;
use t3_store::{
    Attempt, Id, Item, ItemBody, Node, Run, SendingMessage, Status, Timestamp, Visibility,
};

use entry::{Entry, Kind};
use t3_timeline_cards::SetupSnapshot;

/// Names a row, a fold or a group. Keeps its value while the thing is on screen.
pub type Key = Arc<str>;

pub struct Input<'a> {
    pub items: Vec<(&'a Arc<Item>, Visibility)>,
    pub runs: &'a [Run],
    pub attempts: &'a [Attempt],
    pub nodes: &'a [Node],
    pub sending: &'a [SendingMessage],
    /// Subagents still at work, by their own id.
    pub live_agents: HashSet<&'a str>,
    /// Requests waiting for the user.
    pub pending: HashSet<&'a str>,
    /// Whether the agent is at work, and since when.
    pub working: bool,
    pub since: Option<Timestamp>,
    pub tools: ToolCallVisibility,
    /// The worktree this thread is getting, or just got.
    pub setup: Option<&'a SetupSnapshot>,
    /// Everything toggled away from how it starts out.
    pub toggled: &'a HashSet<Key>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: Key,
    pub run: Option<Id>,
    pub at: Timestamp,
    pub kind: RowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FoldLabel {
    Worked,
    Stopped,
    Continued,
    /// Its question is still open.
    Waiting,
}

/// More agents than a turn lists on its own.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct MoreAgents {
    pub toggle: Key,
    pub count: usize,
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    /// A message from the person. `grouped` when another follows it directly.
    User {
        item: Id,
        grouped: bool,
    },
    /// A message the server does not have yet.
    Sending {
        id: Id,
    },
    /// `footer` puts the time and actions below it.
    Assistant {
        item: Id,
        footer: bool,
    },
    /// The footer of an answer that more work follows.
    Footer {
        item: Id,
    },
    /// One card, notice or error on its own.
    Work {
        item: Id,
    },
    /// Neighbouring calls and thoughts. The first names the group and stays the same while others
    /// join. `active` while it holds what the agent does now.
    Group {
        items: Arc<[Id]>,
        active: bool,
    },
    /// At work with nothing to show for it yet.
    Thinking {
        waiting_on: usize,
    },
    TurnFold {
        toggle: Key,
        label: FoldLabel,
        elapsed: Option<i64>,
        agents: usize,
        open: bool,
    },
    AttemptFold {
        toggle: Key,
        open: bool,
    },
    /// `agents` holds how many are at work, and the toggle that puts the live work away. The clock
    /// stands still while the agent waits for an answer.
    Working {
        since: Option<Timestamp>,
        waiting: bool,
        compacting: bool,
        agents: Option<MoreAgents>,
        /// The agent waits for its worktree.
        preparing: bool,
        /// A setup script still runs behind the agent.
        carries_setup: bool,
    },
    /// The steps of the worktree setup. `embedded` once the agent is at work.
    Setup {
        embedded: bool,
    },
    /// `item` is the compaction, or the `/compact` that asked for it.
    Compaction {
        item: Id,
        reason: Option<Id>,
        active: bool,
    },
    Subagents {
        items: Vec<Id>,
        more: Option<MoreAgents>,
    },
    /// A plan, or something that happened to the thread.
    Card {
        item: Id,
    },
}

impl RowKind {
    fn working(
        since: Option<Timestamp>,
        waiting: bool,
        compacting: bool,
        agents: Option<MoreAgents>,
    ) -> Self {
        Self::Working { since, waiting, compacting, agents, preparing: false, carries_setup: false }
    }
}

impl Row {
    /// The item this row is, when it is one item.
    pub fn item(&self) -> Option<&Id> {
        match &self.kind {
            RowKind::User { item, .. }
            | RowKind::Assistant { item, .. }
            | RowKind::Work { item }
            | RowKind::Compaction { item, .. }
            | RowKind::Card { item } => Some(item),
            _ => None,
        }
    }

    /// Whether the row shows this item, on its own or among others.
    pub fn shows(&self, id: &str) -> bool {
        match &self.kind {
            RowKind::Subagents { items, .. } => items.iter().any(|item| &**item == id),
            RowKind::Group { items, .. } => items.iter().any(|item| &**item == id),
            RowKind::Sending { id: sending } => &**sending == id,
            _ => self.item().is_some_and(|item| &**item == id),
        }
    }

    /// The toggle of a closed fold.
    pub fn closed_toggle(&self) -> Option<&Key> {
        match &self.kind {
            RowKind::TurnFold { toggle, open: false, .. }
            | RowKind::AttemptFold { toggle, open: false }
            | RowKind::Subagents { more: Some(MoreAgents { toggle, open: false, .. }), .. } => {
                Some(toggle)
            }
            _ => None,
        }
    }
}

impl Input<'_> {
    fn is_live_agent(&self, item: &Item) -> bool {
        matches!(&item.body, ItemBody::Subagent(agent)
            if entry::is_running(item) || self.live_agents.contains(&*agent.subagent_id))
    }

    fn is_pending_approval(&self, item: &Item) -> bool {
        matches!(&item.body, ItemBody::ApprovalRequest(ask)
            if self.pending.contains(&*ask.request_id))
    }

    fn is_toggled(&self, key: &str) -> bool {
        self.toggled.contains(key)
    }
}

/// What the runs say about the thread as a whole.
struct Facts<'a> {
    latest_run: Option<&'a Run>,
    /// The run at work, or the latest one while it has not settled.
    unsettled: Option<&'a Id>,
    /// Runs whose reply is still being written.
    active_runs: HashSet<&'a Id>,
    /// Work without a run is at work too.
    active_runless: bool,
    /// Index of the entry the live work follows.
    boundary: Option<usize>,
    /// When the user stopped a run.
    stopped: HashMap<&'a Id, Timestamp>,
    /// Nothing goes on until the user answers.
    waiting: bool,
}

fn is_settled(run: &Run) -> bool {
    run.completed_at.is_some()
        && !matches!(run.status, Status::Running | Status::Starting | Status::Waiting)
}

impl<'a> Facts<'a> {
    fn read(input: &Input<'a>, entries: &[Entry<'a>]) -> Self {
        let begun = |run: &&Run| run.status != Status::Queued;
        let latest_run = input.runs.iter().filter(begun).max_by_key(|run| run.ordinal);
        let running = input.runs.iter().rfind(|run| run.status == Status::Running);
        let unsettled = running.or(latest_run.filter(|run| !is_settled(run))).map(|run| &run.id);
        let boundary = last_boundary(entries);
        let mut active_runs: HashSet<_> = unsettled.into_iter().collect();
        let live = entries.get(boundary.map_or(0, |at| at + 1)..).unwrap_or_default();
        if input.working {
            active_runs.extend(live.iter().filter_map(Entry::run));
        }
        let stops = entries.iter().filter(|entry| {
            matches!(
                entry.item.body,
                ItemBody::RunInterruptRequest(_) | ItemBody::RunInterruptResult(_)
            )
        });
        Self {
            latest_run,
            unsettled,
            active_runs,
            active_runless: input.working && live.iter().any(|entry| entry.run().is_none()),
            boundary,
            stopped: stops.filter_map(|entry| Some((entry.run()?, entry.at))).collect(),
            waiting: !input.pending.is_empty() && input.live_agents.is_empty(),
        }
    }

    fn is_active(&self, run: Option<&Id>) -> bool {
        run.map_or(self.active_runless, |run| self.active_runs.contains(run))
    }
}

/// The last message or news that the agent's latest work answers.
fn last_boundary(entries: &[Entry]) -> Option<usize> {
    let starts = |at: &usize| {
        let entry = &entries[*at];
        // A command that ends during a run is news to that run, not the start of one.
        let within = entry.is_notification()
            && entry.notification().is_some_and(|(kind, _)| kind == "command")
            && at.checked_sub(1).is_some_and(|at| entries[at].run() == entry.run());
        entry.starts_response() && !within
    };
    (0..entries.len()).rev().find(starts)
}

pub fn derive(input: &Input) -> Vec<Row> {
    let entries = entry::collect(input);
    let entries = visible(entries, input);
    let is_waiting_steer = |entry: &Entry| entry.is_steer() && entry.item.status == Status::Pending;
    let unsettled = Facts::read(input, &entries).unsettled.cloned();
    let (steers, entries): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|entry| is_waiting_steer(entry) && entry.run() == unsettled.as_ref());
    setup::place(input, walk::rows(input, &entries, &steers))
}

/// Leaves out what the settings hide, and replies that say nothing beside one that does.
fn visible<'a>(entries: Vec<Entry<'a>>, input: &Input<'a>) -> Vec<Entry<'a>> {
    let speaks = |entry: &&Entry| entry.kind == Kind::Assistant && !entry.is_blank();
    let spoken: HashSet<_> = entries.iter().filter(speaks).filter_map(Entry::run).collect();
    let says_nothing = |entry: &Entry| {
        entry.kind == Kind::Assistant
            && !entry.item.is_streaming()
            && entry.is_blank()
            && entry.run().is_some_and(|run| spoken.contains(run))
    };
    if input.tools != ToolCallVisibility::Zen {
        let shown = |entry: &Entry| !says_nothing(entry) && !entry.hidden_by(input.tools);
        return entries.into_iter().filter(shown).collect();
    }

    let facts = Facts::read(input, &entries);
    let turns = fold::turns(&entries);
    let answers: HashSet<usize> = turns
        .iter()
        .filter(|turn| !turn.is_active(&facts))
        .flat_map(|turn| turn.retained(&entries).into_iter().chain(turn.terminal(&entries)))
        .collect();
    let shown = |(at, entry): (usize, Entry<'a>)| {
        let stays = match entry.kind {
            Kind::Assistant => answers.contains(&at) && !says_nothing(&entry),
            Kind::Subagent => false,
            Kind::Work => {
                input.is_pending_approval(entry.item)
                    || entry.is_question_answer()
                    || entry.is_compaction()
                    || entry.is_notification()
                    || matches!(entry.item.body, ItemBody::Error(_))
            }
            _ => true,
        };
        stays.then_some(entry)
    };
    entries.into_iter().enumerate().filter_map(shown).collect()
}

/// Changes only when something the rows depend on does, so streamed text costs a scan, not a
/// derivation.
pub fn fingerprint<'a>(
    items: impl Iterator<Item = &'a Arc<Item>>,
    runs: &[Run],
    attempts: &[Attempt],
) -> u64 {
    let mut hash = DefaultHasher::new();
    for item in items {
        item.status.hash(&mut hash);
        match &item.body {
            ItemBody::AssistantMessage(message) => {
                let blank = message.text.bytes().all(|byte| byte.is_ascii_whitespace());
                (message.streaming, blank, &message.phase).hash(&mut hash);
                if !message.streaming {
                    item.updated_at.hash(&mut hash);
                }
            }
            ItemBody::Reasoning(thought) => {
                let blank = thought.text.bytes().all(|byte| byte.is_ascii_whitespace());
                (thought.streaming, blank).hash(&mut hash);
            }
            ItemBody::UserInputRequest(ask) => ask.question_answer.is_some().hash(&mut hash),
            ItemBody::SecretRequest(ask) => ask.secret_status.hash(&mut hash),
            ItemBody::CommandExecution(command) => command.exit_code.hash(&mut hash),
            _ => {}
        }
    }
    for run in runs {
        (&run.id, run.status, run.started_at, run.completed_at).hash(&mut hash);
    }
    for attempt in attempts {
        (&attempt.id, &attempt.status, attempt.completed_at).hash(&mut hash);
    }
    hash.finish()
}
