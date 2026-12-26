//! What can be done with selected text.

use rune::{PopupItem, PopupMenu, SelectionMenuContext, Tx};
use t3_core::intent::{AddContext, OpenPanel, Panel};
use t3_core::{App, ChatPane, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::Toast;

use crate::footer::excerpt;

const CITE: &str = "cite";
const SIDE_CHAT: &str = "side-chat";

pub fn menu(
    app: &App,
    pane: ChatPane,
    context: &SelectionMenuContext,
    menu: PopupMenu,
) -> PopupMenu {
    if context.text().trim().is_empty()
        || pane.thread(app).is_none_or(|thread| {
            app.get::<t3_store::Store>().thread(thread).is_some_and(|it| it.is_provider_subagent())
        })
    {
        return menu;
    }
    let cite = t_in(app, "verb, button that quotes the selected text", "Cite", &[]);
    let menu = menu.separator().item(PopupItem::new(CITE, cite));
    if pane == ChatPane::Side {
        menu
    } else {
        menu.item(PopupItem::new(SIDE_CHAT, t(app, "Ask in side chat", &[])))
    }
}

pub fn picked(
    app: &mut App,
    pane: ChatPane,
    id: &str,
    context: &SelectionMenuContext,
    tx: &mut Tx,
) {
    let Some(thread) = pane.thread(app).cloned() else { return };
    match id {
        CITE => cite(app, tx, thread, context.text()),
        SIDE_CHAT => ask_in_side_chat(app, tx, thread, context.text()),
        _ => {}
    }
}

/// Quotes the selection in the next message.
pub fn cite_selection(app: &mut App, tx: &mut Tx) {
    let Some(selection) = tx.text_selection() else { return };
    let pane =
        if selection.texts().first().is_some_and(|text| text.path().contains(ChatPane::SIDE_KEY)) {
            ChatPane::Side
        } else {
            ChatPane::Main
        };
    if let Some(thread) = pane.thread(app).cloned()
        && !selection.text.trim().is_empty()
    {
        let passage = selection.text.to_string();
        cite(app, tx, thread, &passage);
    }
}

fn cite(app: &mut App, tx: &mut Tx, thread: ThreadRef, passage: &str) {
    if app.get::<t3_store::Store>().thread(&thread).is_some_and(|it| it.is_provider_subagent()) {
        return;
    }
    app.emit(tx, AddContext { thread, label: excerpt(passage), body: passage.to_owned() });
    tx.clear_text_selection();
}

fn ask_in_side_chat(app: &mut App, tx: &mut Tx, source: ThreadRef, passage: &str) {
    let target = std::rc::Rc::new(std::cell::OnceCell::<ThreadRef>::new());
    let made = target.clone();
    let parent = source.clone();
    let passage = passage.to_owned();
    let chat = t3_store::fork(app, tx, &source, None, true, None, move |app, tx, result| {
        if let Err(error) = result {
            let title = t(app, "Failed to start the side chat.", &[]);
            return t3_ui::toast(app, tx, Toast::error(title).description(error.to_string()));
        }
        if let Some(chat) = made.get().cloned() {
            app.emit(tx, OpenPanel { thread: parent, panel: Panel::Subagent(chat.clone()) });
            cite(app, tx, chat, &passage);
        }
    });
    _ = target.set(chat);
}
