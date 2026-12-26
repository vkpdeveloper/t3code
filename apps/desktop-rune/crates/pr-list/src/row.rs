//! One pull request in the list.

use rune::{Color, El, PointerPress, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Tone, font, host_icon, icon, label_badge, motion,
    open_menu_at, pull_request_mark, rgb,
};

use crate::actions;
use crate::load::environment_label;
use crate::model::{Checks, Entry, Label, Mergeability, Review, Row, State};
use crate::state::{state, state_mut};

pub const MENU: &str = "pull-request-row-menu";

/// What the rows take from the list around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Shape {
    /// Everything on one line, in columns.
    pub columns: bool,
    pub narrow: bool,
    pub labels: usize,
    pub hosts: bool,
    pub environments: bool,
}

impl Shape {
    /// How tall a row is before it is measured.
    pub fn height(self) -> f32 {
        if self.columns { 34.0 } else { 57.0 }
    }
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
    let style = font::SMALL;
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
            .child(text(format!("{position}/{size}")).font(font::SMALL).color(c.text_muted)),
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
                .font(font::SMALL)
                .color(app.colors.text_muted)
                .help(names.join(", ")),
        );
    }
    chips
}

fn waiting_on(app: &App, entry: &Entry) -> Option<El> {
    let (mark, words, tone) = status(app, entry)?;
    let muted = app.colors.text_muted;
    let color = if tone == Tone::Neutral { muted } else { tone.color(app) };
    // Only what waits on someone is worth a coloured word.
    let ink = if tone == Tone::Success { muted } else { color };
    Some(
        row()
            .gap(6.0)
            .items_center()
            .max_w(144.0)
            .child(icon(mark, 12.0).color(color))
            .child(text(words).font(font::SMALL).color(ink).truncate().shrink()),
    )
}

/// Why a search found a row whose own words do not say.
fn found(app: &App, entry: &Entry) -> Option<El> {
    let typed = state(app).typed().text;
    let found = !typed.trim().is_empty() && crate::query::score(entry, &typed) <= 10;
    found.then(|| {
        row()
            .gap(4.0)
            .items_center()
            .child(icon(Icon::Search, 12.0).color(app.colors.text_faint))
            .child(faint(app, t(app, "matched in the description", &[])))
    })
}

/// The start of the second line: who, where and its labels.
fn about(app: &App, entry: &Entry, shape: Shape) -> El {
    let place = |words: String| faint(app, words).elide_middle().shrink().min_w(32.0);
    row()
        .gap(8.0)
        .items_center()
        .min_w(0.0)
        .shrink()
        .children(found(app, entry))
        .child(author(app, entry))
        .children(shape.hosts.then(|| host_icon(app, &entry.provider, 12.0)))
        .child(place(entry.repository.clone()))
        .children(shape.environments.then(|| place(environment_label(app, &entry.environment))))
        .children(labels(app, entry, shape.labels))
}

fn updated(app: &App, entry: &Entry, now: i64) -> Option<El> {
    let at = entry.updated?;
    Some(text(tr(app).ago(at, now)).font(font::SMALL).color(app.colors.text_faint))
}

/// The time, with the row's menu in its place under the pointer.
fn ending(app: &App, entry: &Row, key: &str, now: i64) -> El {
    let label = t(app, "Actions for {title}", &[("title", (&*entry.title).into())]);
    let opens = entry.clone();
    let more = Button::icon(Icon::Ellipsis, label)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| match tx.press_point() {
            Some(at) => show_menu(app, tx, &opens, [at.window_x, at.window_y]),
            None => actions::select(app, tx, &opens.environment, &opens.url),
        })
        .build(app);
    let more = row().pin(None, Some(0.0), Some(0.0), Some(0.0)).items_center().child(more);
    row()
        .min_w(68.0)
        .h(20.0)
        .items_center()
        .justify_end()
        .children(updated(app, entry, now).map(|time| time.group_opacity(1.0, 0.0)))
        .child(motion::reveal_on_hover(more, key.to_owned()))
}

fn show_menu(app: &mut App, tx: &mut Tx, entry: &Row, at: [f32; 2]) {
    state_mut(app).menu_row = Some(entry.clone());
    open_menu_at(app, tx, MENU, at);
}

fn author(app: &App, entry: &Entry) -> El {
    let face = entry.author.as_ref().and_then(|author| author.avatar_url.as_deref());
    let name = Some(entry.author_login()).filter(|name| !name.is_empty()).unwrap_or("ghost");
    row()
        .gap(6.0)
        .items_center()
        .shrink()
        .min_w(32.0)
        .child(t3_images::person(app, name, face, 16.0))
        .child(faint(app, name.to_owned()).shrink())
}

fn faint(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.text_muted).truncate()
}

pub fn view(app: &App, entry: &Row, shape: Shape, now: i64) -> El {
    let c = &app.colors;
    let list = state(app);
    let key = entry.key();
    let (selected, at) = (list.is_selected(entry), list.at.as_ref() == Some(&key));
    let title = text(entry.title.clone()).font(font::ROW_MEDIUM).color(c.text);
    let number = text(format!("#{}", entry.number)).font(font::SMALL).color(c.text_faint);
    let private = (entry.visibility.as_deref() == Some("private")).then(|| {
        icon(Icon::Lock, 12.0).color(c.text_faint).help(t(app, "Private repository", &[]))
    });
    let lines = lines_changed(app, entry);
    let stack = stack(app, entry);
    let status = waiting_on(app, entry);
    let ending = ending(app, entry, &key, now);
    let place = |words: String| faint(app, words).elide_middle().shrink().min_w(0.0);
    let line = || row().w_full().gap(8.0).items_center();
    let words = if shape.columns {
        let cell = |width: f32| row().w(width).gap(8.0).items_center();
        let server = shape.environments.then(|| place(environment_label(app, &entry.environment)));
        line()
            .h(20.0)
            .gap(16.0)
            .child(
                line()
                    .w(0.0)
                    .grow(1.0)
                    .child(title.truncate().shrink())
                    .child(number)
                    .children(private)
                    .children(stack)
                    .children(found(app, entry))
                    .child(el().grow(1.0))
                    .children(labels(app, entry, shape.labels)),
            )
            .child(cell(144.0).children(status))
            .child(cell(80.0).justify_end().children(lines))
            .child(cell(112.0).child(author(app, entry)))
            .child(
                cell(136.0)
                    .children(shape.hosts.then(|| host_icon(app, &entry.provider, 12.0)))
                    .child(place(entry.repository.clone())),
            )
            .children(server.map(|server| cell(96.0).child(server)))
            .child(ending)
    } else if shape.narrow {
        col()
            .gap(3.0)
            .child(title.max_lines(2).w_full())
            .child(line().child(about(app, entry, shape)))
            .child(line().child(number).children(private).children(stack).children(lines))
            .child(line().h(20.0).children(status).child(el().grow(1.0)).child(ending))
    } else {
        col()
            .gap(3.0)
            .child(
                line()
                    .child(title.truncate().shrink())
                    .child(number)
                    .children(private)
                    .children(stack)
                    .child(el().grow(1.0))
                    .children(status),
            )
            .child(
                line()
                    .h(20.0)
                    .child(about(app, entry, shape))
                    .child(el().grow(1.0))
                    .children(lines)
                    .child(ending),
            )
    };
    let card = row()
        .key(key.clone())
        .hover_group()
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(10.0)
        .items_start()
        .radius(8.0)
        .role("option")
        .label(format!("{} #{}", entry.title, entry.number))
        .children(selected.then(|| motion::selection(app, "pull-requests", 8.0)))
        .child(el().key("state").pt(2.0).child(glyph(app, entry)))
        .child(words.key("words").grow(1.0).w(0.0))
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
                show_menu(app, tx, &entry, [press.x, press.y]);
            }
        });
    let card = match () {
        () if selected => card,
        () if at => card.fill(c.hover()),
        () => card.hover_fill(c.hover()),
    };
    col().w_full().px(8.0).py(1.0).child(card)
}
