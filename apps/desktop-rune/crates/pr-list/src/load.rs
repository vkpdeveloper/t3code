//! Asking the servers, and keeping what they said up to date.

use std::collections::{BTreeSet, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, StreamEvent};
use t3_store::Store;
use t3_ui::after;

use crate::hosts;
use crate::merge::{Candidate, Share, share_out};
use crate::model::{
    Actor, Failure, FilterOptions, Involvement, Label, ListResult, ListState, Stat,
};
use crate::query::{self, Filters};
use crate::read::{Ask, Kind, Question};
use crate::state::{
    Line, Picker, PrList, Watch, rebuild, settle_changes, state, state_mut, stats_key,
};

const TYPING: Duration = Duration::from_millis(250);
/// Several refreshes often arrive together, one for each thing that changed.
const BURST: Duration = Duration::from_millis(300);
const STATS_PER_READ: usize = 500;

/// Every server the app knows, connected or not, in a steady order.
pub fn environments(app: &App) -> Vec<EnvironmentId> {
    let shells = app.get::<Store>().shells().map(|(id, _)| id);
    app.environments.keys().chain(shells).cloned().collect::<BTreeSet<_>>().into_iter().collect()
}

pub fn environment_label(app: &App, environment: &str) -> String {
    let known = app.environments.get(environment).map(|e| e.label.clone());
    known.filter(|label| !label.is_empty()).unwrap_or_else(|| "Environment".into())
}

/// The project the list is limited to, if it is still there.
fn scoped_project(app: &App) -> Option<(EnvironmentId, String)> {
    let prefs = &state(app).prefs;
    let id = prefs.project_id.as_deref()?;
    let environment = prefs.environment_id.as_deref();
    let mut projects = app.get::<Store>().projects();
    projects
        .find(|(env, project)| {
            *project.id == *id && environment.is_none_or(|wanted| ***env == *wanted)
        })
        .map(|(env, project)| (env.clone(), project.id.to_string()))
}

fn shares(app: &App) -> Vec<Share> {
    let list = state(app);
    let mut environments = environments(app);
    if let Some(wanted) = list.prefs.environment() {
        // A saved server that is gone would leave an empty page with no way to tell why.
        if environments.contains(&wanted) {
            environments = vec![wanted];
        }
    }
    let whole = |environment: EnvironmentId| Share { environment, projects: None };
    if let Some((environment, _)) = scoped_project(app) {
        return vec![whole(environment)];
    }
    let store = app.get::<Store>();
    let loaded = |id: &EnvironmentId| store.shell(id).is_some_and(|s| s.is_loaded());
    if !environments.iter().all(loaded) {
        return environments.into_iter().map(whole).collect();
    }
    let candidates: Vec<Candidate> = store
        .projects()
        .map(|(environment, project)| {
            let identity = project.repository_identity.as_ref();
            let key = identity.map(|held| held.canonical_key.to_string());
            Candidate {
                environment: environment.clone(),
                project: project.id.to_string(),
                repository: key.filter(|key| !key.is_empty()),
                host: identity.and_then(hosts::of),
            }
        })
        .collect();
    let away = environments.iter().filter(|id| !app.environments.contains_key(*id));
    let away: HashSet<EnvironmentId> = away.cloned().collect();
    share_out(&candidates, &environments, &list.hosts, &away)
}

/// Asks for whatever the page now needs and does not have. Cheap when nothing changed.
pub fn sync(app: &mut App, tx: &mut Tx) {
    if !state(app).open {
        return;
    }
    watch(app);
    let project = scoped_project(app).map(|(_, id)| id);
    let list = state(app);
    let prefs = &list.prefs;
    let menu = prefs.menu();
    let browse = Question {
        state: prefs.state,
        involvement: prefs.involvement,
        project_id: project,
        host: prefs.host.clone(),
        filters: menu.clone(),
        text: String::new(),
    };
    let sent = query::parse(&list.sent);
    let search = (!list.sent.trim().is_empty()).then(|| Question {
        filters: query::bound(query::combine(&menu, &sent.filters)),
        text: sent.text,
        ..browse.clone()
    });
    let prioritized = prefs.involvement == Involvement::All && list.search.text.trim().is_empty();
    let facets = list.picking.which.is_some().then(|| Question {
        state: ListState::All,
        filters: Filters::default(),
        ..browse.clone()
    });
    ask(app, Kind::Browse, Some(browse.clone()));
    ask(app, Kind::Search, search);
    // An empty list has nothing to put first.
    let full = state(app).reads.get(&Kind::Browse).is_some_and(|read| {
        read.is_answered() && read.shown().is_some_and(|merged| !merged.rows.is_empty())
    });
    if !prioritized || full {
        let role = |involvement| prioritized.then(|| Question { involvement, ..browse.clone() });
        ask(app, Kind::Authored, role(Involvement::Authored));
        ask(app, Kind::Reviewing, role(Involvement::Reviewing));
    }
    if facets.is_some() {
        ask(app, Kind::Facets, facets);
    }
    rebuild(app);
    want_stats(app);
    tx.animated();
}

fn ask(app: &mut App, kind: Kind, question: Option<Question>) {
    let Some(question) = question else {
        state_mut(app).reads.remove(&kind);
        return;
    };
    let shares = shares(app);
    let connected: HashSet<EnvironmentId> = app.environments.keys().cloned().collect();
    let read = state_mut(app).reads.entry(kind).or_default();
    read.turn_to(&question, shares);
    let asks = read.unasked(|id| connected.contains(id));
    send(app, kind, asks);
}

fn send(app: &mut App, kind: Kind, asks: Vec<Ask>) {
    for ask in asks {
        let connected: HashSet<EnvironmentId> = app.environments.keys().cloned().collect();
        let list = state_mut(app);
        list.requests += 1;
        let id = list.requests;
        let Some(read) = list.reads.get_mut(&kind) else { return };
        let environment = read.parts[ask.part].share.environment.clone();
        if !connected.contains(&environment) {
            read.lose(&environment);
            continue;
        }
        read.sent(&ask, id);
        let payload = read.payload(&ask);
        let (continues, from) = (ask.cursors.is_some(), environment.clone());
        app.call(&environment, "pullRequests.list", payload, move |app, tx, result| {
            let (answer, failure) = match result {
                Ok(value) => match ListResult::read(&from, value) {
                    Some(answer) => (Some(answer), None),
                    None => {
                        let message = "The server's answer could not be read.".into();
                        (None, Some(Failure { message, reason: None }))
                    }
                },
                Err(error) => {
                    let (failure, partial) = Failure::read(&error);
                    (partial.and_then(|v| ListResult::read(&from, v)), Some(failure))
                }
            };
            answered(app, tx, kind, id, continues, &from, answer, failure);
        });
    }
}

#[expect(clippy::too_many_arguments, reason = "one reply, called from one place")]
fn answered(
    app: &mut App,
    tx: &mut Tx,
    kind: Kind,
    id: u64,
    continues: bool,
    from: &EnvironmentId,
    answer: Option<ListResult>,
    failure: Option<Failure>,
) {
    let list = state_mut(app);
    let providers = answer.as_ref().map(|answer| answer.providers.clone());
    let Some(read) = list.reads.get_mut(&kind) else { return };
    let Some(rows) = read.answer(id, continues, answer, failure) else { return };
    if let Some(providers) = providers {
        list.hosts.remember(from, &providers);
    }
    settle_changes(app, &rows);
    let list = state_mut(app);
    if !list.reads.values().any(|read| read.is_busy()) {
        list.refreshing = false;
    }
    // What a server says about its hosts can move a repository to a server that reads it.
    sync(app, tx);
}

/// Runs after every key in the search field.
pub fn typed(app: &mut App, _tx: &mut Tx) {
    let list = state_mut(app);
    list.turn += 1;
    let turn = list.turn;
    if home_of(app, state(app).search.text.trim()).is_none() {
        rebuild(app);
    }
    after(app, TYPING, move |app, tx| {
        if state(app).turn == turn {
            submit(app, tx);
        }
    });
}

/// Sends the search as it stands, without waiting for a pause in typing. The address of a pull
/// request opens it instead, and puts the search back.
pub fn submit(app: &mut App, tx: &mut Tx) {
    let list = state_mut(app);
    list.turn += 1;
    let text = list.search.text.trim().to_owned();
    if let Some(environment) = home_of(app, &text) {
        let list = state_mut(app);
        list.search = rune::TextEdit::new(&list.sent);
        rebuild(app);
        crate::actions::select(app, tx, &environment, &text);
        return;
    }
    let list = state_mut(app);
    if list.sent == text && list.prefs.q == text {
        return;
    }
    list.sent = text.clone();
    crate::state::set_prefs(app, tx, |prefs| prefs.q = text);
}

pub fn load_more(app: &mut App, tx: &mut Tx) {
    let kind = state(app).active_kind();
    let asks = state(app).reads.get(&kind).map(|read| read.more()).unwrap_or_default();
    send(app, kind, asks);
    tx.animated();
}

/// Reads everything on the page again, in place.
fn reload(app: &mut App, environment: Option<&str>) {
    let stale = |key: &String| environment.is_none_or(|id| key.starts_with(&format!("{id} ")));
    state_mut(app).stats_asked.retain(|key| !stale(key));
    let kinds: Vec<Kind> = state(app).reads.keys().copied().collect();
    for kind in kinds {
        let asks = state(app).reads.get(&kind).map(|read| read.again(environment));
        send(app, kind, asks.unwrap_or_default());
    }
    want_stats(app);
}

/// Reads one server's rows again after something was done to one of them.
pub fn reread(app: &mut App, tx: &mut Tx, environment: &str) {
    reload(app, Some(environment));
    sync(app, tx);
}

/// The refresh button: has the servers forget what the hosts told them, then reads again.
pub fn refresh(app: &mut App, tx: &mut Tx) {
    let connected: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    state_mut(app).refreshing = true;
    state_mut(app).hosts = Default::default();
    state_mut(app).stats.clear();
    for environment in connected {
        let id = environment.clone();
        app.call(&environment, "pullRequests.invalidate", json!({}), move |app, tx, _| {
            reload(app, Some(&id));
            sync(app, tx);
        });
    }
    sync(app, tx);
}

/// Follows each server's word that a host said something new.
fn watch(app: &mut App) {
    let connected: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    for environment in connected {
        if state(app).watching.contains_key(&environment) {
            continue;
        }
        let id = environment.clone();
        let stream = app.subscribe(
            &environment,
            "pullRequests.subscribeRefreshes",
            json!({ "scoped": true }),
            move |app, _, event| match event {
                StreamEvent::Values(values) => {
                    if let Some(signal) = values.last() {
                        heard(app, &id, signal);
                    }
                }
                StreamEvent::End(_) => {}
            },
        );
        state_mut(app).watching.insert(environment, Watch { _stream: stream, last: None });
    }
}

fn heard(app: &mut App, environment: &EnvironmentId, signal: &Value) {
    let revision = signal.as_u64().or_else(|| signal.get("revision")?.as_u64());
    let stream = signal.get("streamId").and_then(Value::as_str).map(str::to_owned);
    let Some(revision) = revision else { return };
    let Some(watch) = state_mut(app).watching.get_mut(environment) else { return };
    let last = watch.last.replace((revision, stream));
    // The first signal says where the server is, which is where our reads began.
    if last.is_none() || last == watch.last {
        return;
    }
    let (id, now) = (environment.clone(), watch.last.clone());
    after(app, BURST, move |app, tx| {
        let list = state(app);
        if list.open && list.watching.get(&id).is_some_and(|watch| watch.last == now) {
            reload(app, Some(&id));
            sync(app, tx);
        }
    });
}

/// The page came on screen.
pub fn show(app: &mut App, tx: &mut Tx) {
    if !state(app).open {
        state_mut(app).open = true;
        sync(app, tx);
        if state(app).reads.get(&Kind::Browse).is_some_and(|read| read.is_answered()) {
            reload(app, None);
        }
    }
}

pub fn hide(app: &mut App) {
    let list = state_mut(app);
    list.open = false;
    list.watching.clear();
}

/// Threads change the shell all the time; only a different set of projects changes what is asked.
pub fn shell_changed(app: &mut App, tx: &mut Tx) {
    let mut known = DefaultHasher::new();
    let store = app.get::<Store>();
    for (id, shell) in store.shells() {
        (id, shell.is_loaded()).hash(&mut known);
    }
    for (id, project) in store.projects() {
        let key = project.repository_identity.as_ref().map(|held| &held.canonical_key);
        (id, &project.id, &project.title, key).hash(&mut known);
    }
    let known = known.finish();
    if state(app).projects != known {
        state_mut(app).projects = known;
        sync(app, tx);
    }
}

pub fn connected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    state_mut(app).watching.remove(environment);
    sync(app, tx);
}

pub fn disconnected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let list = state_mut(app);
    list.watching.remove(environment);
    for read in list.reads.values_mut() {
        read.lose(environment);
    }
    sync(app, tx);
}

/// The rows on screen moved, so other line counts may be missing.
pub fn scrolled(app: &mut App, range: std::ops::Range<usize>) {
    state_mut(app).visible = range;
    want_stats(app);
}

/// Lists come without line counts from hosts that make them expensive.
fn want_stats(app: &mut App) {
    let list = state(app);
    let lines = if list.measures_all() {
        &list.lines[..]
    } else {
        let end = list.visible.end.min(list.lines.len());
        &list.lines[list.visible.start.min(end)..end]
    };
    let mut wanted: Vec<(EnvironmentId, Vec<(String, Value)>)> = Vec::new();
    for line in lines {
        let Line::Row(row) = line else { continue };
        if !list.lacks_stats(row) || !app.environments.contains_key(&row.environment) {
            continue;
        }
        let reference = json!({ "projectId": row.project_id, "host": row.host,
            "repository": row.repository, "number": row.number });
        let item = (PrList::stats_key(row), reference);
        match wanted.iter_mut().find(|(environment, _)| *environment == row.environment) {
            Some((_, items)) => items.push(item),
            None => wanted.push((row.environment.clone(), vec![item])),
        }
    }
    for (environment, items) in wanted {
        for batch in items.chunks(STATS_PER_READ) {
            let (keys, refs): (Vec<String>, Vec<Value>) = batch.iter().cloned().unzip();
            state_mut(app).stats_asked.extend(keys);
            let from = environment.clone();
            let payload = json!({ "refs": refs });
            app.call(&environment, "pullRequests.listStats", payload, move |app, tx, result| {
                // Without them a row simply shows no counts.
                let Ok(mut answer) = result else { return };
                let stats: Vec<Stat> =
                    serde_json::from_value(answer["stats"].take()).unwrap_or_default();
                for stat in stats {
                    let host = stat.host.as_deref();
                    let key =
                        stats_key(&from, &stat.project_id, host, &stat.repository, stat.number);
                    state_mut(app).stats.insert(key, (stat.additions, stat.deletions));
                }
                rebuild(app);
                tx.animated();
            });
        }
    }
}

/// Looks an author or a label up on the hosts, for the ones no loaded row carries.
pub fn look_up(app: &mut App, tx: &mut Tx, wait: bool) {
    let picking = &mut state_mut(app).picking;
    picking.turn += 1;
    let turn = picking.turn;
    if wait {
        after(app, TYPING, move |app, tx| {
            if state(app).picking.turn == turn {
                look_up(app, tx, false);
            }
        });
        return;
    }
    let Some(which) = picking.which else { return };
    picking.failed = false;
    picking.waiting = 0;
    let text = picking.search.text.trim().to_owned();
    let kind = match which {
        Picker::Authors => "authors",
        Picker::Labels => "labels",
    };
    let (project, host) = (scoped_project(app).map(|(_, id)| id), state(app).prefs.host.clone());
    for share in shares(app) {
        if !app.environments.contains_key(&share.environment) {
            continue;
        }
        let mut payload = json!({ "kind": kind });
        let mut add = |name: &str, value: Option<Value>| {
            if let Some(value) = value {
                payload[name] = value;
            }
        };
        add("projectId", project.clone().map(Value::from));
        add("projectIds", share.projects.map(Value::from));
        add("host", host.clone().map(Value::from));
        add("query", (!text.is_empty()).then(|| text.clone().into()));
        state_mut(app).picking.waiting += 1;
        app.call(
            &share.environment,
            "pullRequests.filterOptions",
            payload,
            move |app, tx, answer| {
                let picking = &mut state_mut(app).picking;
                if picking.turn != turn {
                    return;
                }
                picking.waiting -= 1;
                match answer.ok().and_then(|v| serde_json::from_value::<FilterOptions>(v).ok()) {
                    Some(found) => {
                        let actor = |actor: &Actor| actor.login.to_lowercase();
                        let label = |label: &Label| label.name.to_lowercase();
                        remember(&mut picking.authors, found.authors, actor);
                        remember(&mut picking.labels, found.labels, label);
                    }
                    None => picking.failed = true,
                }
                tx.animated();
            },
        );
    }
    tx.animated();
}

fn remember<T>(held: &mut Vec<T>, found: Vec<T>, key: impl Fn(&T) -> String) {
    for item in found {
        if !held.iter().any(|known| key(known) == key(&item)) {
            held.push(item);
        }
    }
}

/// The host, repository and number in the address of a pull request.
fn address(typed: &str) -> Option<(String, String)> {
    let rest = typed.strip_prefix("https://").or_else(|| typed.strip_prefix("http://"))?;
    if rest.contains(char::is_whitespace) {
        return None;
    }
    let path = rest.split(['?', '#']).next()?;
    let mut parts = path.split('/').filter(|part| !part.is_empty() && *part != "-");
    let host = parts.next()?.to_lowercase();
    let parts: Vec<&str> = parts.collect();
    let kinds = ["pull", "pulls", "merge_requests", "pull-requests", "pullrequest"];
    let at = parts.iter().rposition(|part| kinds.contains(part)).filter(|at| *at > 0)?;
    parts.get(at + 1)?.parse::<u64>().ok()?;
    Some((host, parts[..at].join("/").to_lowercase()))
}

/// The server that can read this pull request: one with its repository, or at least its host.
pub fn home_of(app: &App, typed: &str) -> Option<EnvironmentId> {
    let (host, repository) = address(typed)?;
    let wanted = state(app).prefs.environment();
    let store = app.get::<Store>();
    let mut best: Option<(u8, EnvironmentId)> = None;
    for (environment, project) in store.projects() {
        let Some(identity) = &project.repository_identity else { continue };
        if hosts::of(identity).as_deref() != Some(&host) {
            continue;
        }
        let key = identity.canonical_key.to_lowercase();
        let own = key.split_once('/').is_some_and(|(_, path)| path == repository);
        let rank = 2 * u8::from(own) + u8::from(wanted.as_ref() == Some(environment));
        if best.as_ref().is_none_or(|(held, _)| rank > *held) {
            best = Some((rank, environment.clone()));
        }
    }
    best.map(|(_, environment)| environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_address_of_a_pull_request_is_one() {
        let found = |typed| address(typed).map(|(host, repository)| format!("{host} {repository}"));
        let github = found("https://github.com/Acme/atlas/pull/12/files#diff");
        assert_eq!(github.as_deref(), Some("github.com acme/atlas"));
        let gitlab = found("https://git.acme.dev/a/b/c/-/merge_requests/7");
        assert_eq!(gitlab.as_deref(), Some("git.acme.dev a/b/c"));
        assert_eq!(found("https://github.com/acme/atlas/pulls"), None);
        assert_eq!(found("fix https://github.com/acme/atlas/pull/1"), None);
    }
}
