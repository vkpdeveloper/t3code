//! What can be done with selected text.

use rune::{PopupItem, PopupMenu, SelectionMenuContext, Tx};
use t3_core::intent::{AddContext, Navigate};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::Toast;

use crate::footer::excerpt;

const CITE: &str = "cite";
const SIDE_CHAT: &str = "side-chat";

pub fn menu(app: &App, context: &SelectionMenuContext, menu: PopupMenu) -> PopupMenu {
    if context.text().trim().is_empty() || crate::current(app).is_none() {
        return menu;
    }
    let cite = t_in(app, "verb, button that quotes the selected text", "Cite", &[]);
    menu.separator()
        .item(PopupItem::new(CITE, cite))
        .item(PopupItem::new(SIDE_CHAT, t(app, "Ask in side chat", &[])))
}

pub fn picked(app: &mut App, id: &str, context: &SelectionMenuContext, tx: &mut Tx) {
    let Some(thread) = crate::current(app).cloned() else { return };
    match id {
        CITE => cite(app, tx, thread, context.text()),
        SIDE_CHAT => ask_in_side_chat(app, tx, thread, context.text()),
        _ => {}
    }
}

/// Quotes the selection in the next message.
pub fn cite_selection(app: &mut App, tx: &mut Tx) {
    let selected = tx.text_selection().map(|selection| selection.text.to_string());
    let thread = crate::current(app).cloned();
    if let (Some(selected), Some(thread)) = (selected, thread)
        && !selected.trim().is_empty()
    {
        cite(app, tx, thread, &selected);
    }
}

fn cite(app: &mut App, tx: &mut Tx, thread: ThreadRef, passage: &str) {
    app.emit(tx, AddContext { thread, label: excerpt(passage), body: passage.to_owned() });
    tx.clear_text_selection();
}

fn ask_in_side_chat(app: &mut App, tx: &mut Tx, source: ThreadRef, passage: &str) {
    let back = source.clone();
    let chat = t3_store::fork(app, tx, &source, None, true, None, move |app, tx, result| {
        if let Err(error) = result {
            let title = t(app, "Failed to start the side chat.", &[]);
            t3_ui::toast(app, tx, Toast::error(title).description(error.to_string()));
            app.emit(tx, Navigate(Route::Thread(back)));
        }
    });
    app.emit(tx, Navigate(Route::Thread(chat.clone())));
    cite(app, tx, chat, passage);
}
