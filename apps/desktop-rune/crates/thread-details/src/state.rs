//! Whether the card is open, per thread, and which of its parts are folded.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use rune::Tx;
use t3_core::{App, ThreadRef};
use t3_prefs::ui_state;

use crate::POPUP;
use crate::live::{self, Live};

#[derive(Default)]
pub(crate) struct Details {
    /// The last frame had room to keep the card beside the conversation.
    pub pinned: Cell<bool>,
    /// The last frame drew the card in its popup.
    pub floated: Cell<bool>,
    /// The conversation moves aside for the card, so it fits in a narrower window.
    pub gets_room: Cell<bool>,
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

/// Whether the pinned card shows. It does until someone closes it, thread by thread.
pub(crate) fn is_pinned_open(app: &App, thread: &ThreadRef) -> bool {
    ui_state::get(app, &open_key(thread)).unwrap_or(true)
}

pub(crate) fn set_pinned_open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, open: bool) {
    save(app, &open_key(thread), open, true);
    live::sync(app);
    tx.animated();
}

pub(crate) fn is_open(app: &App, thread: &ThreadRef) -> bool {
    if state(app).pinned.get() { is_pinned_open(app, thread) } else { t3_ui::is_open(app, POPUP) }
}

/// The popup opened while the card has room to be pinned, so it closes again. Someone pressed the
/// toggle, or the window grew around a floating card, which then stays open as a pinned one.
pub(crate) fn settle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if !state(app).pinned.get() || !t3_ui::is_open(app, POPUP) {
        return;
    }
    t3_ui::close(app, tx, POPUP);
    let open = state(app).floated.replace(false) || !is_pinned_open(app, thread);
    set_pinned_open(app, tx, thread, open);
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
