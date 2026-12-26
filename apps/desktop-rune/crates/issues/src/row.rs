//! The lines of the list: a tracker's heading, its issues, and what went wrong with it.

use rune::{El, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, label_badge, motion};

use crate::list::{Group, Row};
use crate::model::Summary;
use crate::parts::{chip, faces, faint, person, state_glyph};
use crate::state::{Line, Note, environments, issues, load_more, select};
use crate::words::{ago_short, full_time, tracker_icon, tracker_name};

/// Wide enough for labels beside the rest.
const LABELS_FROM: f32 = 560.0;
/// Wide enough for a row to be one line, in columns.
const COLUMNS_FROM: f32 = 900.0;

pub fn line_key(app: &App, at: usize) -> String {
    let state = issues(app);
    let group = |at: usize| state.groups[at].key.as_str();
    match &state.lines[at] {
        Line::Header(at) => format!("group {}", group(*at)),
        Line::Note(at, _) => format!("note {}", group(*at)),
        Line::Error(at, error) => format!("error {} {error}", group(*at)),
        Line::Row(at, row) => {
            let row = &state.groups[*at].rows[*row];
            format!("{} {}", row.environment, row.entry.issue.url)
        }
        Line::More(at, environment) => format!("more {} {environment}", group(*at)),
    }
}

pub fn line(app: &App, at: usize) -> El {
    let state = issues(app);
    let groups = &state.groups;
    match &state.lines[at] {
        Line::Header(group) => header(app, &groups[*group], *group == 0),
        Line::Note(group, note) => {
            let group = &groups[*group];
            let words = match note {
                Note::NotConfigured => group
                    .tracker
                    .detail
                    .clone()
                    .unwrap_or_else(|| t(app, "This tracker cannot be read right now.", &[])),
                Note::Empty if state.filters.q.is_empty() => {
                    t(app, "No issues under these filters.", &[])
                }
                Note::Empty => t(app, "Nothing matches that.", &[]),
            };
            padded(text(words).font(font::ROW).color(app.colors.text_muted).wrap())
        }
        Line::Error(group, error) => {
            let (_, error) = &groups[*group].errors[*error];
            let words = format!("{}: {}", error.project_title, error.message);
            padded(text(words).font(font::ROW).color(app.colors.error).wrap())
        }
        Line::Row(group, at) => {
            let group = &groups[*group];
            issue(app, &group.rows[*at], group.is_mixed())
        }
        Line::More(group, environment) => more(app, &groups[*group], environment),
    }
}

fn padded(content: El) -> El {
    col().w_full().px(12.0).py(8.0).child(content)
}

fn header(app: &App, group: &Group, first: bool) -> El {
    let c = &app.colors;
    let tracker = &group.tracker;
    let name = tracker_name(&tracker.tracker);
    let source = "{count, plural, one {{count} project} other {{count} projects}}";
    let mut words = vec![t(app, source, &[("count", tracker.project_count.into())])];
    if name.to_lowercase() != tracker.host {
        words.insert(0, tracker.host.clone());
    }
    row()
        .w_full()
        .h(if first { 36.0 } else { 48.0 })
        .pt(if first { 0.0 } else { 12.0 })
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(tracker_icon(app, &tracker.tracker, 14.0))
        .child(text(name.to_owned()).font(font::SMALL_MEDIUM).color(c.text_muted))
        .child(faint(app, words.join(" · ")))
}

/// How tall a row is before it is measured.
pub fn height(app: &App) -> f32 {
    if list_width(app) >= COLUMNS_FROM { 34.0 } else { 55.0 }
}

fn labels(app: &App, issue: &Summary, most: usize) -> Option<El> {
    let shown = &issue.labels[..issue.labels.len().min(most)];
    let rest = issue.labels.len() - shown.len();
    (!shown.is_empty()).then(|| {
        row()
            .gap(4.0)
            .items_center()
            .shrink()
            .min_w(0.0)
            .children(shown.iter().map(|label| chip(app, label).shrink()))
            .children(
                (rest > 0).then(|| label_badge(app, format!("+{rest}"), app.colors.text_muted)),
            )
    })
}

fn issue(app: &App, line: &Row, mixed: bool) -> El {
    let c = &app.colors;
    let state = issues(app);
    let issue = &line.entry.issue;
    let key = (line.environment.clone(), issue.url.clone());
    let selected = state.selected.as_ref() == Some(&key);
    let width = list_width(app);

    let title = text(issue.title.clone())
        .font(font::ROW_MEDIUM)
        .color(c.text)
        .truncate()
        .help_when_truncated(issue.title.clone())
        .shrink();
    let number = text(issue.display_key.clone()).font(font::SMALL).color(c.text_muted);
    let time = text(ago_short(app, &issue.updated_at))
        .font(font::SMALL)
        .color(c.text_faint)
        .help(full_time(app, &issue.updated_at));
    let comments = (issue.comment_count > 0).then(|| {
        row()
            .gap(4.0)
            .items_center()
            .child(icon(Icon::MessageSquare, 12.0).color(c.text_faint))
            .child(text(tr(app).count(issue.comment_count)).font(font::SMALL).color(c.text_muted))
    });
    let faces = faces(app, &issue.assignees);
    let author = person(app, issue.author.as_ref(), font::SMALL, c.text_muted);
    let tracker = (state.groups.len() > 1).then(|| tracker_icon(app, &issue.tracker, 12.0));
    let scope = mixed.then(|| faint(app, issue.scope.clone()));
    let many_servers = environments(app).len() > 1;
    let server = app.environments.get(&line.environment).filter(|_| many_servers);
    let server = server.map(|server| faint(app, server.label.clone()));
    let part = || row().w_full().h(20.0).gap(8.0).items_center();
    let content = if width >= COLUMNS_FROM {
        let cell = |width: f32| row().w(width).gap(6.0).items_center();
        let place = tracker.is_some() || scope.is_some();
        part()
            .gap(16.0)
            .child(
                part()
                    .w(0.0)
                    .grow(1.0)
                    .child(number.min_w(48.0))
                    .child(title)
                    .child(el().grow(1.0))
                    .children(labels(app, issue, if width >= 1160.0 { 3 } else { 2 })),
            )
            .child(cell(36.0).children(comments))
            .child(cell(42.0).justify_end().children(faces))
            .children(place.then(|| cell(120.0).children(tracker).children(scope)))
            .children(server.map(|server| cell(96.0).child(server)))
            .child(cell(112.0).child(author))
            .child(cell(32.0).justify_end().child(time))
    } else {
        let top = part().child(number).child(title).child(el().grow(1.0));
        let meta = part()
            .child(author)
            .children(tracker)
            .children(scope)
            .children(server)
            .children(labels(app, issue, 3).filter(|_| width >= LABELS_FROM))
            .child(el().grow(1.0))
            .children(comments)
            .child(time);
        col().gap(1.0).child(top.children(faces)).child(meta)
    };

    let line = row()
        .key("issue")
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(10.0)
        .items_start()
        .radius(8.0)
        .role("button")
        .label(format!("{} {}", issue.display_key, issue.title))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| select(app, tx, Some(key.clone())))
        .children(selected.then(|| motion::selection(app, "issues", 8.0)))
        .child(row().key("state").h(20.0).items_center().child(state_glyph(
            app,
            &issue.state,
            14.0,
        )))
        .child(content.key("content").grow(1.0).w(0.0));
    col().w_full().py(1.0).child(if selected { line } else { line.hover_fill(c.hover()) })
}

/// What the list has of the page beside an open issue.
pub fn list_width(app: &App) -> f32 {
    let state = issues(app);
    let panel = if state.selected.is_some() { crate::page::panel_width(app) } else { 0.0 };
    state.width - panel
}

fn more(app: &App, group: &Group, environment: &EnvironmentId) -> El {
    let host = group.tracker.host.clone();
    let Some(list) = issues(app).lists.get(environment) else { return el() };
    let loading = list.loading_more.as_ref() == Some(&host);
    let failure = list.page.as_ref().and_then(|page| page.failure_for(&host));
    let failure = failure.filter(|_| !loading);
    let label = match (loading, failure) {
        (true, _) => "Loading…",
        (_, None) => "Load more",
        (_, Some(_)) => "Retry",
    };
    let at = environment.clone();
    let button = Button::new(t(app, label, &[]))
        .key(format!("more-{environment}-{host}"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(list.loading_more.is_some())
        .on_press(move |app, tx| load_more(app, tx, &at, &host))
        .build(app);
    col()
        .w_full()
        .pl(4.0)
        .pt(6.0)
        .gap(4.0)
        .items_start()
        .children(failure.map(|reason| {
            col()
                .w_full()
                .px(8.0)
                .child(text(reason.to_owned()).font(font::ROW).color(app.colors.error).wrap())
        }))
        .child(button)
}
