//! Notes a bot keeps, which the user can write too.

use rune::{El, Key, KeyEvent, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, motion, text_area};

use super::{Part, details, details_mut, listed, read_part, row_button, small};
use crate::data::ask;
use crate::events::undoable;
use crate::model::MemoryNote;

const LONGEST: usize = 500;
const EDITOR: &str = "note-editor";

pub fn view(app: &App) -> El {
    let notes = listed(app, Part::Memory, &details(app).notes, |notes| {
        if notes.is_empty() {
            return small(app, t(app, "No notes yet.", &[]));
        }
        let rows = notes.iter().map(|note| motion::list_item(row_of(app, note), 0));
        col().w_full().gap(2.0).children(rows)
    });
    let empty = details(app).note.text.trim().is_empty();
    let field = text_area(&details(app).note, t(app, "New note", &[]), 1, 6)
        .placeholder(t(app, "Add a note", &[]))
        .on_edit(|app: &mut App| &mut details_mut(app).note)
        .on_change(|app: &mut App, _: &mut Tx| cut(&mut details_mut(app).note))
        .on_submit(add)
        .build(&app.kit)
        .key("new-note");
    let button = Button::new(t(app, "Add", &[]))
        .key("add")
        .size(ButtonSize::Sm)
        .disabled(empty)
        .on_press(add);
    col().w_full().gap(8.0).child(notes).child(
        row()
            .w_full()
            .gap(6.0)
            .items_end()
            .child(col().grow(1.0).min_w(0.0).child(field))
            // Centred on one line of text, at the end of a longer note.
            .child(col().pb(4.0).child(button.build(app))),
    )
}

fn cut(edit: &mut rune::TextEdit) {
    if edit.text.chars().count() > LONGEST {
        *edit = rune::TextEdit::new(edit.text.chars().take(LONGEST).collect::<String>());
    }
}

/// Calls the server about the open bot's notes and shows what they are then.
fn call(
    app: &App,
    method: &str,
    mut payload: Value,
    failed: &'static str,
    then: impl FnOnce(&mut App, &mut Tx) + Send + 'static,
) {
    let Some(at) = details(app).of.clone() else { return };
    payload["botId"] = json!(at.bot);
    let environment: EnvironmentId = at.environment.clone();
    ask(app, &environment, method, payload, failed, move |app, tx, answer| {
        if answer.is_some() {
            read_part(app, Part::Memory);
            then(app, tx);
        }
    });
}

fn add(app: &mut App, _: &mut Tx) {
    let words = details(app).note.text.trim().to_owned();
    if words.is_empty() {
        return;
    }
    let payload = json!({ "text": words });
    call(app, "bots.memoryAdd", payload, "Could not add the note", move |app, _| {
        let note = &mut details_mut(app).note;
        if note.text.trim() == words {
            *note = rune::TextEdit::default();
        }
    });
}

fn save(app: &mut App, _: &mut Tx) {
    let Some((id, edit)) = &details(app).editing else { return };
    let (id, words) = (id.clone(), edit.text.trim().to_owned());
    if words.is_empty() {
        return;
    }
    let payload = json!({ "noteId": id, "text": words });
    call(app, "bots.memoryUpdate", payload, "Could not save the note", move |app, _| {
        let editing = &mut details_mut(app).editing;
        if editing.as_ref().is_some_and(|(it, _)| *it == id) {
            *editing = None;
        }
    });
}

fn delete(app: &App, note: &MemoryNote) {
    let words = note.text.clone();
    let payload = json!({ "noteId": note.id });
    call(app, "bots.memoryDelete", payload, "Could not delete the note", move |app, tx| {
        let title = t(app, "Note deleted", &[]);
        undoable(app, tx, "bot-note", title, move |app, _| {
            let payload = json!({ "text": words });
            call(app, "bots.memoryAdd", payload, "Could not bring the note back", |_, _| {});
        });
    });
}

fn row_of(app: &App, note: &MemoryNote) -> El {
    let c = &app.colors;
    if let Some((_, edit)) = details(app).editing.as_ref().filter(|(id, _)| *id == note.id) {
        let leave = |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let leaves = event.key == Key::Escape;
            if leaves {
                details_mut(app).editing = None;
                tx.animated();
            }
            leaves
        };
        let field = text_area(edit, t(app, "Note", &[]), 1, 8)
            .on_edit(|app: &mut App| {
                let editing = &mut details_mut(app).editing;
                &mut editing.get_or_insert_with(Default::default).1
            })
            .on_submit(save)
            .on_key_preview(leave)
            .build(&app.kit)
            .key(EDITOR);
        let button = Button::new(t(app, "Save", &[]))
            .key("save")
            .size(ButtonSize::Sm)
            .disabled(edit.text.trim().is_empty())
            .on_press(save);
        return row()
            .key(format!("note-{}", note.id))
            .w_full()
            .gap(6.0)
            .items_end()
            .child(col().grow(1.0).min_w(0.0).child(field))
            .child(button.build(app));
    }
    let (edited, deleted) = (note.clone(), note.clone());
    let group = format!("note-{}", note.id);
    let remove =
        row_button("delete", Icon::Trash2, t(app, "Delete note", &[]), ButtonKind::GhostDanger)
            .on_press(move |app: &mut App, _: &mut Tx| delete(app, &deleted));
    row()
        .key(group.clone())
        .hover_group()
        .w_full()
        .gap(4.0)
        .items_start()
        .child(
            text(note.text.clone())
                .key("text")
                .font(font::SMALL)
                .color(c.text)
                .wrap()
                .grow(1.0)
                .shrink()
                .px(4.0)
                .py(3.0)
                .radius(4.0)
                .hover_fill(c.row_hover)
                .role("button")
                .label(note.text.clone())
                .focusable(true)
                .press_on_return()
                .focus_ring(1.5, -1.5, c.focus)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    let edit = rune::TextEdit::new(edited.text.clone());
                    details_mut(app).editing = Some((edited.id.clone(), edit));
                    tx.focus_when_shown(EDITOR, false);
                    tx.animated();
                }),
        )
        .child(motion::reveal_on_hover(remove.build(app), group))
}
