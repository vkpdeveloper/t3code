//! What sits above the page: its dialogs, file pickers and select menus, and why it is not drawn.

use rune::{Align, El, Key, KeyEvent, ScrollSpec, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, font, icon, input};

use crate::live::{self, Live};
use crate::sessions::Session;
use crate::state::{browser, browser_mut};
use crate::stream::{FileChooser, PageDialog, SelectMenu, Size};
use crate::surface::Placed;

const STALLED: &str = "The server's browser loaded this page but is not drawing it. Try reloading, \
                       or open the page in a browser on this computer.";

pub fn view(app: &App, live: &Live, placed: Placed, page: Size) -> Vec<El> {
    let mut above = Vec::new();
    if live.overdue && live.control.dialog.is_none() {
        above.push(stalled(app));
    }
    if let Some(dialog) = &live.control.dialog {
        above.push(top(card(app, "browser-dialog").children(dialog_parts(app, live, dialog))));
    } else if let Some(chooser) = live.chooser.as_ref().filter(|_| live.control.is_yours()) {
        above.push(top(files(app, live, chooser)));
    }
    if let Some(menu) = live.menu.as_ref().filter(|_| live.control.is_yours()) {
        above.push(select_menu(app, menu, placed, page));
    }
    above
}

fn top(card: El) -> El {
    row().pin(Some(8.0), Some(8.0), Some(8.0), None).justify_center().child(card)
}

/// Takes presses, so none reach the page behind it.
fn card(app: &App, key: &str) -> El {
    let c = &app.colors;
    col()
        .key(key)
        .w_full()
        .max_w(384.0)
        .padding(12.0)
        .gap(10.0)
        .radius(10.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .transition(motion::popup(0.5, 0.0))
        .on_press(|_: &mut App, _: &mut Tx| {})
}

fn body(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::ROW).color(app.colors.text).wrap()
}

fn stalled(app: &App) -> El {
    let why = text(t(app, STALLED, &[]))
        .font(font::ROW)
        .color(app.colors.text_muted)
        .wrap()
        .max_w(420.0)
        .align(Align::Center);
    let open = browser(app).tab().and_then(Session::url).map(|url| {
        let url = url.to_owned();
        Button::new(t(app, "Open in browser", &[]))
            .key("browser-stalled-open")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .on_press(move |app, tx| t3_ui::open_link(app, tx, &url))
            .build(app)
    });
    let page = col().pin(Some(24.0), Some(0.0), Some(24.0), Some(0.0)).center().gap(12.0);
    page.child(why).children(open)
}

fn answer(app: &mut App, dialog: &PageDialog, accept: bool) {
    let reply = &browser(app).reply;
    let mut message = json!({ "type": "dialog", "accept": accept });
    if accept && dialog.kind == "prompt" {
        message["promptText"] = reply.text.text.clone().into();
    }
    if dialog.kind == "auth" {
        message["authChallengeId"] = json!(dialog.auth_challenge_id);
        if accept {
            message["username"] = reply.text.text.clone().into();
            message["password"] = reply.password.text.clone().into();
        }
    }
    live::send(app, message);
    browser_mut(app).reply = crate::state::Reply::default();
}

fn dialog_parts(app: &App, live: &Live, dialog: &PageDialog) -> Vec<El> {
    let c = &app.colors;
    let mut parts = Vec::new();
    if !dialog.message.is_empty() {
        let message = body(app, dialog.message.clone()).selectable(true);
        parts.push(col().w_full().max_h(200.0).scroll(ScrollSpec::default()).child(message));
    }
    if !live.control.is_yours() {
        let hint = text(t(app, "Take control to respond.", &[]));
        parts.push(hint.font(font::SMALL).color(c.text_muted).wrap());
        return parts;
    }
    let respond = |accept: bool| {
        let dialog = dialog.clone();
        move |app: &mut App, _: &mut Tx| answer(app, &dialog, accept)
    };
    let escape = |dialog: &PageDialog| {
        let dialog = dialog.clone();
        move |app: &mut App, event: &KeyEvent, _: &mut Tx| {
            let escapes = event.key == Key::Escape;
            if escapes {
                answer(app, &dialog, false);
            }
            escapes
        }
    };
    let reply = &browser(app).reply;
    let first = match &*dialog.kind {
        "prompt" => Some("Dialog response"),
        "auth" => Some("Username"),
        _ => None,
    };
    if let Some(label) = first {
        let label = t(app, label, &[]);
        let field = input(&reply.text, label.clone(), FieldSize::Compact)
            .on_edit(|app: &mut App| &mut browser_mut(app).reply.text)
            .on_submit(respond(true))
            .on_key_preview(escape(dialog))
            .autofocus();
        let field = if dialog.kind == "auth" { field.placeholder(label) } else { field };
        parts.push(el().key("browser-dialog-text").w_full().child(field.build(&app.kit)));
    }
    if dialog.kind == "auth" {
        let label = t(app, "Password", &[]);
        let field = input(&reply.password, label.clone(), FieldSize::Compact)
            .placeholder(label)
            .secure()
            .on_edit(|app: &mut App| &mut browser_mut(app).reply.password)
            .on_submit(respond(true))
            .on_key_preview(escape(dialog));
        parts.push(el().key("browser-dialog-password").w_full().child(field.build(&app.kit)));
    }
    let dismiss = (dialog.kind != "alert").then(|| {
        Button::new(t(app, "Dismiss", &[]))
            .key("dismiss")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .on_press(respond(false))
            .build(app)
    });
    let accept = Button::new(t(app, "Accept", &[]))
        .key("accept")
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Compact)
        .on_press(respond(true))
        .build(app);
    parts.push(row().gap(8.0).justify_end().children(dismiss).child(accept));
    parts
}

fn files(app: &App, live: &Live, chooser: &FileChooser) -> El {
    let (asks, choose) = if chooser.multiple {
        ("The page asks for files.", "Choose files")
    } else {
        ("The page asks for a file.", "Choose file")
    };
    let choose = t(app, choose, &[]);
    let (title, one) = (choose.clone(), !chooser.multiple);
    let extensions: Vec<String> = chooser
        .accept
        .split(',')
        .filter_map(|kind| kind.trim().strip_prefix('.').map(str::to_owned))
        .collect();
    let cancel = Button::new(t(app, "Cancel", &[]))
        .key("cancel")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Compact)
        .disabled(live.uploading)
        .on_press(|app, _| live::upload(app, Vec::new()))
        .build(app);
    let choose = Button::new(choose)
        .key("choose")
        .kind(ButtonKind::Primary)
        .size(ButtonSize::Compact)
        .busy(live.uploading)
        .on_press(move |_, tx| {
            let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
            let only = [("", extensions.as_slice())];
            let filters = if extensions.is_empty() { &[][..] } else { &only[..] };
            t3_ui::choose_files(tx, &title, filters, move |app, mut paths, _| {
                paths.truncate(if one { 1 } else { usize::MAX });
                live::upload(app, paths);
            });
        })
        .build(app);
    card(app, "browser-files")
        .child(body(app, t(app, asks, &[])))
        .child(row().gap(8.0).justify_end().child(cancel).child(choose))
}

/// A page's own `<select>`. Chromium draws these outside the page, so the frames never show them.
fn select_menu(app: &App, menu: &SelectMenu, placed: Placed, page: Size) -> El {
    const ROW: f32 = 28.0;
    const MOST: f32 = 280.0;
    let c = &app.colors;
    let room = browser(app).room;
    let [x, y] = placed.to_room(page, menu.x, menu.y);
    let [_, below] = placed.to_room(page, menu.x, menu.y + menu.height);
    let width = (menu.width * placed.scale(page)[0]).clamp(120.0, 320.0);
    let height = (menu.options.len() as f32 * ROW + 8.0).min(MOST);
    let top = if below + height > room[1] && y > height { y - height - 2.0 } else { below + 2.0 };
    let options = menu.options.iter().enumerate().map(|(index, option)| {
        let chosen = index as i64 == menu.selected_index;
        let id = menu.id.clone();
        let mark = el().size(14.0, 14.0);
        let option_row = row()
            .key(format!("option-{index}"))
            .w_full()
            .h(ROW)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .role("option")
            .a11y_selected(chosen)
            .child(if chosen { mark.child(icon(Icon::Check, 14.0).color(c.text)) } else { mark })
            .child(
                text(option.label.clone())
                    .font(font::ROW)
                    .color(if option.disabled { c.text_faint } else { c.text })
                    .truncate()
                    .shrink(),
            );
        if option.disabled {
            return option_row;
        }
        option_row.hover_fill(c.row_highlight).on_press(move |app: &mut App, _: &mut Tx| {
            choose_option(app, json!({ "type": "selectMenu", "id": id, "index": index }));
        })
    });
    let list = col()
        .key("browser-select")
        .absolute(x.min(room[0] - width).max(0.0), top.max(0.0))
        .w(width)
        .h(height)
        .padding(4.0)
        .radius(8.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .scroll(ScrollSpec::default())
        .role("listbox")
        .children(options);
    // Pressing anywhere else closes it, as in a browser.
    el().key("browser-select-cover")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(|app: &mut App, _: &mut Tx| {
            if let Some(live) = &mut browser_mut(app).live {
                live.menu = None;
            }
        })
        .child(list)
}

fn choose_option(app: &mut App, choice: Value) {
    live::send(app, choice);
    if let Some(live) = &mut browser_mut(app).live {
        live.menu = None;
    }
}
