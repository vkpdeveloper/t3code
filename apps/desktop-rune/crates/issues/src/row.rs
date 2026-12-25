//! The lines of the list: a tracker's heading, its issues, and what went wrong with it.

use rune::{El, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, label_badge};

use crate::list::{Group, Row};
use crate::parts::{chip, faces, faint, person, state_glyph};
use crate::state::{Line, Note, environments, issues, load_more, select};
use crate::words::{ago_short, full_time, tracker_icon, tracker_name};

/// Wide enough for labels beside the rest.
const LABELS_FROM: f32 = 640.0;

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
            issue(app, &group.rows[*at], group.is_mixed(), *at)
        }
        Line::More(group, environment) => more(app, &groups[*group], environment),
    }
}

fn padded(content: El) -> El {
    col().w_full().px(8.0).py(8.0).child(content)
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
        .pt(if first { 4.0 } else { 24.0 })
        .pb(6.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(tracker_icon(app, &tracker.tracker, 14.0))
        .child(text(name.to_owned()).font(font::ROW_MEDIUM).color(c.text))
        .child(faint(app, words.join(" · ")))
}

fn issue(app: &App, line: &Row, mixed: bool, at: usize) -> El {
    let c = &app.colors;
    let state = issues(app);
    let issue = &line.entry.issue;
    let key = (line.environment.clone(), issue.url.clone());
    let selected = state.selected.as_ref() == Some(&key);

    let end = row().gap(8.0).items_center().children(faces(app, &issue.assignees)).children(
        (issue.comment_count > 0).then(|| {
            row()
                .gap(3.0)
                .items_center()
                .child(icon(Icon::MessageSquare, 12.0).color(c.text_faint))
                .child(
                    text(tr(app).count(issue.comment_count)).font(font::TINY).color(c.text_muted),
                )
        }),
    );
    let top = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(text(issue.display_key.clone()).font(font::SMALL).color(c.text_muted))
        .child(
            text(issue.title.clone())
                .font(font::BODY)
                .color(c.text_strong)
                .truncate()
                .shrink()
                .grow(1.0),
        )
        .child(end);

    let shown = &issue.labels[..issue.labels.len().min(3)];
    let labels = (list_width(app) >= LABELS_FROM && !shown.is_empty()).then(|| {
        let rest = issue.labels.len() - shown.len();
        row()
            .gap(4.0)
            .shrink()
            .min_w(0.0)
            .children(shown.iter().map(|label| chip(app, label).shrink()))
            .children((rest > 0).then(|| label_badge(app, format!("+{rest}"), c.text_muted)))
    });
    let many_servers = environments(app).len() > 1;
    let server = app.environments.get(&line.environment).filter(|_| many_servers);
    let meta = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(person(app, issue.author.as_ref(), font::SMALL))
        .children((state.groups.len() > 1).then(|| tracker_icon(app, &issue.tracker, 12.0)))
        .children(mixed.then(|| faint(app, issue.scope.clone())))
        .children(server.map(|server| faint(app, server.label.clone())))
        .children(labels)
        .child(el().grow(1.0))
        .child(
            text(ago_short(app, &issue.updated_at))
                .font(font::SMALL)
                .color(c.text_faint)
                .help(full_time(app, &issue.updated_at)),
        );

    let line = row()
        .w_full()
        .px(8.0)
        .py(8.0)
        .gap(10.0)
        .items_start()
        .radius(6.0)
        .role("button")
        .label(format!("{} {}", issue.display_key, issue.title))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| select(app, tx, Some(key.clone())))
        .child(row().h(20.0).items_center().child(state_glyph(app, &issue.state, 14.0)))
        .child(col().grow(1.0).min_w(0.0).shrink().gap(3.0).child(top).child(meta));
    let line = if selected { line.fill(c.row_highlight) } else { line.hover_fill(c.row_hover) };
    col()
        .w_full()
        .children((at > 0).then(|| el().w_full().h(1.0).fill(c.hairline)))
        .child(col().w_full().py(1.0).child(line))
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
