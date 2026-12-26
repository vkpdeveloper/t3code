//! The Filters button and its panel: what can be filtered on the left, its choices on the right.

use rune::{El, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Popover, count_badge, font, icon, motion};

use crate::candidates::{label_choices, people_choices, search_people};
use crate::filters::{Involvement, StateFilter};
use crate::model::ScopeRef;
use crate::page::tool;
use crate::picker::{Choice, Picker, option_row, query};
use crate::state::{
    change_filters, environments, issues, issues_mut, load_candidates, offered, projects,
};

const KEY: &str = "issue-filters";
const PROJECTS: &str = "issue-filter-projects";
const LABELS: &str = "issue-filter-labels";
const PEOPLE: &str = "issue-filter-people";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pane {
    #[default]
    State,
    Involvement,
    Projects,
    Labels,
    Assignee,
}

const PANES: [(Pane, Icon, &str); 5] = [
    (Pane::State, Icon::CircleDot, "State"),
    (Pane::Involvement, Icon::User, "Involvement"),
    (Pane::Projects, Icon::Folder, "Projects"),
    (Pane::Labels, Icon::Tag, "Labels"),
    (Pane::Assignee, Icon::Users, "Assignee"),
];

const STATES: [(StateFilter, &str); 3] =
    [(StateFilter::Open, "Open"), (StateFilter::Closed, "Closed"), (StateFilter::All, "All")];

const INVOLVEMENTS: [(Involvement, &str); 4] = [
    (Involvement::All, "Everyone"),
    (Involvement::Assigned, "Assigned to me"),
    (Involvement::Authored, "Opened by me"),
    (Involvement::Mentioned, "Mentioning me"),
];

pub fn button(app: &App, words: bool) -> El {
    let active = issues(app).filters.active();
    // Filters in use keep their count in view, so the words stay with it.
    let button = tool(Icon::ListFilter, t(app, "Filters", &[]), words || active > 0).key(KEY);
    let button =
        if active > 0 { button.trail_el(count_badge(app, active)) } else { button }.build(app);
    Popover::new(KEY).label(t(app, "Filters", &[])).padding(6.0).width(480.0).build(
        app,
        button,
        || panel(app),
    )
}

fn panel(app: &App) -> El {
    let state = issues(app);
    let panes = col().w(196.0).gap(1.0).children(PANES.map(|(pane, mark, name)| {
        let c = &app.colors;
        let line = row()
            .key(format!("issue-filter-pane-{name}"))
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(8.0)
            .role("tab")
            .a11y_selected(state.pane == pane)
            .children(
                (state.pane == pane).then(|| motion::selection(app, "issue-filter-panes", 8.0)),
            )
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| show(app, tx, pane))
            .child(icon(mark, 14.0).key("icon").color(c.text_muted))
            .child(text(t(app, name, &[])).key("name").font(font::ROW).color(c.text))
            .child(el().key("space").grow(1.0))
            .child(
                text(current(app, pane))
                    .key("current")
                    .font(font::SMALL)
                    .color(c.text_faint)
                    .truncate()
                    .shrink(),
            );
        if state.pane == pane { line } else { line.hover_fill(c.hover()) }
    }));
    let choices = match state.pane {
        Pane::State => radio(app, &STATES, state.filters.status, |filters, it| filters.status = it),
        Pane::Involvement => {
            radio(app, &INVOLVEMENTS, state.filters.who, |filters, it| filters.who = it)
        }
        Pane::Projects => project_choices(app),
        Pane::Labels => labels(app),
        Pane::Assignee => people(app),
    };
    row()
        .w_full()
        .gap(6.0)
        .items_stretch()
        .on_mount(|app: &mut App, tx: &mut Tx| {
            let pane = issues(app).pane;
            show(app, tx, pane);
        })
        .child(panes)
        .child(el().w(1.0).fill(app.colors.hairline))
        .child(col().key(format!("{:?}", state.pane)).grow(1.0).min_w(0.0).child(choices))
}

fn show(app: &mut App, tx: &mut Tx, pane: Pane) {
    let state = issues_mut(app);
    state.pane = pane;
    for key in [PROJECTS, LABELS, PEOPLE] {
        state.fields.remove(key);
    }
    if matches!(pane, Pane::Labels | Pane::Assignee) {
        for (environment, scope) in scopes(app) {
            load_candidates(app, tx, &environment, &scope, "");
        }
    }
    tx.instant();
}

/// The value beside a filter's name.
fn current(app: &App, pane: Pane) -> String {
    let filters = &issues(app).filters;
    match pane {
        Pane::State => {
            let found = STATES.iter().find(|(state, _)| *state == filters.status);
            found.map_or_else(String::new, |(_, name)| t(app, name, &[]))
        }
        Pane::Involvement => {
            let found = INVOLVEMENTS.iter().find(|(who, _)| *who == filters.who);
            found.map_or_else(String::new, |(_, name)| t(app, name, &[]))
        }
        Pane::Projects if filters.hide_projects.is_empty() => t(app, "All projects", &[]),
        Pane::Projects => {
            t(app, "{count} hidden", &[("count", filters.hide_projects.len().into())])
        }
        Pane::Labels => match filters.label.as_slice() {
            [] => t(app, "Any", &[]),
            [one] => one.clone(),
            many => t(app, "{count} labels", &[("count", many.len().into())]),
        },
        Pane::Assignee => match &filters.assignee {
            None => t(app, "Anyone", &[]),
            Some(login) => person_name(app, login),
        },
    }
}

fn person_name(app: &App, login: &str) -> String {
    let people = offered(app, &scopes(app), "").known.assignees;
    let found = people.into_iter().find(|person| person.login == login);
    found.and_then(|person| person.name).unwrap_or_else(|| login.to_owned())
}

fn radio<T: Copy + PartialEq + 'static>(
    app: &App,
    options: &[(T, &str)],
    current: T,
    set: impl Fn(&mut crate::filters::Filters, T) + Copy + 'static,
) -> El {
    col().w_full().gap(1.0).children(options.iter().map(|&(value, name)| {
        let choice = Choice {
            id: name.to_owned(),
            label: t(app, name, &[]),
            detail: None,
            lead: None,
            on: value == current,
        };
        option_row(app, format!("issue-filter-{name}"), choice, false)
            .role("menuitemradio")
            .on_press(move |app: &mut App, tx: &mut Tx| {
                change_filters(app, tx, |filters| set(filters, value));
            })
    }))
}

/// Every scope the filters can name labels and people of.
fn scopes(app: &App) -> Vec<(EnvironmentId, ScopeRef)> {
    let state = issues(app);
    let mut pages = Vec::new();
    for environment in environments(app) {
        let page = state.lists.get(&environment).and_then(|list| list.page.as_ref());
        pages.extend(page.map(|page| (environment, page)));
    }
    crate::filters::filter_scopes(&pages, &projects(app))
}

fn project_choices(app: &App) -> El {
    let filters = &issues(app).filters;
    let all = projects(app);
    let many = environments(app).len() > 1;
    let choices = all.iter().map(|(environment, project)| Choice {
        id: format!("{environment}\n{}", project.id),
        label: project.title.clone(),
        detail: app.environments.get(environment).filter(|_| many).map(|it| it.label.clone()),
        lead: Some(t3_images::project(app, environment, project, 16.0)),
        on: !filters.hides(environment, &project.id),
    });
    let picker = Picker {
        key: PROJECTS.to_owned(),
        placeholder: t(app, "Search projects", &[]),
        choices: choices.collect(),
        loading: None,
        failed: None,
        empty: t(app, "No matching projects.", &[]),
        no_match: t(app, "No matching projects.", &[]),
        footnote: None,
    };
    let list = picker.build(
        app,
        |app, tx, id| {
            if let Some((environment, project)) = id.split_once('\n') {
                let (environment, project) = (environment.into(), project.into());
                change_filters(app, tx, |it| it.toggle_project(&environment, &project));
            }
        },
        |_, _| {},
    );
    let show_all = (!filters.hide_projects.is_empty()).then(|| {
        Button::new(t(app, "Show all", &[]))
            .key("issue-filter-show-all")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(|app, tx| change_filters(app, tx, |it| it.hide_projects.clear()))
            .build(app)
    });
    col().w_full().gap(4.0).items_start().child(list).children(show_all)
}

fn labels(app: &App) -> El {
    let offered = offered(app, &scopes(app), "");
    let more = "More labels exist than are listed here.";
    Picker {
        key: LABELS.to_owned(),
        placeholder: t(app, "Search labels", &[]),
        choices: label_choices(app, &offered, &issues(app).filters.label),
        loading: offered.loading.then(|| t(app, "Loading…", &[])),
        failed: offered.failed.then(|| t(app, "The labels could not be read", &[])),
        empty: t(app, "No labels found", &[]),
        no_match: t(app, "No labels found", &[]),
        footnote: offered.known.truncated.then(|| t(app, more, &[])),
    }
    .build(app, |app, tx, name| change_filters(app, tx, |it| it.toggle_label(name)), |_, _| {})
}

fn people(app: &App) -> El {
    let picked: Vec<String> = issues(app).filters.assignee.iter().cloned().collect();
    let offered = offered(app, &scopes(app), &query(app, PEOPLE));
    let more = "More people exist than are listed here.";
    Picker {
        key: PEOPLE.to_owned(),
        placeholder: t(app, "Search people", &[]),
        choices: people_choices(app, &offered, &picked),
        loading: offered.loading.then(|| t(app, "Loading…", &[])),
        failed: offered.failed.then(|| t(app, "The people could not be read", &[])),
        empty: t(app, "Nobody matches that.", &[]),
        no_match: t(app, "Nobody matches that.", &[]),
        footnote: offered.known.truncated.then(|| t(app, more, &[])),
    }
    .build(
        app,
        |app, tx, login| {
            change_filters(app, tx, |filters| {
                let same = filters.assignee.as_deref() == Some(login);
                filters.assignee = (!same).then(|| login.to_owned());
            });
        },
        |app, _| search_people(app, KEY, PEOPLE, scopes),
    )
}
