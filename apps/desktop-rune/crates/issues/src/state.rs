//! What the feature remembers, and reading lists, candidates and trackers from the servers.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::{now_ms, server, ui_state};
use t3_store::{Project, Store};
use t3_ui::after;

use crate::create::Draft;
use crate::detail_state::{DetailKey, Issue};
use crate::filter_menu::Pane;
use crate::filters::{Filters, SavedView, chosen_view};
use crate::list::{self, Group, Page};
use crate::model::{Candidates, Cursors, IssueRef, ScopeRef, Trackers};
use crate::picker::Search;
use crate::saved_views::Naming;
use crate::words::reason;

const PREFERENCES: &str = "t3.issues.preferences";
const VIEWS: &str = "t3.issues.savedViews";
const TYPING_PAUSE: Duration = Duration::from_millis(300);
/// Coming back to the page sooner than this shows what is held without asking again.
const FRESH_FOR: i64 = 30_000;

/// An answer that may still be on its way.
#[derive(Clone, Debug)]
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

impl EnvList {
    /// The rows held are of the filters last asked for.
    pub fn is_current(&self) -> bool {
        self.shown == self.request
    }
}

impl<T> Load<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Load::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// One environment's list.
#[derive(Default)]
pub struct EnvList {
    request: Value,
    /// The request `page` answers.
    shown: Value,
    pub page: Option<Page>,
    /// A newer first page, read as deep as the shown one before it takes its place.
    fresh: Option<Page>,
    pub loading: bool,
    pub failure: Option<String>,
    /// The tracker host whose next page is being read.
    pub loading_more: Option<String>,
    /// The latest request. Answers to older ones are dropped.
    ticket: u64,
    read_at: i64,
}

/// One line of the scrolling list.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Header(usize),
    /// Why this tracker shows nothing.
    Note(usize, Note),
    Error(usize, usize),
    Row(usize, usize),
    More(usize, EnvironmentId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    NotConfigured,
    Empty,
}

#[derive(Default)]
pub struct Issues {
    pub filters: Filters,
    pub search: TextEdit,
    typed: u64,
    pub views: Vec<SavedView>,
    pub picked_view: Option<String>,
    pub naming: Option<Naming>,
    pub lists: HashMap<EnvironmentId, EnvList>,
    pub groups: Rc<Vec<Group>>,
    pub lines: Rc<Vec<Line>>,
    /// The page is on screen.
    pub showing: bool,
    pub selected: Option<DetailKey>,
    /// A pull request opened from the selected issue, shown in its place.
    pub pull_request: Option<DetailKey>,
    /// The page's own width, once it was laid out.
    pub width: f32,
    pub panel_width: Option<f32>,
    pub pane: Pane,
    pub issues: HashMap<DetailKey, Issue>,
    pub trackers: HashMap<EnvironmentId, Load<Trackers>>,
    pub candidates: HashMap<String, Load<Candidates>>,
    /// Search fields of open pickers, by picker.
    pub fields: HashMap<String, Search>,
    pub draft: Option<Draft>,
    /// Sections of an open issue that were folded away.
    pub folded: HashSet<&'static str>,
    pub linking: bool,
}

pub fn issues(app: &App) -> &Issues {
    app.get::<Issues>()
}

pub fn issues_mut(app: &mut App) -> &mut Issues {
    app.get_mut::<Issues>()
}

pub fn restore(app: &mut App) {
    let filters = ui_state::get::<Filters>(app, PREFERENCES).unwrap_or_default().bounded();
    let views = ui_state::get(app, VIEWS).unwrap_or_default();
    let search = TextEdit::new(filters.q.clone());
    app.insert(Issues { filters, views, search, ..Issues::default() });
}

/// Environments whose server can list issues: the window's own first, then by name.
pub fn environments(app: &App) -> Vec<EnvironmentId> {
    let primary = server::primary_environment(app);
    let mut found: Vec<_> = app
        .environments
        .iter()
        .filter(|(id, _)| server::capability(app, id, "issues"))
        .map(|(id, environment)| (Some(id) != primary.as_ref(), &environment.label, id))
        .collect();
    found.sort();
    found.into_iter().map(|(.., id)| id.clone()).collect()
}

/// The projects of the environments that can list issues.
pub fn projects(app: &App) -> Vec<(EnvironmentId, Arc<Project>)> {
    let Some(store) = app.try_get::<Store>() else { return Vec::new() };
    let capable = environments(app);
    let ours = store
        .projects()
        .filter(|(env, project)| capable.contains(*env) && project.archived_at.is_none());
    ours.map(|(env, project)| (env.clone(), project.clone())).collect()
}

pub fn projects_of(app: &App, environment: &str) -> Vec<Arc<Project>> {
    let shell = app.try_get::<Store>().and_then(|store| store.shell(environment));
    let live = shell.into_iter().flat_map(|shell| shell.projects());
    live.filter(|project| project.archived_at.is_none()).cloned().collect()
}

/// Calls a method and decodes its answer; the error is ready to show.
pub fn ask<T: DeserializeOwned>(
    app: &App,
    environment: &str,
    method: &'static str,
    input: Value,
    done: impl FnOnce(&mut App, &mut Tx, Result<T, String>) + Send + 'static,
) {
    app.call(environment, method, input, move |app, tx, answer| {
        let answer = match answer {
            Ok(value) => serde_json::from_value(value).map_err(|error| {
                reason(app, &RpcError::Failed(json!({ "message": error.to_string() })))
            }),
            Err(error) => Err(reason(app, &error)),
        };
        done(app, tx, answer);
    });
}

// The list.

pub fn page_shown(app: &mut App, tx: &mut Tx) {
    issues_mut(app).showing = true;
    let old = now_ms() - FRESH_FOR;
    let stale = issues(app).lists.values().all(|list| list.read_at < old);
    reload(app, tx, if stale { Again::Quietly } else { Again::No });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Again {
    /// Only lists whose filters changed.
    No,
    Quietly,
    /// The person asked: the trackers are read, not the server's shared copy.
    Fully,
}

/// Brings every environment's list in line with the filters.
pub fn reload(app: &mut App, tx: &mut Tx, again: Again) {
    if !issues(app).showing {
        return;
    }
    let capable = environments(app);
    issues_mut(app).lists.retain(|environment, _| capable.contains(environment));
    for environment in capable {
        let own: Vec<Arc<str>> =
            projects_of(app, &environment).iter().map(|project| project.id.clone()).collect();
        let state = issues_mut(app);
        let Some(request) = state.filters.request(&environment, &own) else {
            state.lists.remove(&environment);
            continue;
        };
        let list = state.lists.entry(environment.clone()).or_default();
        let same = list.request == request;
        if same && again == Again::No && (list.loading || list.page.is_some()) {
            continue;
        }
        let mut input = request.clone();
        if again == Again::Fully {
            input["refresh"] = json!(true);
        }
        list.ticket += 1;
        list.request = request;
        list.loading = true;
        list.loading_more = None;
        list.fresh = None;
        let ticket = list.ticket;
        ask(app, &environment.clone(), "issues.list", input, move |app, tx, answer| {
            let Some(list) = current(app, &environment, ticket) else { return };
            list.loading = false;
            list.read_at = now_ms();
            match answer {
                Ok(answer) => {
                    list.failure = None;
                    let page = Page::first(answer);
                    if same && list.page.as_ref().is_some_and(Page::is_deep) {
                        list.fresh = Some(page);
                        read_as_deep(app, tx, environment, ticket);
                        return;
                    }
                    list.page = Some(page);
                    list.shown = list.request.clone();
                }
                Err(error) => {
                    list.failure = Some(error);
                    // Rows of other filters would pass for an answer.
                    if !same {
                        list.page = None;
                    }
                }
            }
            regroup(app, tx);
        });
    }
    regroup(app, tx);
}

fn current<'a>(app: &'a mut App, environment: &str, ticket: u64) -> Option<&'a mut EnvList> {
    issues_mut(app).lists.get_mut(environment).filter(|list| list.ticket == ticket)
}

fn read_as_deep(app: &mut App, tx: &mut Tx, environment: EnvironmentId, ticket: u64) {
    let Some(list) = current(app, &environment, ticket) else { return };
    let (Some(fresh), Some(held)) = (&list.fresh, &list.page) else { return };
    let asked = fresh.catch_up(held);
    if asked.is_empty() {
        list.page = list.fresh.take();
        return regroup(app, tx);
    }
    let input = continued(&list.request, &asked);
    ask(app, &environment.clone(), "issues.list", input, move |app, tx, answer| {
        let Some(list) = current(app, &environment, ticket) else { return };
        let Some(fresh) = &mut list.fresh else { return };
        match answer {
            Ok(next) => {
                fresh.extend(&asked, next);
                read_as_deep(app, tx, environment, ticket);
            }
            Err(error) => {
                fresh.fail(&asked, &error);
                list.page = list.fresh.take();
                regroup(app, tx);
            }
        }
    });
}

fn continued(request: &Value, cursors: &Cursors) -> Value {
    let mut input = request.clone();
    input["cursors"] = json!(cursors);
    input
}

pub fn load_more(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, host: &str) {
    let Some(list) = issues_mut(app).lists.get_mut(environment) else { return };
    let Some(page) = list.page.as_ref().filter(|_| list.loading_more.is_none() && !list.loading)
    else {
        return;
    };
    let asked = page.cursors_for(host);
    list.loading_more = Some(host.to_owned());
    tx.animated();
    let (input, ticket, environment) =
        (continued(&list.request, &asked), list.ticket, environment.clone());
    ask(app, &environment.clone(), "issues.list", input, move |app, tx, answer| {
        let Some(list) = current(app, &environment, ticket) else { return };
        list.loading_more = None;
        if let Some(page) = &mut list.page {
            match answer {
                Ok(next) => page.extend(&asked, next),
                Err(error) => page.fail(&asked, &error),
            }
        }
        regroup(app, tx);
    });
}

/// Lays the pages held out as groups and lines. Run after anything they are made of changes.
pub fn regroup(app: &mut App, tx: &mut Tx) {
    let order = environments(app);
    let state = issues(app);
    let mut pages: Vec<(EnvironmentId, &Page)> = Vec::new();
    for environment in &order {
        let page = state.lists.get(environment).and_then(|list| list.page.as_ref());
        pages.extend(page.map(|page| (environment.clone(), page)));
    }
    let filters = &state.filters;
    let store = app.try_get::<Store>();
    let find = |env: &EnvironmentId, id: &str| store?.project(env, id).map(|project| &**project);
    let mut groups = list::group(&pages, &filters.q, filters.order, find);
    if let Some(host) = &filters.host {
        groups.retain(|group| group.tracker.host.eq_ignore_ascii_case(host));
    }
    for group in &mut groups {
        group.rows.retain(|row| !filters.hides(&row.environment, &row.entry.project_id));
    }
    let lines = lines(&groups);
    let state = issues_mut(app);
    state.groups = Rc::new(groups);
    state.lines = Rc::new(lines);
    tx.animated();
}

fn lines(groups: &[Group]) -> Vec<Line> {
    let mut lines = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        lines.push(Line::Header(at));
        let bare = group.rows.is_empty() && group.errors.is_empty() && group.more.is_empty();
        if !group.tracker.configured {
            lines.push(Line::Note(at, Note::NotConfigured));
        } else if bare {
            lines.push(Line::Note(at, Note::Empty));
        }
        lines.extend((0..group.errors.len()).map(|error| Line::Error(at, error)));
        lines.extend((0..group.rows.len()).map(|row| Line::Row(at, row)));
        lines.extend(group.more.iter().map(|environment| Line::More(at, environment.clone())));
    }
    lines
}

pub fn select(app: &mut App, tx: &mut Tx, selected: Option<DetailKey>) {
    let state = issues_mut(app);
    state.selected = selected;
    state.pull_request = None;
    tx.animated();
}

// Filters and saved views.

pub fn change_filters(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Filters)) {
    let state = issues_mut(app);
    // The view being looked at stays chosen while its filters change, and reads as modified.
    if state.picked_view.is_none() {
        let chosen = chosen_view(&state.views, None, &state.filters);
        state.picked_view = chosen.map(|(view, _)| view.id.clone());
    }
    change(&mut state.filters);
    state.filters = std::mem::take(&mut state.filters).bounded();
    let filters = state.filters.clone();
    ui_state::set(app, PREFERENCES, &filters);
    reload(app, tx, Again::No);
}

pub fn apply_view(app: &mut App, tx: &mut Tx, id: &str) {
    let state = issues_mut(app);
    let Some(view) = state.views.iter().find(|view| view.id == id).cloned() else { return };
    state.picked_view = Some(view.id);
    state.search.replace_text(&view.preferences.q);
    change_filters(app, tx, |filters| *filters = view.preferences);
}

pub fn save_views(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Vec<SavedView>)) {
    let views = &mut issues_mut(app).views;
    change(views);
    let views = views.clone();
    ui_state::set(app, VIEWS, &views);
    tx.animated();
}

/// The search field changed: the list follows once typing rests.
pub fn searched(app: &mut App, _: &mut Tx) {
    let state = issues_mut(app);
    state.typed += 1;
    let typed = state.typed;
    after(app, TYPING_PAUSE, move |app, tx| {
        if issues(app).typed == typed {
            search_now(app, tx);
        }
    });
}

pub fn search_now(app: &mut App, tx: &mut Tx) {
    let state = issues_mut(app);
    state.typed += 1;
    let text = state.search.text.trim().to_owned();
    if text != state.filters.q {
        change_filters(app, tx, |filters| filters.q = text);
    }
}

/// Search text typed but not asked for yet, or asked and not answered.
pub fn is_searching(app: &App) -> bool {
    let state = issues(app);
    let asked = &state.filters.q;
    state.search.text.trim() != asked
        || (!asked.is_empty() && state.lists.values().any(|list| list.loading))
}

// Labels and people.

pub fn candidates_key(environment: &str, scope: &ScopeRef, query: &str) -> String {
    let host = scope.host.as_deref().unwrap_or("");
    let ScopeRef { project_id, tracker, scope, .. } = scope;
    format!("{environment}\n{project_id}\n{tracker}\n{host}\n{scope}\n{query}")
}

/// Reads what a scope offers, unless it was read already. A failed read is tried again.
pub fn load_candidates(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    scope: &ScopeRef,
    query: &str,
) {
    let key = candidates_key(environment, scope, query);
    let held = issues_mut(app).candidates.get(&key);
    if matches!(held, Some(Load::Loading | Load::Ready(_))) {
        return;
    }
    issues_mut(app).candidates.insert(key.clone(), Load::Loading);
    tx.animated();
    let mut input = json!(scope);
    if !query.is_empty() {
        input["query"] = json!(query.chars().take(200).collect::<String>());
    }
    ask(app, environment, "issues.candidates", input, move |app, tx, answer| {
        let answer = answer.map_or_else(Load::Failed, Load::Ready);
        issues_mut(app).candidates.insert(key, answer);
        tx.animated();
    });
}

/// Everything known about several scopes at once, without repeats.
#[derive(Default)]
pub struct Offered {
    pub known: Candidates,
    pub loading: bool,
    pub failed: bool,
}

pub fn offered<'a>(
    app: &App,
    scopes: impl IntoIterator<Item = &'a (EnvironmentId, ScopeRef)>,
    query: &str,
) -> Offered {
    let mut all = Offered::default();
    let (mut labels, mut people) = (BTreeMap::new(), BTreeMap::new());
    for (environment, scope) in scopes {
        for query in if query.is_empty() { vec![""] } else { vec!["", query] } {
            match issues(app).candidates.get(&candidates_key(environment, scope, query)) {
                Some(Load::Ready(found)) => {
                    for label in &found.labels {
                        labels.entry(label.name.to_lowercase()).or_insert_with(|| label.clone());
                    }
                    for person in &found.assignees {
                        people.entry(person.login.clone()).or_insert_with(|| person.clone());
                    }
                    all.known.assignee_search |= found.assignee_search;
                    all.known.truncated |= found.truncated;
                }
                Some(Load::Loading) => all.loading = true,
                Some(Load::Failed(_)) => all.failed = true,
                None => {}
            }
        }
    }
    all.known.labels = labels.into_values().collect();
    all.known.assignees = people.into_values().collect();
    all
}

// Trackers that are not Git hosts.

pub fn load_trackers(app: &mut App, environment: &EnvironmentId) {
    let held = issues(app).trackers.get(environment);
    if matches!(held, Some(Load::Loading | Load::Ready(_))) {
        return;
    }
    issues_mut(app).trackers.insert(environment.clone(), Load::Loading);
    let environment = environment.clone();
    ask(app, &environment.clone(), "issueTrackers.list", json!({}), move |app, tx, answer| {
        let answer = answer.map_or_else(Load::Failed, Load::Ready);
        issues_mut(app).trackers.insert(environment.clone(), answer);
        crate::detail_state::resolve_waiting(app, tx, &environment);
    });
}

/// The listed row for an issue, for its reference and for what to show while it loads.
pub fn listed(app: &App, key: &DetailKey) -> Option<list::Row> {
    let groups = issues(app).groups.clone();
    let mut rows = groups.iter().flat_map(|group| &group.rows);
    rows.find(|row| row.environment == key.0 && row.entry.issue.url == key.1).cloned()
}

/// The scopes a new issue can be filed in, the most used first.
pub fn writable_scopes(app: &App) -> Vec<(EnvironmentId, ScopeRef)> {
    let state = issues(app);
    let order = environments(app);
    let mut pages: Vec<(EnvironmentId, &Page)> = Vec::new();
    for environment in order {
        let page = state.lists.get(&environment).and_then(|list| list.page.as_ref());
        pages.extend(page.map(|page| (environment, page)));
    }
    let mut scopes = crate::filters::filter_scopes(&pages, &projects(app));
    scopes.retain(|(environment, scope)| {
        let page = pages.iter().find(|(env, _)| env == environment).map(|(_, page)| page);
        page.is_some_and(|page| {
            page.trackers.iter().any(|tracker| {
                tracker.tracker == scope.tracker
                    && scope.host.as_ref().is_some_and(|h| h.eq_ignore_ascii_case(&tracker.host))
                    && tracker.capabilities.is_some_and(|can| can.create)
            })
        })
    });
    let rows = |scope: &ScopeRef| {
        let all = pages.iter().flat_map(|(_, page)| &page.entries);
        all.filter(|entry| entry.issue.scope.eq_ignore_ascii_case(&scope.scope)).count()
    };
    scopes.sort_by_cached_key(|(_, scope)| (Reverse(rows(scope)), scope.scope.to_lowercase()));
    scopes
}

pub fn scope_of(reference: &IssueRef) -> ScopeRef {
    ScopeRef {
        project_id: reference.project_id.clone(),
        tracker: reference.tracker.clone(),
        host: reference.host.clone(),
        scope: reference.scope.clone(),
        account_id: reference.account_id.clone(),
    }
}

/// Every tracker host the lists answered for: its key, kind, host and whether it can be read.
pub fn tracker_hosts(app: &App) -> Vec<(String, String, bool)> {
    let mut seen = HashSet::new();
    let mut hosts: Vec<(String, String, bool)> = Vec::new();
    for environment in environments(app) {
        let list = issues(app).lists.get(&environment);
        let page = list.and_then(|list| list.page.as_ref());
        for tracker in page.map(|page| page.trackers.as_slice()).unwrap_or_default() {
            if seen.insert(tracker.host.to_lowercase()) {
                hosts.push((tracker.tracker.clone(), tracker.host.clone(), tracker.configured));
            } else if tracker.configured {
                let held = hosts.iter_mut().find(|held| held.1.eq_ignore_ascii_case(&tracker.host));
                held.into_iter().for_each(|held| held.2 = true);
            }
        }
    }
    hosts
}
