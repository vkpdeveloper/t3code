//! Small pieces several of the views share.

use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, text};
use t3_core::intent::{Navigate, OpenPanel, Panel};
use t3_core::{App, Route, ThreadRef};
use t3_ui::{Icon, font, icon, label_badge};

use crate::detail_state::DetailKey;
use crate::model::{Actor, IssueState, Label};
use crate::state::issues_mut;
use crate::words::{actor_name, ago, full_time, label_color, state_mark};

pub fn state_glyph(app: &App, state: &IssueState, size: f32) -> El {
    let (mark, color) = state_mark(app, state);
    icon(mark, size).color(color).label(state.name.clone())
}

/// Faint small text that gives way when the line is short of room.
pub fn faint(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::SMALL).color(app.colors.text_muted).truncate().shrink()
}

pub fn person(app: &App, actor: Option<&Actor>, style: TextStyle, ink: Color) -> El {
    let name = actor_name(actor);
    let picture = actor.and_then(|actor| actor.avatar_url.as_deref());
    row()
        .gap(5.0)
        .items_center()
        .shrink()
        .min_w(0.0)
        .child(t3_images::person(app, name, picture, 16.0))
        .child(text(name.to_owned()).font(style).color(ink).truncate().shrink())
}

pub fn chip(app: &App, label: &Label) -> El {
    label_badge(app, label.name.clone(), label_color(app, label)).max_w(192.0)
}

/// "2 hours ago", with the exact time on hover.
pub fn when(app: &App, iso: &str) -> El {
    text(ago(app, iso)).font(font::SMALL).color(app.colors.text_muted).help(full_time(app, iso))
}

/// A quiet sentence where a list would be.
pub fn note(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::ROW).color(app.colors.text_muted).wrap()
}

/// Words underlined under the pointer that run `press`.
pub fn text_link(
    app: &App,
    key: String,
    words: String,
    style: TextStyle,
    color: Color,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    row()
        .key(key)
        .shrink()
        .min_w(0.0)
        .role("link")
        .label(words.clone())
        .focusable(true)
        .press_on_return()
        .radius(3.0)
        .focus_ring(1.5, 0.0, c.focus)
        .cursor(Cursor::Pointer)
        .hover_group()
        .on_press(press)
        .child(text(words).font(style).color(color).truncate().shrink())
        .child(
            el().pin(Some(0.0), None, Some(0.0), Some(1.0))
                .h(1.0)
                .fill(color)
                .group_opacity(0.0, 1.0),
        )
}

/// Opens an issue or pull request beside the one shown: in the thread's panel, or in the page's.
pub fn open_beside(
    app: &mut App,
    tx: &mut Tx,
    from: &DetailKey,
    thread: Option<&ThreadRef>,
    pull_request: bool,
    url: &str,
) {
    let (environment, url) = (from.0.clone(), url.to_owned());
    let Some(thread) = thread else {
        let state = issues_mut(app);
        if pull_request {
            state.pull_request = Some((environment, url));
            state.selected = Some(from.clone());
        } else {
            state.pull_request = None;
            state.selected = Some((environment, url));
        }
        tx.animated();
        // The tasks page shows an issue too, and has no room for what it leads to.
        if app.route != Route::Page("issues") {
            app.emit(tx, Navigate(Route::Page("issues")));
        }
        return;
    };
    let panel = if pull_request {
        Panel::PullRequest { environment, url }
    } else {
        Panel::Issue { environment, url }
    };
    app.emit(tx, OpenPanel { thread: thread.clone(), panel });
}

/// Two or three avatars overlapping, for a row's end.
pub fn faces(app: &App, people: &[Actor]) -> Option<El> {
    if people.is_empty() {
        return None;
    }
    let names: Vec<&str> = people.iter().map(Actor::shown).collect();
    let shown = &people[..people.len().min(3)];
    let faces = shown.iter().enumerate().map(|(at, person)| {
        el().absolute(at as f32 * 12.0, 0.0)
            .size(18.0, 18.0)
            .center()
            .radius(9.0)
            .fill(app.colors.canvas)
            .child(t3_images::person(app, person.shown(), person.avatar_url.as_deref(), 16.0))
    });
    let width = 18.0 + (shown.len() as f32 - 1.0) * 12.0;
    Some(el().size(width, 18.0).help(names.join(", ")).children(faces))
}

/// One of the detail's properties: its name and then the value, or the value below in the column
/// at the side.
pub fn property(app: &App, mark: Icon, name: String, value: El, below: bool) -> El {
    let c = &app.colors;
    if below {
        let name = text(name).font(font::SMALL_MEDIUM).color(c.text_muted);
        let value = row().w_full().min_h(24.0).items_center().child(value);
        return col().w_full().gap(4.0).child(name).child(value);
    }
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .child(
            row()
                .w(108.0)
                .h(24.0)
                .gap(8.0)
                .items_center()
                .child(icon(mark, 14.0).color(c.text_muted))
                .child(text(name).font(font::SMALL).color(c.text_muted)),
        )
        .child(row().min_h(24.0).grow(1.0).min_w(0.0).shrink().items_center().child(value))
}
