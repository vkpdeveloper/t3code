//! What the window remembers: open sessions, how each thread arranges them, and what the servers
//! say is running.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{Live, TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{t, ui_state};

use crate::find::Find;
use crate::hover::Checked;
use crate::layout::{Layout, next_id};
use crate::session::{Key, Session};

/// The drawer and the right panel each arrange a thread's terminals their own way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Surface {
    Drawer,
    Panel,
}

impl Surface {
    pub fn name(self) -> &'static str {
        match self {
            Self::Drawer => "terminal-drawer",
            Self::Panel => "terminal-panel",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub surface: Surface,
    pub thread: ThreadRef,
}

impl Place {
    pub fn drawer(thread: &ThreadRef) -> Self {
        Self { surface: Surface::Drawer, thread: thread.clone() }
    }

    pub fn panel(thread: &ThreadRef) -> Self {
        Self { surface: Surface::Panel, thread: thread.clone() }
    }

    fn stored(&self) -> String {
        let ThreadRef { environment, thread } = &self.thread;
        format!("{}.{environment}.{thread}", self.surface.name())
    }
}

#[derive(Default)]
pub struct Terminals {
    pub sessions: HashMap<Key, Session>,
    /// Counts views, to know which hidden session was used last.
    pub clock: u64,
    pub find: Option<Find>,
    /// What was last searched for, kept for the next search.
    pub query: TextEdit,
    /// The measured width of a character, and the font it is for.
    pub advance: Option<(String, f32)>,
    /// Paths the pointer passed over in output.
    pub files: HashMap<(EnvironmentId, String), Checked>,
    /// The height of each thread's drawer, moving while it opens and shuts.
    pub rooms: RefCell<HashMap<ThreadRef, Live<f32>>>,
    layouts: RefCell<HashMap<Place, Layout>>,
    feeds: HashMap<EnvironmentId, Feed>,
    /// Closed here, until the server says so too.
    closing: HashSet<Key>,
}

/// One server's list of terminals.
struct Feed {
    _stream: Option<Subscription>,
    manager: Option<String>,
    terminals: HashMap<Key, Summary>,
}

struct Summary {
    label: String,
    busy: bool,
    cwd: String,
}

pub fn current_thread(app: &App) -> Option<ThreadRef> {
    match &app.route {
        Route::Thread(thread) => Some(thread.clone()),
        _ => None,
    }
}

pub fn layout(app: &App, place: &Place) -> Layout {
    let terminals = app.get::<Terminals>();
    if let Some(layout) = terminals.layouts.borrow().get(place) {
        return layout.clone();
    }
    let mut layout = ui_state::get::<Layout>(app, &place.stored()).unwrap_or_default();
    follow(app, place, &mut layout, &HashSet::new());
    terminals.layouts.borrow_mut().insert(place.clone(), layout.clone());
    layout
}

pub fn change(app: &mut App, place: &Place, change: impl FnOnce(&mut Layout)) {
    let before = layout(app, place);
    let mut after = before.clone();
    change(&mut after);
    if after == before {
        return;
    }
    if after == Layout::default() {
        ui_state::remove(app, &place.stored());
    } else {
        ui_state::set(app, &place.stored(), &after);
    }
    app.get_mut::<Terminals>().layouts.get_mut().insert(place.clone(), after);
}

/// Where a terminal is shown.
pub fn place_of(app: &App, key: &Key) -> Place {
    let panel = Place::panel(&key.thread);
    if layout(app, &panel).contains(&key.id) { panel } else { Place::drawer(&key.thread) }
}

/// `before` is what the server listed until now.
fn follow(app: &App, place: &Place, layout: &mut Layout, before: &HashSet<Key>) {
    let terminals = app.get::<Terminals>();
    let Some(feed) = terminals.feeds.get(&place.thread.environment) else { return };
    let here = |key: &&Key| key.thread == place.thread;
    let seen = before.iter().filter(here).map(|key| key.id.to_string()).collect();
    let mut listed: Vec<String> = feed
        .terminals
        .keys()
        .filter(here)
        .filter(|key| !terminals.closing.contains(key))
        .map(|key| key.id.to_string())
        .collect();
    listed.sort_by_key(|id| (number(id).unwrap_or(u32::MAX), id.clone()));
    // A terminal nobody here has placed goes to the drawer, not to both.
    let other = match place.surface {
        Surface::Panel => {
            listed.retain(|id| layout.contains(id));
            None
        }
        Surface::Drawer => {
            let panel = Place::panel(&place.thread);
            Some(self::layout(app, &panel))
        }
    };
    if let Some(panel) = other {
        listed.retain(|id| !panel.contains(id));
    }
    layout.reconcile(&listed, &seen);
}

fn reconcile(app: &mut App, thread: &ThreadRef, before: &HashSet<Key>) {
    for place in [Place::panel(thread), Place::drawer(thread)] {
        let loaded = app.get::<Terminals>().layouts.borrow().contains_key(&place);
        if loaded {
            let mut next = layout(app, &place);
            follow(app, &place, &mut next, before);
            change(app, &place, |layout| *layout = next);
        }
    }
}

/// Follows a server's list of terminals.
pub fn connect(app: &mut App, environment: &EnvironmentId) {
    let for_events = environment.clone();
    let stream = app.subscribe(
        environment,
        "subscribeTerminalMetadata",
        json!({}),
        move |app, _: &mut Tx, event| {
            if let StreamEvent::Values(values) = event {
                values.iter().for_each(|value| heard(app, &for_events, value));
            }
        },
    );
    let feeds = &mut app.get_mut::<Terminals>().feeds;
    let feed = feeds.entry(environment.clone()).or_insert_with(|| Feed {
        _stream: None,
        manager: None,
        terminals: HashMap::new(),
    });
    feed._stream = stream;
}

pub fn disconnect(app: &mut App, environment: &str) {
    if let Some(feed) = app.get_mut::<Terminals>().feeds.get_mut(environment) {
        feed._stream = None;
    }
}

fn summary(environment: &EnvironmentId, value: &Value) -> Option<(Key, Summary)> {
    let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let thread = ThreadRef { environment: environment.clone(), thread: text("threadId").into() };
    let summary = Summary {
        label: text("label"),
        busy: value.get("hasRunningSubprocess").and_then(Value::as_bool) == Some(true),
        cwd: text("cwd"),
    };
    (value.get("terminalId")?.is_string())
        .then(|| (Key { thread, id: text("terminalId").into() }, summary))
}

fn heard(app: &mut App, environment: &EnvironmentId, event: &Value) {
    let terminals = app.get_mut::<Terminals>();
    let Some(feed) = terminals.feeds.get_mut(environment) else { return };
    let mut before: HashSet<Key> = feed.terminals.keys().cloned().collect();
    let mut threads: HashSet<ThreadRef> = HashSet::new();
    match event.get("type").and_then(Value::as_str) {
        Some("snapshot") => {
            let manager = event.get("managerId").and_then(Value::as_str).map(str::to_owned);
            if manager != feed.manager {
                // A restarted server forgot its shells. The next attach starts them again.
                before.clear();
                feed.manager = manager;
            }
            let listed = event.get("terminals").and_then(Value::as_array);
            let listed = listed.into_iter().flatten();
            let fresh: HashMap<_, _> =
                listed.filter_map(|value| summary(environment, value)).collect();
            threads.extend(feed.terminals.keys().chain(fresh.keys()).map(|k| k.thread.clone()));
            feed.terminals = fresh;
        }
        Some("upsert") => {
            let found = event.get("terminal").and_then(|value| summary(environment, value));
            let Some((key, summary)) = found else { return };
            if !feed.terminals.contains_key(&key) {
                threads.insert(key.thread.clone());
            }
            feed.terminals.insert(key, summary);
        }
        Some("remove") => {
            let Some((key, _)) = summary(environment, event) else { return };
            feed.terminals.remove(&key);
            terminals.closing.remove(&key);
            threads.insert(key.thread);
        }
        _ => return,
    }
    threads.iter().for_each(|thread| reconcile(app, thread, &before));
}

pub fn closing(app: &mut App, key: &Key) {
    app.get_mut::<Terminals>().closing.insert(key.clone());
}

/// The server answered. When it could not close the terminal, its list brings it back.
pub fn closed(app: &mut App, key: &Key, done: bool) {
    let terminals = app.get_mut::<Terminals>();
    terminals.closing.remove(key);
    if done && let Some(feed) = terminals.feeds.get_mut(&key.thread.environment) {
        feed.terminals.remove(key);
    }
}

/// An id no terminal of the thread uses, here or on the server.
pub fn free_id(app: &App, thread: &ThreadRef) -> String {
    let drawer = layout(app, &Place::drawer(thread));
    let panel = layout(app, &Place::panel(thread));
    let terminals = app.get::<Terminals>();
    let feed = terminals.feeds.get(&thread.environment);
    next_id(|id| {
        let key = Key::new(thread, id);
        drawer.contains(id)
            || panel.contains(id)
            || terminals.closing.contains(&key)
            || feed.is_some_and(|feed| feed.terminals.contains_key(&key))
    })
}

fn number(id: &str) -> Option<u32> {
    id.strip_prefix("term-").or_else(|| id.strip_prefix("terminal-"))?.parse().ok()
}

/// What runs in the terminal, or its number while it waits at a prompt.
pub fn label(app: &App, key: &Key) -> String {
    let summary = app
        .get::<Terminals>()
        .feeds
        .get(&key.thread.environment)
        .and_then(|feed| feed.terminals.get(key));
    if let Some(summary) = summary
        && summary.busy
    {
        let title = crate::session::get(app, key)
            .and_then(|session| session.shared.engine.lock().title.clone());
        if let Some(title) = title {
            return title;
        }
        if !summary.label.is_empty() {
            return summary.label.clone();
        }
    }
    match number(&key.id) {
        Some(number) => {
            t(app, "Terminal {number}", &[("number", number.to_string().as_str().into())])
        }
        None => key.id.to_string(),
    }
}

/// The folder the shell is in, as far as the server knows.
pub fn folder(app: &App, key: &Key) -> Option<String> {
    let feed = app.get::<Terminals>().feeds.get(&key.thread.environment);
    feed.and_then(|feed| feed.terminals.get(key))
        .map(|summary| summary.cwd.clone())
        .filter(|cwd| !cwd.is_empty())
        .or_else(|| crate::session::cwd(app, &key.thread))
}

pub fn key(place: &Place, id: &str) -> Key {
    Key { thread: place.thread.clone(), id: Arc::from(id) }
}
