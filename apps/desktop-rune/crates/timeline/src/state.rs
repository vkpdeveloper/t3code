//! What the timeline keeps between frames, and the rows it last worked out.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use t3_core::{App, ChatPane, ThreadRef};
use t3_prefs::client::{self, ToolCallVisibility};
use t3_store::{Id, ItemBody, Relationship, Store, Thread};
use t3_timeline_cards::SetupPhase;

use crate::derive::{self, Input, Key, Row, RowKind};

/// The element that holds the rows and nothing else.
pub fn rows_key(pane: ChatPane) -> &'static str {
    match pane {
        ChatPane::Main => "timeline-rows",
        ChatPane::Side => "side-timeline-rows",
    }
}

/// The scrolling element of a thread's timeline.
pub fn viewport_key(thread: &ThreadRef) -> String {
    format!("timeline:{}:{}", thread.environment, thread.thread)
}

/// Rows are named apart from the elements inside them, which carry item ids too.
pub fn row_key(pane: ChatPane, key: &str) -> String {
    match pane {
        ChatPane::Main => format!("row:{key}"),
        ChatPane::Side => format!("side-row:{key}"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Place {
    /// Following the newest row.
    End,
    /// A row, and how far below the top of the viewport it starts.
    Row { key: String, offset: f32 },
}

/// What a thread remembers while others are open.
#[derive(Default)]
pub struct Memory {
    /// Folds that are not as they start out.
    pub toggled: HashSet<Key>,
    pub place: Option<Place>,
}

/// Somewhere to scroll as soon as the thread has it.
#[derive(Clone, Debug)]
pub enum Goal {
    /// Back to where the person left the thread.
    Return,
    Item(Arc<str>),
}

#[derive(Default)]
pub struct Timeline {
    pub open: Option<ThreadRef>,
    pub memories: HashMap<ThreadRef, Memory>,
    pub goal: Option<Goal>,
    /// The end is out of sight.
    pub far: bool,
    pub near_top: bool,
    /// Rows on screen, and those wholly on screen, counted as the list counts them.
    pub visible: Range<usize>,
    pub whole: Range<usize>,
    /// The row a jump landed on, while it is marked.
    pub marked: Option<Key>,
    /// Rows that came in while the person watched, until they have risen into place.
    pub arrived: HashSet<Key>,
    /// Counts marks and arrivals, so only the last timer of each clears them.
    pub marks: u64,
    pub arrivals: u64,
    /// Which mark of the minimap the pointer is on.
    pub pointed: Option<usize>,
    toggles: u64,
    laid: RefCell<Option<(Seen, Rc<Laid>)>>,
}

impl Timeline {
    pub fn memory(&mut self, thread: &ThreadRef) -> &mut Memory {
        self.memories.entry(thread.clone()).or_default()
    }

    pub fn toggle(&mut self, thread: &ThreadRef, fold: &Key) {
        let toggled = &mut self.memory(thread).toggled;
        if !toggled.remove(fold) {
            toggled.insert(fold.clone());
        }
        self.toggles += 1;
    }

    /// The rows as last drawn.
    pub fn last(&self) -> Option<Rc<Laid>> {
        self.laid.borrow().as_ref().map(|(_, laid)| Rc::clone(laid))
    }

    pub fn forget_rows(&mut self) {
        *self.laid.borrow_mut() = None;
        self.visible = 0..0;
        self.whole = 0..0;
        self.arrived.clear();
        self.marked = None;
        self.pointed = None;
        self.far = false;
        self.near_top = false;
    }
}

/// What stands above the first row.
#[derive(Clone, Debug, PartialEq)]
pub enum Lead {
    Older,
    Parent { thread: ThreadRef, side_chat: bool },
}

/// One of the person's messages, for the minimap.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    /// Its place in [`Laid::rows`].
    pub row: usize,
    pub item: Id,
    pub answer: Option<Id>,
}

pub struct Laid {
    /// Changes with anything below.
    pub version: u64,
    pub lead: Option<Lead>,
    pub rows: Vec<Row>,
    pub turns: Vec<Turn>,
}

impl Laid {
    /// How many rows the list has.
    pub fn len(&self) -> usize {
        self.offset() + self.rows.len()
    }

    /// What to add to a place in `rows` for its place in the list.
    pub fn offset(&self) -> usize {
        usize::from(self.lead.is_some())
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index.checked_sub(self.offset())?)
    }

    pub fn find(&self, key: &str) -> Option<&Row> {
        self.rows.iter().find(|row| &*row.key == key)
    }
}

/// What the rows were made from. All but the last are cheap to compare and settle most frames.
#[derive(PartialEq)]
struct Seen {
    thread: ThreadRef,
    detail: u64,
    shell: Option<u64>,
    toggles: u64,
    tools: ToolCallVisibility,
    sending: Vec<Id>,
    setup: Option<(SetupPhase, bool, bool)>,
    print: u64,
}

fn parent(app: &App, thread: &ThreadRef, own: &Thread) -> Option<Lead> {
    let lineage = &own.lineage;
    let is_child = lineage.relationship_to_parent == Some(Relationship::Subagent);
    let parent = lineage.parent_thread_id.as_ref().filter(|_| lineage.side_chat || is_child)?;
    let parent = ThreadRef { environment: thread.environment.clone(), thread: parent.clone() };
    app.get::<Store>().thread(&parent)?;
    Some(Lead::Parent { thread: parent, side_chat: lineage.side_chat })
}

/// The thread's rows, worked out again only when something they depend on changed. None until the
/// thread has arrived.
pub fn laid(app: &App, thread: &ThreadRef) -> Option<Rc<Laid>> {
    let store = app.get::<Store>();
    let detail = store.detail(thread)?;
    let sending: Vec<_> = store.sending(thread).cloned().collect();
    if !detail.is_loaded() && sending.is_empty() {
        return None;
    }
    let timeline = ChatPane::of(app, thread).get::<Timeline>(app);
    let finding = t3_thread_find::query(app, thread).is_some();
    let tools = match client::settings(app).tool_call_visibility {
        // Find also looks through what Zen leaves out.
        ToolCallVisibility::Zen if finding => ToolCallVisibility::HideAll,
        tools => tools,
    };
    let shell = store.thread(thread);
    let setup = t3_timeline_cards::setup(app, thread);
    let mut seen = Seen {
        thread: thread.clone(),
        detail: detail.revision,
        shell: shell.map(|thread| thread.revision),
        toggles: timeline.toggles,
        tools,
        sending: sending.iter().map(|message| message.id.clone()).collect(),
        setup: setup.map(|it| (it.phase, it.agent_started(), it.has_failed_stage())),
        print: 0,
    };
    let mut cache = timeline.laid.borrow_mut();
    if let Some((before, laid)) = &*cache {
        seen.print = before.print;
        if *before == seen {
            return Some(Rc::clone(laid));
        }
    }

    let active = detail.active_run();
    let working = shell.map_or(active.is_some(), |thread| thread.is_working());
    let since = shell
        .and_then(|thread| thread.working_since())
        .or_else(|| active.and_then(|run| run.started_at));
    let pending: HashSet<Id> = detail
        .pending_requests()
        .into_iter()
        .map(|request| request.id)
        .chain(detail.pending_questions().into_iter().map(|question| question.id))
        .collect();
    let live_agents: Vec<_> = detail.running_subagents().map(|agent| &*agent.id).collect();
    let lead = if detail.has_older() {
        Some(Lead::Older)
    } else {
        parent(app, thread, shell.map_or(&detail.thread, |thread| thread))
    };
    let mut print = DefaultHasher::new();
    derive::fingerprint(detail.items(), &detail.runs, &detail.attempts).hash(&mut print);
    (detail.rows_revision, detail.nodes.len(), working, since, &live_agents).hash(&mut print);
    for request in detail.requests.iter().filter(|request| pending.contains(&request.id)) {
        request.id.hash(&mut print);
    }
    seen.print = print.finish();

    let before = cache.take().filter(|(before, _)| before.thread == *thread);
    let same = before.as_ref().is_some_and(|(before, laid)| {
        (before.print, before.toggles, before.tools) == (seen.print, seen.toggles, seen.tools)
            && before.sending == seen.sending
            && before.setup == seen.setup
            && laid.lead == lead
    });
    if same {
        let laid = before?.1;
        *cache = Some((seen, Rc::clone(&laid)));
        return Some(laid);
    }

    let toggled = timeline.memories.get(thread).map(|memory| &memory.toggled);
    let none = HashSet::new();
    let input = Input {
        items: detail
            .rows()
            .iter()
            .filter_map(|row| Some((detail.item(&row.item)?, row.visibility)))
            .collect(),
        runs: &detail.runs,
        attempts: &detail.attempts,
        nodes: &detail.nodes,
        sending: &sending,
        live_agents: live_agents.into_iter().collect(),
        pending: pending.iter().map(|id| &**id).collect(),
        working,
        since,
        tools,
        setup,
        toggled: toggled.unwrap_or(&none),
    };
    let rows = derive::derive(&input);
    let version = before.map_or(1, |(_, laid)| laid.version + 1);
    let turns = turns(app, thread, &rows);
    let laid = Rc::new(Laid { version, lead, rows, turns });
    *cache = Some((seen, Rc::clone(&laid)));
    Some(laid)
}

/// The person's messages and the last thing the agent said to each.
fn turns(app: &App, thread: &ThreadRef, rows: &[Row]) -> Vec<Turn> {
    let detail = app.get::<Store>().detail(thread);
    let speaks = |id: &Id| {
        let item = detail.and_then(|detail| detail.item(id));
        item.is_some_and(|item| {
            matches!(&item.body, ItemBody::AssistantMessage(reply) if !reply.text.trim().is_empty())
        })
    };
    let mut turns: Vec<Turn> = Vec::new();
    for (row, it) in rows.iter().enumerate() {
        match &it.kind {
            RowKind::User { item, .. } => {
                turns.push(Turn { row, item: item.clone(), answer: None });
            }
            RowKind::Assistant { item, .. } if speaks(item) => {
                if let Some(turn) = turns.last_mut() {
                    turn.answer = Some(item.clone());
                }
            }
            _ => {}
        }
    }
    turns
}
