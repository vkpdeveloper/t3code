//! The pieces every part of the card is built from.

use rune::{Color, Cursor, El, IntoPressHandler, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, disclosure_chevron, font, icon, motion};

use crate::state::{is_unfolded, set_unfolded};

pub(crate) const HEIGHT: f32 = 32.0;
const PAD: f32 = 10.0;

/// A titled group of rows, with its actions at the end of the title.
pub(crate) fn section(app: &App, title: &str, actions: Vec<El>, body: Vec<El>) -> El {
    let heading = row()
        .w_full()
        .min_h(HEIGHT)
        .px(PAD)
        .gap(8.0)
        .items_center()
        .child(
            text(title.to_owned())
                .font(font::TINY_MEDIUM)
                .color(app.colors.text_muted)
                .truncate()
                .shrink(),
        )
        .child(el().grow(1.0))
        .children(actions);
    unit().role("region").label(title).child(heading).child(col().w_full().pt(4.0).children(body))
}

/// The room around a section's rows.
pub(crate) fn unit() -> El {
    col().w_full().px(8.0).pt(8.0).pb(10.0)
}

/// A line of the card that does nothing when pressed.
pub(crate) fn line(key: impl Into<String>) -> El {
    row().key(key.into()).w_full().h(HEIGHT).px(PAD).gap(10.0).items_center().radius(8.0)
}

/// Makes any box answer a press the way every row here does.
pub(crate) fn pressable<M>(
    app: &App,
    row: El,
    label: impl Into<String>,
    press: impl IntoPressHandler<M>,
) -> El {
    row.role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .hover_fill(app.colors.row_highlight)
        .focus_ring(1.5, -1.5, app.colors.focus)
        .on_press(press)
}

pub(crate) fn mark(app: &App, glyph: Icon) -> El {
    icon(glyph, 16.0).color(app.colors.text_muted)
}

/// A row's words. They take the room that is left and shorten before anything else does.
pub(crate) fn name(app: &App, words: impl Into<String>) -> El {
    text(words.into())
        .font(font::ROW_MEDIUM)
        .color(app.colors.text_prose)
        .truncate()
        .min_w(0.0)
        .shrink()
        .grow(1.0)
}

pub(crate) fn note(words: impl Into<String>, color: Color) -> El {
    text(words.into()).font(font::SMALL).color(color).truncate().min_w(0.0).shrink()
}

/// A quiet square button at the end of a row or heading.
pub(crate) fn action(key: impl Into<String>, glyph: Icon, label: impl Into<String>) -> Button {
    Button::icon(glyph, label).key(key).kind(ButtonKind::GhostMuted).size(ButtonSize::Xs)
}

/// A heading's button that folds what is under it. `summary` stays readable while folded.
pub(crate) fn fold_button(
    app: &App,
    fold: String,
    default: bool,
    label: String,
    summary: El,
) -> El {
    let open = is_unfolded(app, &fold, default);
    let body = row()
        .key(format!("{fold}-toggle"))
        .h(20.0)
        .px(5.0)
        .gap(4.0)
        .items_center()
        .radius(4.0)
        .expanded(open)
        .child(summary)
        .child(disclosure_chevron(app, open, 12.0));
    pressable(app, body, label, move |app: &mut App, tx: &mut rune::Tx| {
        set_unfolded(app, tx, &fold, !open, default);
    })
}

/// "Show 3 more" and "Show less" for the rest of a list that starts short.
pub(crate) fn more<M>(
    app: &App,
    key: &str,
    open: bool,
    remaining: usize,
    press: impl IntoPressHandler<M>,
) -> El {
    let words = if open {
        t(app, "Show less", &[])
    } else {
        t3_prefs::t!(app, "Show {n} more", n = remaining as i64)
    };
    let body = line(format!("{key}-more"))
        .expanded(open)
        .child(disclosure_chevron(app, open, 16.0))
        .child(motion::label(words.clone(), font::ROW_MEDIUM, app.colors.text_muted));
    pressable(app, body, words, press)
}

/// A main action with a menu against its end. The line between them shows while either is in use.
pub(crate) fn split(app: &App, key: &str, main: El, end: El) -> El {
    let c = &app.colors;
    row()
        .key(key.to_owned())
        .w_full()
        .items_center()
        .radius(8.0)
        .hover_group()
        .child(main.w(0.0).grow(1.0).min_w(0.0))
        .child(el().w(1.0).h(16.0).fill(Color::TRANSPARENT).group_fill(c.border))
        .child(end)
}

/// The end half of [`split`] when it opens a menu.
pub(crate) fn split_chevron(app: &App, label: String) -> El {
    let c = &app.colors;
    row()
        .size(HEIGHT, HEIGHT)
        .center()
        .radius(8.0)
        .role("button")
        .label(label.clone())
        .help(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .hover_fill(c.row_highlight)
        .focus_ring(1.5, -1.5, c.focus)
        .child(mark(app, Icon::ChevronDown))
}

/// Added and removed lines, dim when there are none. `key` names what they count: rolling digits
/// look their last value up by key across the whole window.
pub(crate) fn line_counts(app: &App, key: &str, insertions: u64, deletions: u64) -> El {
    let c = &app.colors;
    let part = |part: &str, sign: char, count: u64, color| {
        let color = if count == 0 { c.text_faint } else { color };
        let count = t3_prefs::tr(app).count(count as i64);
        motion::number(app, format!("{part}-{key}"), format!("{sign}{count}"), font::MONO, color)
    };
    row()
        .gap(6.0)
        .items_center()
        .label(format!("+{insertions} -{deletions}"))
        .child(part("added", '+', insertions, c.success))
        .child(part("removed", '-', deletions, c.error))
}

/// Several lines for a tooltip; empty ones are left out.
pub(crate) fn lines(parts: impl IntoIterator<Item = Option<String>>) -> String {
    let parts: Vec<String> = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
    parts.join("\n")
}
