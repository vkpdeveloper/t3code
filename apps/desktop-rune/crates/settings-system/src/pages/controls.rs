//! Fields that save when the person is done with them, number fields and folded groups.

use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, disclosure_chevron, font, input, motion};

use super::Pages;

pub fn draft(app: &App, key: &str, saved: &str) -> TextEdit {
    app.get::<Pages>().drafts.shown(key, saved)
}

/// For `on_edit`: starts from the saved text the first time.
pub fn drafting(key: String, saved: String) -> impl Fn(&mut App) -> &mut TextEdit {
    move |app| app.get_mut::<Pages>().drafts.edit(&key, &saved)
}

/// The typed text, once. `None` when nothing was typed since the last save.
pub fn take_draft(app: &mut App, key: &str) -> Option<String> {
    app.get_mut::<Pages>().drafts.take(key)
}

/// For `on_key_preview`: Escape puts the saved text back.
pub fn discard(key: String) -> impl Fn(&mut App, &rune::KeyEvent, &mut Tx) -> bool {
    move |app, event, _| event.key == rune::Key::Escape && take_draft(app, &key).is_some()
}

/// A one-line field that saves on Return and when it loses focus.
pub fn text_field(
    app: &App,
    key: &str,
    label: String,
    saved: &str,
    placeholder: String,
    save: impl Fn(&mut App, String, &mut Tx) + 'static,
) -> El {
    let save = Rc::new(save);
    let commit = {
        let (key, saved) = (key.to_owned(), saved.to_owned());
        move |app: &mut App, tx: &mut Tx| {
            if let Some(typed) = take_draft(app, &key).filter(|typed| *typed != saved) {
                save(app, typed, tx);
            }
        }
    };
    let leave = commit.clone();
    let field = input(&draft(app, key, saved), label, FieldSize::Sm)
        .placeholder(placeholder)
        .on_edit(drafting(key.to_owned(), saved.to_owned()))
        .on_submit(commit)
        .on_key_preview(discard(key.to_owned()))
        .build(&app.kit);
    el().key(format!("{key}-field")).w_full().child(field).on_focus_within_change(
        move |app: &mut App, inside: bool, tx: &mut Tx| {
            if !inside {
                leave(app, tx);
            }
        },
    )
}

type Change = Rc<dyn Fn(&mut App, f64, &mut Tx)>;

/// A whole number with buttons to step it.
#[must_use]
pub struct Number {
    pub key: String,
    pub label: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Option<String>,
    /// Asks for a first value: whoever opens it focuses it, steps wait for Return, and Escape runs this.
    pub cancel: Option<Rc<dyn Fn(&mut App, &mut Tx)>>,
    /// The caller saves what was typed when focus leaves.
    pub owned: bool,
    pub change: Change,
}

impl Number {
    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let saved = whole(self.value);
        let edit = draft(app, &self.key, &saved);
        let shown = read(&edit.text).unwrap_or(self.value);
        let asking = self.cancel.is_some();
        let button = |icon: Icon, name: &str, word: &str, next: f64, off: bool| {
            let next = next.clamp(self.min, self.max);
            let (key, saved, change) = (self.key.clone(), saved.clone(), self.change.clone());
            Button::icon(icon, format!("{} {}", t(app, word, &[]), self.label))
                .key(format!("{}-{name}", self.key))
                .size(ButtonSize::Micro)
                .ghost()
                .disabled(off)
                .on_press(move |app, tx| {
                    let drafts = &mut app.get_mut::<Pages>().drafts;
                    if asking {
                        drafts.set(&key, &saved, &whole(next));
                    } else {
                        drafts.take(&key);
                        change(app, next, tx);
                    }
                })
                .build(app)
        };
        let less = ((shown / self.step).ceil() - 1.0) * self.step;
        let more = ((shown / self.step).floor() + 1.0) * self.step;
        let down = button(Icon::Minus, "down", "Decrease", less, shown <= self.min);
        let up = button(Icon::Plus, "up", "Increase", more, shown >= self.max);

        let commit = {
            let (key, change) = (self.key.clone(), self.change.clone());
            let (min, max, value) = (self.min, self.max, self.value);
            move |app: &mut App, tx: &mut Tx| match take_number(app, &key, min, max) {
                Some(typed) if typed != value || asking => change(app, typed, tx),
                None if asking => change(app, value, tx),
                _ => {}
            }
        };
        let submit = commit.clone();
        let (key, cancel) = (self.key.clone(), self.cancel.clone());
        let field = input(&edit, self.label.clone(), FieldSize::Compact)
            .on_edit(drafting(self.key.clone(), saved))
            .on_submit(submit)
            .on_key_preview(move |app: &mut App, event: &rune::KeyEvent, tx: &mut Tx| {
                let typed = app.get::<Pages>().drafts.typed(&key).is_some();
                if event.key != rune::Key::Escape || !(typed || asking) {
                    return false;
                }
                take_draft(app, &key);
                if let Some(cancel) = &cancel {
                    cancel(app, tx);
                }
                true
            });
        let unit = self
            .unit
            .as_ref()
            .map(|unit| text(unit.clone()).font(font::SMALL).color(c.text_muted).a11y_hidden());
        let number = row()
            .key(format!("{}-number", self.key))
            .gap(4.0)
            .items_center()
            .child(down)
            .child(el().key(format!("{}-field", self.key)).w(56.0).child(field.build(&app.kit)))
            .child(up)
            .children(unit);
        if self.owned {
            return number;
        }
        number.on_focus_within_change(move |app: &mut App, inside: bool, tx: &mut Tx| {
            if !inside {
                commit(app, tx);
            }
        })
    }
}

/// Puts the keyboard in the [`Number`] keyed `key` once it shows.
pub fn focus_number(tx: &mut Tx, key: &str) {
    tx.focus_next_in(format!("{key}-field"), true);
}

/// The typed number, once, kept in range. `None` without one that can be read.
pub fn take_number(app: &mut App, key: &str, min: f64, max: f64) -> Option<f64> {
    let typed = take_draft(app, key)?;
    Some(read(&typed)?.round().clamp(min, max))
}

fn whole(value: f64) -> String {
    format!("{value:.0}")
}

fn read(typed: &str) -> Option<f64> {
    let digits: String = typed.chars().filter(|c| !matches!(c, ',' | ' ' | '\u{a0}')).collect();
    digits.parse::<f64>().ok().filter(|value| value.is_finite())
}

/// Rows behind a header that opens them. `summary` shows beside the title.
pub fn folded(
    app: &App,
    key: &str,
    title: String,
    summary: Option<String>,
    wanted: &[&str],
    inside: impl FnOnce() -> El,
) -> El {
    let c = &app.colors;
    let open = app.get::<Pages>().unfolded.contains(key)
        || wanted.iter().any(|id| t3_settings_general::is_wanted(app, id));
    let header =
        {
            let key = key.to_owned();
            row()
                .key(format!("{key}-header"))
                .w_full()
                .h(40.0)
                .px(16.0)
                .gap(6.0)
                .items_center()
                .radius(10.0)
                .role("button")
                .label(title.clone())
                .expanded(open)
                .focusable(true)
                .press_on_return()
                .cursor(rune::Cursor::Pointer)
                .hover_fill(c.hover())
                .focus_ring(1.5, -1.5, c.focus)
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    let unfolded = &mut app.get_mut::<Pages>().unfolded;
                    if open {
                        unfolded.remove(&key);
                    } else {
                        unfolded.insert(key.clone());
                    }
                    tx.animated();
                })
                .child(text(title).font(font::BODY_MEDIUM).color(c.text_muted))
                .child(disclosure_chevron(app, open, 14.0))
                .child(el().grow(1.0))
                .children(summary.map(|line| {
                    text(line).font(font::SMALL).color(c.text_faint).truncate().shrink()
                }))
        };
    let body = if open { inside() } else { col() };
    col().w_full().child(header).child(motion::expand(format!("{key}-rows"), open, body))
}

/// Settings few people change, folded away. They open by themselves when search leads to one.
pub fn advanced(app: &App, key: &str, wanted: &[&str], rows: Vec<El>) -> El {
    folded(app, key, t(app, "Advanced", &[]), None, wanted, || {
        let mut inside = col().w_full();
        for row in rows {
            inside = inside.child(t3_ui::settings_line(app)).child(row);
        }
        inside
    })
}
