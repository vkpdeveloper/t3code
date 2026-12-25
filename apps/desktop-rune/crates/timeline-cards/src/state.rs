use std::cell::Cell;
use std::collections::{HashMap, HashSet};

use rune::Tx;
use t3_core::App;

use crate::{move_request::Move, plan::Save};

/// What the cards remember between frames, under keys made from item ids.
#[derive(Default)]
pub(crate) struct Cards {
    /// Whether each card is open, once someone has decided.
    pub open: HashMap<String, bool>,
    /// Buttons whose command is on its way.
    pub busy: HashSet<String>,
    pub failed: HashMap<String, String>,
    pub save: Option<Save>,
    pub moves: HashMap<String, Move>,
    /// When the next clock redraw is due, zero when none is.
    pub redraw_at: Cell<i64>,
}

pub(crate) fn cards(app: &mut App) -> &mut Cards {
    app.get_mut::<Cards>()
}

pub(crate) fn is_open(app: &App, key: &str, default: bool) -> bool {
    app.get::<Cards>().open.get(key).copied().unwrap_or(default)
}

pub(crate) fn set_open(app: &mut App, tx: &mut Tx, key: &str, open: bool) {
    cards(app).open.insert(key.to_owned(), open);
    tx.animated();
}

/// Whether a card's inside has to be built: it is open, or it may be on its way shut.
pub(crate) fn was_opened(app: &App, key: &str, default: bool) -> bool {
    default || app.get::<Cards>().open.contains_key(key)
}

pub(crate) fn is_busy(app: &App, key: &str) -> bool {
    app.get::<Cards>().busy.contains(key)
}

/// Marks a button as busy. False when it already is, as two presses can land in one frame.
pub(crate) fn begin(app: &mut App, tx: &mut Tx, key: &str) -> bool {
    let cards = cards(app);
    cards.failed.remove(key);
    tx.animated();
    cards.busy.insert(key.to_owned())
}

pub(crate) fn end(app: &mut App, tx: &mut Tx, key: &str) {
    cards(app).busy.remove(key);
    tx.animated();
}
