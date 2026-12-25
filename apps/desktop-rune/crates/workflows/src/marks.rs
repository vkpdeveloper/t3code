//! Small marks shared by the list, the question and the run: a run's track, a workflow's letters,
//! what a run is about, and key hints.

use rune::{Color, El, Tx, col, el, row, text};
use t3_core::App;
use t3_ui::{Icon, font, icon, keycaps, motion, pull_request_mark, rgb};

use crate::run::{Node, Reference, ReferenceKind, RunTone};
use crate::story;

const SLOTS: usize = 8;

pub fn tone(app: &App, tone: RunTone) -> Color {
    let c = &app.colors;
    match tone {
        RunTone::Input => c.attention,
        RunTone::Failed => c.error,
        RunTone::Working => c.link,
        RunTone::Quiet => c.text_muted,
        RunTone::Done => c.success,
    }
}

/// A run's steps as a fixed width track: done ones filled, the one it is on ringed.
pub fn track(app: &App, node: &Node) -> El {
    let c = &app.colors;
    let (_, state) = node.state(&t3_prefs::tr(app));
    let color = tone(app, state);
    let ended = node.run.ended_at.is_some();
    let done = node.run.progress.as_ref().map_or(0, |progress| progress.done);
    let filled = done.min(if ended { SLOTS } else { SLOTS - 1 });
    let dot = |index: usize| {
        let place = row().size(8.0, 8.0).center();
        let small = el().size(6.0, 6.0).radius(3.0);
        place.child(match index {
            _ if index < filled => small.fill(if ended { color } else { c.text_muted }),
            _ if index == filled && !ended => {
                el().size(8.0, 8.0).radius(4.0).fill(c.canvas).border(2.0, color)
            }
            _ => small.fill(c.canvas).border(1.0, c.border),
        })
    };
    let rail = el().absolute(2.0, 3.5).size(66.0, 1.0).fill(c.border);
    let dots = row().w_full().justify_between().children((0..SLOTS).map(dot));
    el().size(70.0, 8.0).child(rail).child(dots.absolute(0.0, 0.0).w(70.0))
}

/// Two letters that tell workflows apart at a glance.
pub fn chip(name: &str) -> El {
    const TONES: [u32; 5] = [0x38BDF8, 0xA78BFA, 0xFBBF24, 0x34D399, 0xFB7185];
    let (letters, tone) = story::chip(name, TONES.len() as u32);
    let color = rgb(TONES[tone as usize]);
    row()
        .size(20.0, 16.0)
        .center()
        .radius(4.0)
        .fill(color.alpha(0.16))
        .child(text(letters).font(font::MICRO).color(color))
}

fn reference_mark(app: &App, reference: &Reference) -> (Icon, Color) {
    let c = &app.colors;
    match (reference.what(), reference.state.as_deref()) {
        (ReferenceKind::PullRequest, Some(state)) => pull_request_mark(app, state),
        (ReferenceKind::PullRequest, None) => (Icon::GitPullRequestArrow, c.text_muted),
        (ReferenceKind::Issue, Some("open")) => (Icon::CircleDot, c.success),
        (ReferenceKind::Issue, Some("closed")) => {
            (Icon::CircleCheck, pull_request_mark(app, "merged").1)
        }
        (ReferenceKind::Issue, _) => (Icon::CircleDot, c.text_muted),
        (ReferenceKind::Thread, _) => (Icon::MessageSquare, c.text_muted),
        (ReferenceKind::Other, _) => (Icon::Link, c.text_muted),
    }
}

/// An issue, pull request or thread a run is about. Pressing it again closes what it opened.
pub fn reference(app: &App, reference: &Reference, open: bool, small: bool) -> El {
    let c = &app.colors;
    let label = reference.label();
    let title = Some(reference.title.as_str()).filter(|title| !title.is_empty() && *title != label);
    let name = title.map_or_else(|| label.clone(), |title| format!("{label} {title}"));
    let (mark, color) = reference_mark(app, reference);
    let style = if small { font::TINY } else { font::SMALL };
    let title = title.filter(|_| !small);
    let title = title.map(|title| text(title).font(style).color(c.text).truncate().shrink());
    let target = reference.clone();
    row()
        .key(format!("ref-{}-{}", reference.kind, reference.key))
        .max_w(288.0)
        .h(if small { 20.0 } else { 24.0 })
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, if open { c.accent } else { c.border })
        .hover_fill(c.row_hover)
        .role("button")
        .label(name.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .help_when_truncated(name)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            crate::workflows::open_reference(app, tx, &target);
        })
        .child(icon(mark, 12.0).color(color))
        .child(text(label).font(style).color(c.text_muted))
        .children(title)
}

/// A link the app has no view of its own for.
pub fn external(app: &App, label: &str, url: &str) -> El {
    let c = &app.colors;
    let to = url.to_owned();
    row()
        .key(format!("web-{url}"))
        .h(24.0)
        .px(4.0)
        .gap(4.0)
        .items_center()
        .radius(4.0)
        .role("link")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| t3_ui::open_link(app, tx, &to))
        .child(text(label.to_owned()).font(font::SMALL).color(c.text_muted))
        .child(icon(Icon::ExternalLink, 12.0).color(c.text_faint))
}

pub fn state_word(app: &App, node: &Node) -> El {
    let (word, state) = node.state(&t3_prefs::tr(app));
    text(word.clone())
        .key(format!("state-{word}"))
        .font(font::SMALL_MEDIUM)
        .color(tone(app, state))
        .transition(motion::pop())
}

pub fn hint(app: &App, keys: &[&str], does: String) -> El {
    let c = &app.colors;
    row()
        .gap(5.0)
        .items_center()
        .children(keys.iter().map(|key| keycaps(app, key)))
        .child(text(does).font(font::SMALL).color(c.text_faint))
}

/// A name and value per line, or plain lines when nothing has a name.
pub fn lines(app: &App, lines: &[(Option<String>, String)]) -> Option<El> {
    let c = &app.colors;
    let value =
        |value: &String| text(value.clone()).font(font::ROW).color(c.text).wrap().selectable(true);
    let line = |(label, said): &(Option<String>, String)| {
        let label = label.as_ref().map(|label| {
            let label = text(label.clone()).font(font::ROW).color(c.text_muted).truncate();
            col().w(132.0).child(label)
        });
        row()
            .w_full()
            .gap(16.0)
            .items_start()
            .children(label)
            .child(col().grow(1.0).w(0.0).child(value(said)))
    };
    (!lines.is_empty()).then(|| col().w_full().mt(12.0).gap(6.0).children(lines.iter().map(line)))
}
