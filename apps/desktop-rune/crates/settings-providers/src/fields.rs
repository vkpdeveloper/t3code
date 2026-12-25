//! Text fields that save when focus leaves them or Return is pressed.

use std::collections::{HashMap, HashSet};

use rune::{El, TextEdit, Tx, col, el, text};
use rune_kit::TextInput;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{FieldSize, font, input};

#[derive(Default)]
pub struct Fields {
    drafts: HashMap<String, Draft>,
    revealed: HashSet<String>,
    open: HashSet<String>,
}

struct Draft {
    edit: TextEdit,
    /// The saved value this text started from. A different one now means the text is out of date.
    base: String,
    editing: bool,
    error: Option<String>,
}

impl Draft {
    fn new(value: &str) -> Self {
        Self { edit: TextEdit::new(value), base: value.into(), editing: false, error: None }
    }

    fn is_current(&self, value: &str) -> bool {
        self.editing || self.error.is_some() || self.base == value
    }
}

fn draft<'a>(app: &'a mut App, key: &str, value: &str) -> &'a mut Draft {
    let drafts = &mut app.get_mut::<Fields>().drafts;
    let draft = drafts.entry(key.to_owned()).or_insert_with(|| Draft::new(value));
    if !draft.is_current(value) {
        *draft = Draft::new(value);
    }
    draft
}

/// `save` gets the trimmed text and says why it cannot be kept.
pub fn saved_field(
    app: &App,
    key: &str,
    label: impl Into<String>,
    value: &str,
    style: impl FnOnce(TextInput) -> TextInput,
    save: impl Fn(&mut App, &mut Tx, &str) -> Result<(), String> + Clone + 'static,
) -> El {
    let unsaved = TextEdit::new(value);
    let draft_now = app.get::<Fields>().drafts.get(key).filter(|draft| draft.is_current(value));
    let error = draft_now.and_then(|draft| draft.error.clone());
    let owned = || (key.to_owned(), value.to_owned());

    let (id, base) = owned();
    let field = input(draft_now.map_or(&unsaved, |draft| &draft.edit), label, FieldSize::Md)
        .invalid(error.is_some())
        .on_edit(move |app: &mut App| &mut draft(app, &id, &base).edit);
    let (id, base) = owned();
    let on_return = save.clone();
    let field = style(field)
        .on_submit(move |app: &mut App, tx: &mut Tx| commit(app, tx, &id, &base, &on_return));
    let (id, base) = owned();
    let field = field
        .on_focus_change(move |app: &mut App, focused: bool, tx: &mut Tx| {
            draft(app, &id, &base).editing = focused;
            if !focused {
                commit(app, tx, &id, &base, &save);
            }
        })
        .build(&app.kit)
        .key(key.to_owned());
    col().w_full().gap(4.0).child(field).children(error.map(|error| error_line(app, error)))
}

fn commit(
    app: &mut App,
    tx: &mut Tx,
    key: &str,
    base: &str,
    save: &impl Fn(&mut App, &mut Tx, &str) -> Result<(), String>,
) {
    let draft_now = draft(app, key, base);
    let value = draft_now.edit.text.trim().to_owned();
    let result = if value == draft_now.base { Ok(()) } else { save(app, tx, &value) };
    let draft_now = draft(app, key, base);
    draft_now.error = result.err();
    if draft_now.error.is_none() {
        let editing = draft_now.editing;
        *draft_now = Draft { editing, ..Draft::new(&value) };
    }
}

pub fn error_line(app: &App, error: impl Into<String>) -> El {
    text(error.into()).font(font::SMALL).color(app.colors.error).wrap()
}

/// An email that shows itself on a press.
pub fn email(app: &App, address: &str) -> El {
    let c = &app.colors;
    let revealed = app.get::<Fields>().revealed.contains(address);
    let (shown, hint) = if revealed {
        (address.to_owned(), t!(app, "Click to hide email"))
    } else {
        ("•".repeat(address.chars().count().min(16)), t!(app, "Click to reveal email"))
    };
    let address = address.to_owned();
    el().key(format!("email-{address}"))
        .radius(4.0)
        .px(2.0)
        .hover_fill(c.row_hover)
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .role("button")
        .label(hint.clone())
        .help(hint)
        .child(text(shown).font(font::SMALL).color(c.text_muted).truncate())
        .on_press(move |app: &mut App, _: &mut Tx| {
            flip(&mut app.get_mut::<Fields>().revealed, &address)
        })
}

pub fn is_open(app: &App, key: &str) -> bool {
    app.get::<Fields>().open.contains(key)
}

pub fn toggle(app: &mut App, key: &str) {
    flip(&mut app.get_mut::<Fields>().open, key);
}

fn flip(set: &mut HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_owned());
    }
}
