//! Whether the card is open, per thread, and which of its parts are folded.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use rune::Tx;
use t3_core::{App, ThreadRef};
use t3_prefs::ui_state;

use crate::live::{self, Live};

#[derive(Default)]
pub(crate) struct Details {
    /// The last frame had room for the card beside the conversation.
    pub clear: Cell<bool>,
    pub drag: Option<BlockDrag>,
    /// Rows shown in each list that starts short.
    pub shown: HashMap<String, usize>,
    /// Actions waiting for the server, by what they act on.
    pub busy: HashSet<String>,
    pub live: Live,
}

pub(crate) struct BlockDrag {
    pub block: &'static str,
    /// Where the pointer is, down the window.
    pub y: f32,
    /// The block it would take the place of, found while drawing.
    pub over: Cell<Option<&'static str>>,
}

pub(crate) fn state(app: &App) -> &Details {
    app.get::<Details>()
}

fn open_key(thread: &ThreadRef) -> String {
    format!("thread-details.open.{}/{}", thread.environment, thread.thread)
}

/// Until someone opens or closes a thread's card, it shows where it covers nothing.
pub(crate) fn is_open(app: &App, thread: &ThreadRef) -> bool {
    ui_state::get(app, &open_key(thread)).unwrap_or_else(|| state(app).clear.get())
}

pub(crate) fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let open = !is_open(app, thread);
    ui_state::set(app, &open_key(thread), &open);
    live::sync(app);
    tx.animated();
}

fn save(app: &mut App, key: &str, value: bool, default: bool) {
    if value == default { ui_state::remove(app, key) } else { ui_state::set(app, key, &value) }
}

/// `name` says what remembers the fold: a thread, see [`fold`], or something shared by them.
pub(crate) fn is_unfolded(app: &App, name: &str, default: bool) -> bool {
    ui_state::get(app, &format!("thread-details.fold.{name}")).unwrap_or(default)
}

pub(crate) fn set_unfolded(app: &mut App, tx: &mut Tx, name: &str, open: bool, default: bool) {
    save(app, &format!("thread-details.fold.{name}"), open, default);
    live::sync(app);
    tx.animated();
}

/// A fold's name when each thread keeps its own.
pub(crate) fn fold(thread: &ThreadRef, name: &str) -> String {
    format!("{name}.{}/{}", thread.environment, thread.thread)
}

/// How many rows of a list show; it starts at `first`.
pub(crate) fn shown(app: &App, list: &str, first: usize) -> usize {
    state(app).shown.get(list).copied().unwrap_or(first)
}

pub(crate) fn set_shown(app: &mut App, tx: &mut Tx, list: &str, count: usize) {
    app.get_mut::<Details>().shown.insert(list.to_owned(), count);
    live::sync(app);
    tx.animated();
}

pub(crate) fn is_busy(app: &App, what: &str) -> bool {
    state(app).busy.contains(what)
}

/// Marks an action as waiting. False when it already was, so the caller must not send it again.
pub(crate) fn begin(app: &mut App, tx: &mut Tx, what: &str) -> bool {
    tx.animated();
    app.get_mut::<Details>().busy.insert(what.to_owned())
}

pub(crate) fn finish(app: &mut App, tx: &mut Tx, what: &str) {
    app.get_mut::<Details>().busy.remove(what);
    tx.animated();
}
