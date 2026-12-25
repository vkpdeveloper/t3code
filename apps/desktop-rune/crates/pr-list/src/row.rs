//! One pull request in the list.

use rune::{Color, El, PointerPress, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{Icon, Tone, font, host_icon, icon, label_badge, open_menu_at, pull_request_mark, rgb};

use crate::actions;
use crate::load::environment_label;
use crate::model::{Checks, Entry, Label, Mergeability, Review, Row, State};
use crate::state::{state, state_mut};

pub const HEIGHT: f32 = 58.0;
pub const MENU: &str = "pull-request-row-menu";

/// What the rows take from the list around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    pub narrow: bool,
    pub labels: usize,
    pub hosts: bool,
    pub environments: bool,
}

/// What an open pull request waits on, the most pressing first.
pub fn status(app: &App, row: &Entry) -> Option<(Icon, String, Tone)> {
    if row.state != State::Open {
        return None;
    }
    let say = |icon, words, tone| Some((icon, t(app, words, &[]), tone));
    let decided = |review| row.review_decision == Some(review);
    let checks = |state| row.checks_state == Some(state);
    if checks(Checks::Failing) {
        say(Icon::CircleX, "Checks failing", Tone::Error)
    } else if row.mergeability == Mergeability::Conflicting {
        let words = t(app, "Conflicts with {base}", &[("base", row.base_branch.as_str().into())]);
        Some((Icon::TriangleAlert, words, Tone::Warning))
    } else if decided(Review::ChangesRequested) {
        say(Icon::PenLine, "Changes requested", Tone::Warning)
    } else if row.is_draft {
        say(Icon::GitPullRequestDraft, "Draft", Tone::Neutral)
    } else if row.viewer_review_requested {
        say(Icon::Eye, "Your review", Tone::Warning)
    } else if checks(Checks::Pending) {
        say(Icon::Clock, "Checks running", Tone::Neutral)
    } else if decided(Review::Required) {
        say(Icon::Eye, "Review required", Tone::Neutral)
    } else if decided(Review::Approved) {
        let words = if row.checks_state.is_some() { "Ready to merge" } else { "Approved" };
        say(Icon::CircleCheck, words, Tone::Success)
    } else if checks(Checks::Passing) {
        say(Icon::CircleCheck, "Checks passing", Tone::Success)
    } else {
        None
    }
}

pub fn label_color(app: &App, label: &Label) -> Color {
    let hex = label.color.as_deref().map(|color| color.trim_start_matches('#'));
    let hex = hex.filter(|hex| hex.len() == 6).and_then(|hex| u32::from_str_radix(hex, 16).ok());
    hex.map_or(app.colors.text_faint, rgb)
}

fn glyph(app: &App, entry: &Entry) -> El {
    let c = &app.colors;
    let state =
        if entry.is_draft && entry.state == State::Open { "draft" } else { entry.state.wire() };
    let (mark, color) = pull_request_mark(app, state);
    let words = match state {
        "draft" => "Draft",
        "closed" => "Closed",
        "merged" => "Merged",
        _ => "Open",
    };
    let conflicts = entry.state == State::Open && entry.mergeability == Mergeability::Conflicting;
    el().size(16.0, 16.0).label(t(app, words, &[])).child(icon(mark, 16.0).color(color)).children(
        conflicts.then(|| {
            row()
                .absolute(8.0, 8.0)
                .size(11.0, 11.0)
                .center()
                .radius(3.0)
                .fill(c.canvas)
                .child(icon(Icon::TriangleAlert, 9.0).color(c.attention))
        }),
    )
}

fn lines_changed(app: &App, entry: &Entry) -> Option<El> {
    let c = &app.colors;
    let style = font::TINY.mono();
    let format = |count: i64| tr(app).count(count);
    (entry.size() > 0).then(|| {
        row()
            .gap(5.0)
            .child(text(format!("+{}", format(entry.additions))).font(style).color(c.added))
            .child(text(format!("-{}", format(entry.deletions))).font(style).color(c.removed))
    })
}

fn stack(app: &App, entry: &Entry) -> Option<El> {
    let c = &app.colors;
    let stack = entry.stack.as_ref()?;
    let (position, size) = (stack.position, stack.size);
    let words = t(
        app,
        "{position} of {size} in a stack",
        &[("position", position.into()), ("size", size.into())],
    );
    Some(
        row()
            .gap(3.0)
            .items_center()
            .help(words)
            .child(icon(Icon::Layers, 12.0).color(c.text_faint))
            .child(text(format!("{position}/{size}")).font(font::TINY).color(c.text_muted)),
    )
}

fn labels(app: &App, entry: &Entry, most: usize) -> Vec<El> {
    let shown = entry.labels.iter().take(most);
    let mut chips: Vec<El> = shown
        .map(|label| label_badge(app, label.name.clone(), label_color(app, label)).max_w(140.0))
        .collect();
    let rest = &entry.labels[entry.labels.len().min(most)..];
    if !rest.is_empty() {
        let names: Vec<&str> = rest.iter().map(|label| label.name.as_str()).collect();
        chips.push(
            text(format!("+{}", rest.len()))
                .font(font::TINY)
                .color(app.colors.text_muted)
                .help(names.join(", ")),
        );
    }
    chips
}

fn waiting_on(app: &App, entry: &Entry) -> Option<El> {
    let (mark, words, tone) = status(app, entry)?;
    let color = if tone == Tone::Neutral { app.colors.text_muted } else { tone.color(app) };
    Some(
        row()
            .gap(4.0)
            .items_center()
            .min_w(0.0)
            .shrink()
            .child(icon(mark, 12.0).color(color))
            .child(text(words).font(font::TINY).color(color).truncate().shrink()),
    )
}

/// Everything on the second line before the status.
fn about(app: &App, entry: &Entry, shape: Shape) -> El {
    let c = &app.colors;
    let faint = |words: String| text(words).font(font::TINY).color(c.text_muted).truncate();
    let typed = state(app).typed().text;
    let found = !typed.trim().is_empty() && crate::query::score(entry, &typed) <= 10;
    let found = found.then(|| {
        row()
            .gap(4.0)
            .items_center()
            .child(icon(Icon::Search, 11.0).color(c.text_faint))
            .child(faint(t(app, "matched in the description", &[])))
    });
    let face = entry.author.as_ref().and_then(|author| author.avatar_url.as_deref());
    let author = entry.author_login().to_owned();
    let author = if author.is_empty() { "ghost".to_owned() } else { author };
    let place = |words: String| faint(words).elide_middle().shrink().min_w(32.0);
    row()
        .gap(8.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .children(found)
        .children(shape.hosts.then(|| host_icon(app, &entry.provider, 12.0)))
        .child(
            row()
                .gap(5.0)
                .items_center()
                .shrink()
                .min_w(32.0)
                .child(t3_images::person(app, &author, face, 14.0))
                .child(faint(author).shrink()),
        )
        .child(place(entry.repository.clone()))
        .children(shape.environments.then(|| place(environment_label(app, &entry.environment))))
        .children(labels(app, entry, shape.labels))
}

fn updated(app: &App, entry: &Entry, now: i64) -> Option<El> {
    let at = entry.updated?;
    Some(text(tr(app).ago(at, now)).font(font::TINY).color(app.colors.text_faint))
}

pub fn view(app: &App, entry: &Row, shape: Shape, now: i64) -> El {
    let c = &app.colors;
    let list = state(app);
    let key = entry.key();
    let (selected, at) = (list.is_selected(entry), list.at.as_ref() == Some(&key));
    let title = text(entry.title.clone()).font(font::BODY).color(c.text);
    let number = text(format!("#{}", entry.number)).font(font::TINY.mono()).color(c.text_faint);
    let private = (entry.visibility.as_deref() == Some("private")).then(|| {
        icon(Icon::Lock, 11.0).color(c.text_faint).help(t(app, "Private repository", &[]))
    });
    let signals = row()
        .gap(8.0)
        .items_center()
        .children(stack(app, entry))
        .children(lines_changed(app, entry));
    let time = updated(app, entry, now);
    let status = waiting_on(app, entry);
    let words = if shape.narrow {
        col()
            .child(title.max_lines(2).w_full())
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .items_center()
                    .child(number)
                    .children(private)
                    .child(signals),
            )
            .child(row().w_full().child(about(app, entry, shape)))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .children(status)
                    .child(el().grow(1.0))
                    .children(time),
            )
    } else {
        col()
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(title.truncate().shrink())
                    .child(number)
                    .children(private)
                    .child(el().grow(1.0))
                    .child(signals),
            )
            .child(
                row()
                    .w_full()
                    .h(18.0)
                    .gap(8.0)
                    .items_center()
                    .child(about(app, entry, shape))
                    .child(el().grow(1.0))
                    .children(status)
                    .children(time),
            )
    };
    let (fill, line) = match () {
        () if selected => (c.row_selected, c.row_selected_border),
        () if at => (c.row_hover, c.hairline),
        () => (Color::TRANSPARENT, Color::TRANSPARENT),
    };
    let card = row()
        .key(key.clone())
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(12.0)
        .items_start()
        .radius(8.0)
        .fill(fill)
        .border(1.0, line)
        .role("option")
        .label(format!("{} #{}", entry.title, entry.number))
        .child(el().pt(2.0).child(glyph(app, entry)))
        .child(words.grow(1.0).w(0.0).gap(4.0))
        .on_press({
            let entry = entry.clone();
            move |app: &mut App, tx: &mut Tx| {
                state_mut(app).at = Some(entry.key());
                actions::select(app, tx, &entry.environment, &entry.url);
            }
        })
        .on_secondary_press({
            let entry = entry.clone();
            move |app: &mut App, press: PointerPress, tx: &mut Tx| {
                state_mut(app).menu_row = Some(entry.clone());
                open_menu_at(app, tx, MENU, [press.x, press.y]);
            }
        });
    let card = if selected { card } else { card.hover_fill(c.row_hover) };
    col().w_full().px(8.0).py(1.0).child(card)
}
