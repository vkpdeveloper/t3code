//! The header of one file in a diff.

use std::rc::Rc;

use rune::{El, Tx, row, text};
use rune_kit::diff::FileStatus;
use t3_core::{App, motion::LAYOUT};
use t3_prefs::t;
use t3_ui::{ButtonSize, Icon, Toggle, copy_button, font, icon, motion};

use crate::look::{HEADER_HEIGHT, path_label, stat, status_mark};

pub struct FileHead<'a> {
    /// Tells it from the other headers of the diff.
    pub key: String,
    pub path: &'a str,
    pub previous: Option<&'a str>,
    pub status: FileStatus,
    pub changed: (usize, usize),
    pub folded: bool,
    pub viewed: bool,
    /// What pressing the path does.
    pub open: Option<Rc<dyn Fn(&mut App, &mut Tx)>>,
    /// Buttons beside Copy, there while the pointer or the keyboard is on the header.
    pub actions: Vec<El>,
    /// What stands at the end, after the counts.
    pub marks: Vec<El>,
}

/// Draws a header. What a press on it does is left to the caller.
pub fn file_head(app: &App, head: FileHead) -> El {
    let c = &app.colors;
    let FileHead { key, path, previous, status, changed, folded, viewed, .. } = head;
    let previous = previous.map(|previous| {
        row()
            .key("previous")
            .min_w(0.0)
            .shrink()
            .gap(6.0)
            .items_center()
            .child(path_label(app, previous))
            .child(icon(Icon::ArrowRight, 12.0).color(c.text_faint))
    });
    let mut name = row().key("path").min_w(0.0).shrink().child(path_label(app, path));
    if let Some(open) = head.open {
        name = name
            .key(format!("{key}-path"))
            .role("link")
            .label(t(app, "Open file", &[]))
            .on_press(move |app: &mut App, tx: &mut Tx| open(app, tx));
    }
    let (letter, hue) = status_mark(app, status);
    let letter = (status != FileStatus::Modified)
        .then(|| text(letter).key("status").font(font::TINY_MEDIUM).color(hue));
    let copied = path.to_owned();
    let label = t(app, "Copy file path", &[]);
    let copy = copy_button(app, &format!("{key}-copy"), &label, ButtonSize::Micro, move |_| {
        copied.clone()
    });
    let actions = row().gap(2.0).items_center().child(copy).children(head.actions);
    let subject = row()
        .key("subject")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .opacity(if viewed { 0.6 } else { 1.0 })
        .child(t3_ui::file_icon(path, 16.0))
        .children(previous)
        .child(name)
        .children(letter)
        .child(motion::reveal_on_hover(actions, key.clone()).key("actions"));
    let toggle_label = if folded { "Expand diff" } else { "Collapse diff" };
    row()
        .key(key)
        .w_full()
        .h(HEADER_HEIGHT)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .fill(c.surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .hover_fill(c.row_hover)
        .hover_group()
        .role("button")
        .label(t(app, toggle_label, &[]))
        .expanded(!folded)
        .child(t3_ui::disclosure_chevron(app, !folded, 14.0))
        .child(subject)
        .child(stat(app, changed.0, changed.1).key("stat"))
        .child(row().key("marks").pl(4.0).gap(8.0).items_center().children(head.marks))
}

/// Lets rows of a diff open and close on a spring, while what is keyed `key` stays where it is.
/// Without something to hold, a long list lands its rows at once.
pub fn spring_under(tx: &mut Tx, key: impl Into<String>) {
    tx.keep_on_screen(key);
    tx.animated();
    tx.motion(LAYOUT);
}

/// The box that says a file has been read.
pub fn viewed_mark(
    app: &App,
    key: String,
    on: bool,
    set: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    let label = t(app, "Viewed", &[]);
    Toggle::new(key, label.clone(), on).hide_label().on_change(set).checkbox(app).help(label)
}
