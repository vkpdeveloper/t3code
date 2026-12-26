use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use rune::{El, Live, Tx};
use rune_kit::{ComboboxState, MenuState, SelectState};
use t3_core::App;

use crate::dialog::Confirm;
use crate::toast::Toasts;

/// What is open, by the key its caller gave it. Keys come and go with threads and rows, so closed
/// ones are dropped when the next popup opens.
#[derive(Default)]
pub(crate) struct Ui {
    pub popups: HashMap<String, MenuState>,
    pub points: HashMap<String, [f32; 2]>,
    pub selects: HashMap<String, SelectState>,
    pub comboboxes: HashMap<String, ComboboxState>,
    /// What the pointer is on, and the card that is open, which follows a moment later.
    pub hovering: Option<String>,
    pub hover_card: Option<String>,
    pub copied: HashMap<String, u64>,
    pub copies: u64,
    /// The last question stays after it is answered so it can fade out with its words.
    pub confirm: Option<Confirm>,
    pub toasts: Toasts,
    pub window_focused: Cell<bool>,
    /// How far each [`crate::motion::opening`] is open.
    pub openings: RefCell<HashMap<String, Live<f32>>>,
    /// Popups built inside the content of another one, while that content is being built.
    inner: RefCell<Option<Vec<El>>>,
}

/// Builds a popup's content and holds back the popups inside it. They are built first, so without
/// this a select in a dialog would open behind the dialog.
pub(crate) fn gather<C>(app: &App, content: impl FnOnce() -> C) -> (C, Vec<El>) {
    let inner = &app.get::<Ui>().inner;
    let outer = inner.replace(Some(Vec::new()));
    let content = content();
    (content, inner.replace(outer).unwrap_or_default())
}

/// Puts up a popup with the ones [`gather`] held back over it.
pub(crate) fn show<R>(app: &App, inner: Vec<El>, build: impl FnOnce(&mut Vec<El>) -> R) -> R {
    let mut layer = Vec::new();
    let built = build(&mut layer);
    layer.extend(inner);
    match &mut *app.get::<Ui>().inner.borrow_mut() {
        Some(outer) => outer.append(&mut layer),
        None => app.popups(|popups| popups.append(&mut layer)),
    }
    built
}

/// Opens the menu, popover, dialog or sheet drawn under `key`.
pub fn open(app: &mut App, tx: &mut Tx, key: &str) {
    let ui = app.get_mut::<Ui>();
    // Pressing a hover card's trigger hands it to the popover, including any pending hover.
    if ui.hovering.as_deref() == Some(key) {
        ui.hovering = None;
    }
    if ui.hover_card.as_deref() == Some(key) {
        ui.hover_card = None;
    }
    ui.popups.retain(|_, popup| popup.is_open());
    ui.popups.entry(key.to_owned()).or_default().open();
    tx.animated();
}

/// Closes whatever is open under `key`.
pub fn close(app: &mut App, tx: &mut Tx, key: &str) {
    let ui = app.get_mut::<Ui>();
    ui.points.remove(key);
    if let Some(popup) = ui.popups.get_mut(key) {
        popup.close();
    }
    if let Some(select) = ui.selects.get_mut(key) {
        select.close();
    }
    if let Some(combobox) = ui.comboboxes.get_mut(key) {
        combobox.close();
    }
    tx.animated();
}

/// Closes what was open on the page before, when another page opens over it or goes away.
pub(crate) fn close_all(app: &mut App) {
    let ui = app.get_mut::<Ui>();
    ui.points.clear();
    ui.hovering = None;
    ui.hover_card = None;
    ui.popups.values_mut().for_each(MenuState::close);
    ui.selects.values_mut().for_each(SelectState::close);
    ui.comboboxes.values_mut().for_each(ComboboxState::close);
}

pub fn toggle(app: &mut App, tx: &mut Tx, key: &str) {
    if is_open(app, key) { close(app, tx, key) } else { open(app, tx, key) }
}

/// Whether the menu, popover, dialog, sheet or select under `key` is open.
pub fn is_open(app: &App, key: &str) -> bool {
    let ui = app.get::<Ui>();
    ui.popups.get(key).is_some_and(MenuState::is_open)
        || ui.selects.get(key).is_some_and(SelectState::is_open)
        || ui.comboboxes.get(key).is_some_and(ComboboxState::is_open)
}
