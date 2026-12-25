//! Sending part of a file to the chat: the buttons beside a selection, and the comment form.

use std::time::Duration;

use rune::{Cx, El, Key, TextEdit, Tx, col, el, row};
use t3_core::intent::AddContext;
use t3_core::{App, motion};
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, after, text_area};

use crate::editor;
use crate::state::{FileKey, Files, TextFile};
use crate::text;

/// The buttons appear once the selection has rested this long, so they never chase the pointer.
const REST: Duration = Duration::from_millis(180);
const TOOLBAR: [f32; 2] = [186.0, 38.0];
const FORM: [f32; 2] = [340.0, 128.0];

pub struct Commenting {
    /// First and last line, counted from 1.
    pub lines: (u32, u32),
    /// The comment being written. None while only the buttons show.
    pub draft: Option<TextEdit>,
}

fn quiet(app: &mut App, key: &FileKey) {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    let writing = text.commenting.as_ref().is_some_and(|it| it.draft.is_some());
    if writing {
        return;
    }
    text.commenting = None;
    text.moves += 1;
    let (moves, key) = (text.moves, key.clone());
    if text.edit.selected().is_empty() {
        return;
    }
    after(app, REST, move |app, tx| {
        let Some(text) = app.get_mut::<Files>().text_mut(&key) else { return };
        if text.moves != moves || text.commenting.is_some() {
            return;
        }
        let (anchor, focus) = text.edit.range();
        let selection = anchor.min(focus)..anchor.max(focus);
        let lines = text::selected_lines(&text.edit.text, selection);
        text.commenting = lines.map(|lines| Commenting { lines, draft: None });
        tx.animated();
    });
}

pub fn changed(app: &mut App, key: &FileKey) {
    if let Some(file) = app.get_mut::<Files>().file_mut(key) {
        file.marked = None;
    }
    quiet(app, key);
}

pub fn scrolled(app: &mut App, key: &FileKey) {
    let text = app.get::<Files>().text(key);
    if text.is_some_and(|text| !text.edit.selected().is_empty()) {
        quiet(app, key);
    }
}

/// Selects whole lines, counted from 0, as the pointer moves along their numbers.
pub fn select_lines(app: &mut App, key: &FileKey, anchor: usize, line: usize) {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    let lines = (anchor.min(line) as u32 + 1, anchor.max(line) as u32 + 1);
    let bytes = text::line_bytes(&text.edit.text, lines.0, lines.1);
    text.edit.set_selection(bytes.start, bytes.end);
    text.moves += 1;
    text.commenting = Some(Commenting { lines, draft: None });
}

fn form_key(key: &FileKey) -> String {
    format!("{}:comment", key.id())
}

pub fn comment(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    if let Some(commenting) = &mut text.commenting {
        commenting.draft = Some(TextEdit::new(""));
        tx.focus_when_shown(form_key(key), false);
        tx.animated();
    }
}

/// Puts the buttons or the form away. Answers whether there was anything to put away.
pub fn dismiss(app: &mut App, tx: &mut Tx, key: &FileKey) -> bool {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return false };
    text.moves += 1;
    let Some(was) = text.commenting.take() else { return false };
    if was.draft.is_some() {
        tx.focus(editor::editor_key(key), false);
    }
    tx.animated();
    true
}

/// Attaches the lines, with the comment if there is one, to the next message.
fn send(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let files = app.get::<Files>();
    let Some((file, text)) = files.file(key).zip(files.text(key)) else { return };
    let Some(commenting) = &text.commenting else { return };
    let comment = commenting.draft.as_ref().map_or("", |draft| draft.text.as_str());
    let lines = commenting.lines;
    let code = &text.edit.text[text::line_bytes(&text.edit.text, lines.0, lines.1)];
    let language = editor::language(key).unwrap_or_default();
    let context = AddContext {
        thread: file.thread.clone(),
        label: format!("{} {}", key.name(), text::range_label(lines)),
        body: text::review_comment(&key.path, lines, language, code, comment),
    };
    dismiss(app, tx, key);
    app.emit(tx, context);
}

pub fn overlay(app: &App, cx: &mut Cx<App>, key: &FileKey, text: &TextFile) -> Option<El> {
    let commenting = text.commenting.as_ref()?;
    let [left, top, width, height] = cx.layout(&editor::body_key(key))?;
    let size = if commenting.draft.is_some() { FORM } else { TOOLBAR };
    let bytes = text::line_bytes(&text.edit.text, commenting.lines.0, commenting.lines.1);
    let [text_left, text_top, ..] = text.layout.text_rect()?;
    let first = text.layout.position_for_byte(bytes.start)?;
    let last = text.layout.position_for_byte(bytes.end)?;
    let above = text_top - top + first[1] - size[1] - 4.0;
    let below = text_top - top + last[1] + 22.0;
    // Out of view, the buttons would point at nothing.
    let gone = below < 0.0 || above + size[1] > height;
    if gone && commenting.draft.is_none() {
        return None;
    }
    let below = commenting.draft.is_some() || above < 4.0;
    let y = if below { text_top - top + last[1] + 22.0 } else { above };
    let y = y.clamp(4.0, (height - size[1] - 4.0).max(4.0));
    let x = (text_left - left).max(8.0).min((width - size[0] - 8.0).max(8.0));
    let card = match &commenting.draft {
        Some(draft) => form(app, key, draft, size[0].min(width - 16.0)),
        None => toolbar(app, key),
    };
    let anchor = if below { 0.0 } else { 1.0 };
    Some(card.absolute(x, y).transition(motion::popup(0.0, anchor)))
}

fn surface(app: &App, content: El) -> El {
    content.fill(app.colors.overlay).border(1.0, app.colors.overlay_border).radius(12.0)
}

fn toolbar(app: &App, key: &FileKey) -> El {
    let (quote, comment_on) = (key.clone(), key.clone());
    let button = |icon, label: String| {
        Button::new(label).lead(icon).kind(ButtonKind::Ghost).size(ButtonSize::Sm)
    };
    let quote =
        button(Icon::Quote, t_in(app, "verb, quotes selected code into the prompt", "Quote", &[]))
            .key("quote")
            .on_press(move |app, tx| send(app, tx, &quote));
    let comment = button(
        Icon::MessageCircle,
        t_in(app, "verb, adds a comment on selected code", "Comment", &[]),
    )
    .key("comment")
    .on_press(move |app, tx| comment(app, tx, &comment_on));
    let quote = quote.build(app).label(t(app, "Quote selection in composer", &[]));
    let comment = comment.build(app).label(t(app, "Comment on selection", &[]));
    let buttons = row().gap(2.0).padding(4.0).child(quote).child(comment);
    surface(app, buttons).key(format!("{}:toolbar", key.id())).role("toolbar").label(t(
        app,
        "Selection actions",
        &[],
    ))
}

fn form(app: &App, key: &FileKey, draft: &TextEdit, width: f32) -> El {
    let (lens, keys) = (key.clone(), key.clone());
    let (cancel, submit) = (key.clone(), key.clone());
    let label = t(app, "Comment on selection", &[]);
    let field = text_area(draft, label, 3, 3)
        .placeholder(t(app, "Add a comment…", &[]))
        .on_edit_opt(move |app: &mut App| {
            let commenting = app.get_mut::<Files>().text_mut(&lens)?.commenting.as_mut()?;
            commenting.draft.as_mut()
        })
        .on_key_preview(move |app: &mut App, event, tx: &mut Tx| match event.key {
            Key::Escape => dismiss(app, tx, &keys),
            Key::Enter if event.mods.primary() => {
                send(app, tx, &keys);
                true
            }
            _ => false,
        })
        .build(&app.kit)
        .key(form_key(key));
    let cancel = Button::new(t(app, "Cancel", &[]))
        .key("comment-cancel")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .on_press(move |app, tx| {
            dismiss(app, tx, &cancel);
        });
    let submit = Button::new(t_in(app, "verb, adds a comment on selected code", "Comment", &[]))
        .key("comment-submit")
        .primary()
        .size(ButtonSize::Xs)
        .disabled(draft.text.trim().is_empty())
        .on_press(move |app, tx| send(app, tx, &submit));
    let buttons = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(el().grow(1.0))
        .child(cancel.build(app))
        .child(submit.build(app));
    let card = col().w(width).gap(8.0).padding(8.0).child(field).child(buttons);
    surface(app, card).key(format!("{}:form", key.id()))
}
