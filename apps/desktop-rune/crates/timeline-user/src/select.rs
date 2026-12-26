//! What can be done with selected text.

use rune::{El, PopupItem, PopupMenu, Tx};
use t3_core::intent::{AddContext, OpenPanel, Panel};
use t3_core::{App, ChatPane, ThreadRef};
use t3_prefs::{t, t_in};
use t3_ui::{MenuItem, Toast};

const CITE: &str = "cite";
const SIDE_CHAT: &str = "side-chat";
const COPY: &str = "copy";

#[derive(Default)]
pub(crate) struct Selected(String);

fn actions(app: &App, thread: &ThreadRef, text: &str) -> Vec<(&'static str, String)> {
    let pane = ChatPane::of(app, thread);
    if pane.thread(app) != Some(thread)
        || text.trim().is_empty()
        || text.encode_utf16().nth(8000).is_some()
        || app.get::<t3_store::Store>().thread(thread).is_some_and(|it| it.is_provider_subagent())
    {
        return Vec::new();
    }
    let cite = t_in(app, "verb, button that quotes the selected text", "Cite", &[]);
    let mut actions = vec![(CITE, cite)];
    if pane == ChatPane::Main {
        actions.push((SIDE_CHAT, t(app, "Ask in side chat", &[])));
    }
    actions
}

fn native(app: &App, thread: &ThreadRef, text: &str, menu: PopupMenu) -> PopupMenu {
    let actions = actions(app, thread, text);
    if actions.is_empty() {
        return menu;
    }
    menu.separator().items(actions.into_iter().map(|(id, label)| PopupItem::new(id, label)))
}

fn picked(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    id: &str,
    text: &str,
    dialog: Option<&str>,
) {
    if id == COPY {
        return t3_ui::copy(tx, text.to_owned());
    }
    if !actions(app, thread, text).iter().any(|(action, _)| *action == id) {
        return;
    }
    if let Some(dialog) = dialog {
        t3_ui::close(app, tx, dialog);
    }
    if id == CITE {
        cite(app, tx, thread.clone(), text);
    } else {
        ask_in_side_chat(app, tx, thread.clone(), text);
    }
}

/// The timeline, an expanded page or an attachment.
pub fn area(
    app: &App,
    area: El,
    thread: &ThreadRef,
    key: &'static str,
    dialog: Option<&'static str>,
) -> El {
    let thread = thread.clone();
    if rune::popup_menu_supported() {
        let source = thread.clone();
        return area.selection_menu(
            move |app, ctx, menu| native(app, &source, ctx.text(), menu),
            move |app, id, ctx, tx| picked(app, tx, &thread, id, ctx.text(), dialog),
        );
    }
    // Linux has no native selection menus. Snapshot the text before the menu takes focus.
    let menu_key = format!("selection:{key}");
    let area = t3_ui::context_menu(app, &menu_key, area, |menu| {
        let text = &app.get::<Selected>().0;
        let item = |(id, title): (&'static str, String)| {
            let thread = thread.clone();
            MenuItem::new(title).key(id).on_select(move |app, tx| {
                let text = std::mem::take(&mut app.get_mut::<Selected>().0);
                picked(app, tx, &thread, id, &text, dialog);
            })
        };
        let menu = menu.item(item((COPY, t(app, "Copy", &[]))));
        let actions = actions(app, &thread, text);
        if actions.is_empty() {
            menu
        } else {
            menu.separator().items(actions.into_iter().map(item))
        }
    });
    area.on_secondary_press(move |app: &mut App, press, tx| {
        let Some(selection) = tx.text_selection() else { return };
        if selection.text.is_empty()
            || !selection.texts().iter().any(|part| part.path().contains(key))
        {
            return;
        }
        app.get_mut::<Selected>().0 = selection.text.to_string();
        t3_ui::open_menu_at(app, tx, &menu_key, [press.x, press.y]);
    })
}

/// Only the host menu can choose an action. A web page supplies the selected words.
pub fn web_menu(
    app: &App,
    tx: &mut Tx,
    thread: ThreadRef,
    text: String,
    point: (f32, f32),
    dialog: Option<&'static str>,
) {
    let copy = PopupItem::new(COPY, t(app, "Copy", &[]));
    let menu = native(app, &thread, &text, PopupMenu::new().item(copy));
    tx.popup_menu(menu, point, move |app, id, tx| {
        if let Some(id) = id {
            picked(app, tx, &thread, id, &text, dialog);
        }
    });
}

/// A few words that name a passage: its start, on one line.
pub fn excerpt(passage: &str) -> String {
    const LONGEST: usize = 60;
    let words = passage.split_whitespace().collect::<Vec<_>>().join(" ");
    // A label is embedded in a Markdown reference. Only its body may contain arbitrary text.
    let words = words.replace('[', "(").replace(']', ")").replace('\\', "/");
    match words.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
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
        && !actions(app, &thread, &selection.text).is_empty()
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
