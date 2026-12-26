//! What Git says about a folder: its live status, and its refs a page at a time.

use std::collections::HashMap;

use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription, ThreadRef};

use crate::draft::{Mode, edit};
use crate::logic::{self, Ref};
use crate::place::Place;
use crate::{Branches, actions};

const PAGE: usize = 100;

/// One folder on one server.
#[derive(Default)]
pub(crate) struct Checkout {
    /// Toolbars showing it. The status is followed while there are any.
    viewers: usize,
    stream: Option<Subscription>,
    pub status: Option<Status>,
    /// By search text.
    lists: HashMap<String, RefList>,
    /// The last search that loaded, shown while the next one does.
    shown: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Status {
    pub is_repo: bool,
    /// None on a detached head.
    pub branch: Option<String>,
    /// The checkout's top folder.
    pub root: Option<String>,
    /// `github`, `gitlab` and so on, and the name people know it by.
    pub host: Option<(String, String)>,
    refs_revision: Option<Value>,
}

#[derive(Default)]
struct RefList {
    refs: Vec<Ref>,
    is_repo: bool,
    next: Option<Value>,
    total: usize,
    loaded: bool,
    /// The request under way, by ticket. Answers to earlier ones are dropped.
    loading: Option<u64>,
    failed: bool,
}

/// What a picker shows for a search.
#[derive(Clone, Copy, Default)]
pub(crate) struct Listing<'a> {
    pub refs: &'a [Ref],
    pub total: usize,
    pub has_more: bool,
    pub is_loading: bool,
}

type Key = (EnvironmentId, String);

fn key(environment: &str, cwd: &str) -> Key {
    (environment.into(), cwd.to_owned())
}

pub(crate) fn get<'a>(app: &'a App, environment: &str, cwd: &str) -> Option<&'a Checkout> {
    app.get::<Branches>().checkouts.get(&key(environment, cwd))
}

pub(crate) fn status<'a>(app: &'a App, environment: &str, cwd: &str) -> Option<&'a Status> {
    get(app, environment, cwd)?.status.as_ref()
}

pub(crate) fn is_repo(app: &App, environment: &str, cwd: &str) -> Option<bool> {
    let checkout = get(app, environment, cwd)?;
    let listed = || checkout.lists.values().find(|list| list.loaded).map(|list| list.is_repo);
    checkout.status.as_ref().map(|status| status.is_repo).or_else(listed)
}

/// The branch the thread's folder has checked out now.
pub(crate) fn current_branch(app: &App, place: &Place) -> Option<String> {
    let checkout = get(app, place.environment(), place.cwd())?;
    if let Some(status) = checkout.status.as_ref().filter(|status| status.is_repo) {
        return status.branch.clone();
    }
    let listed = checkout.listing("").refs.iter().find(|item| item.current);
    listed.map(|item| item.name.clone())
}

impl Checkout {
    pub fn listing(&self, query: &str) -> Listing<'_> {
        let asked = self.lists.get(query);
        let list = asked.filter(|list| list.loaded).or_else(|| self.lists.get(&self.shown));
        let waiting = asked.is_none_or(|list| !list.loaded && !list.failed);
        let Some(list) = list else {
            return Listing { is_loading: waiting, ..Listing::default() };
        };
        Listing {
            refs: &list.refs,
            total: list.total,
            has_more: list.next.is_some(),
            is_loading: waiting,
        }
    }

    /// A ref any loaded page has.
    pub fn find(&self, name: &str) -> Option<&Ref> {
        self.lists.values().flat_map(|list| &list.refs).find(|item| item.name == name)
    }
}

/// Follows a folder while something shows it. Pair with [`unwatch`].
pub(crate) fn watch(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    let checkout = app.get_mut::<Branches>().checkouts.entry(key(environment, cwd)).or_default();
    checkout.viewers += 1;
    if checkout.stream.is_none() {
        follow(app, environment, cwd);
    }
}

pub(crate) fn unwatch(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    let checkouts = &mut app.get_mut::<Branches>().checkouts;
    if let Some(checkout) = checkouts.get_mut(&key(environment, cwd)) {
        checkout.viewers = checkout.viewers.saturating_sub(1);
        if checkout.viewers == 0 {
            // What is known stays, so coming back shows it at once.
            checkout.stream = None;
        }
    }
}

/// Streams end with their connection.
pub(crate) fn reconnected(app: &mut App, environment: &EnvironmentId) {
    let checkouts = app.get::<Branches>().checkouts.iter();
    let mine = checkouts.filter(|((id, _), _)| id == environment);
    let known: Vec<(String, bool)> =
        mine.map(|((_, cwd), checkout)| (cwd.clone(), checkout.viewers > 0)).collect();
    for (cwd, watched) in known {
        if watched {
            follow(app, environment, &cwd);
            reload(app, environment, &cwd);
        }
    }
}

fn follow(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    let payload = json!({ "cwd": cwd, "omitWorkingTreeFiles": true });
    let (id, folder) = (environment.clone(), cwd.to_owned());
    let stream =
        app.subscribe(environment, "subscribeVcsStatus", payload, move |app, tx, event| {
            if let StreamEvent::Values(values) = event {
                for value in values {
                    arrived(app, tx, &id, &folder, &value);
                }
            }
        });
    if let Some(checkout) = app.get_mut::<Branches>().checkouts.get_mut(&key(environment, cwd)) {
        checkout.stream = stream;
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Local {
    is_repo: bool,
    ref_name: Option<String>,
    source_control_provider: Option<Host>,
    working_tree: Value,
}

#[derive(Deserialize)]
struct Host {
    kind: String,
    #[serde(default)]
    name: String,
}

/// A status message carries the local half, the remote half or both.
fn read_status(before: Option<&Status>, event: &Value) -> Status {
    let mut status = before.cloned().unwrap_or_default();
    if let Some(local) = event.get("local").and_then(|local| Local::deserialize(local).ok()) {
        status.is_repo = local.is_repo;
        status.branch = local.ref_name;
        status.root = local.working_tree.get("rootPath").and_then(Value::as_str).map(str::to_owned);
        status.host = local.source_control_provider.map(|host| (host.kind, host.name));
    }
    if let Some(remote) = event.get("remote") {
        status.refs_revision = remote.get("refsRevision").cloned();
    }
    status
}

fn arrived(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, cwd: &str, event: &Value) {
    let checkouts = &mut app.get_mut::<Branches>().checkouts;
    let Some(checkout) = checkouts.get_mut(&key(environment, cwd)) else { return };
    let before = checkout.status.take();
    let status = read_status(before.as_ref(), event);
    let changed = before.as_ref() != Some(&status);
    let moved = before.is_some_and(|before| before.refs_revision != status.refs_revision);
    // A checkout made elsewhere, such as in a terminal, leaves the list behind.
    let behind = status.branch.as_ref().is_some_and(|branch| {
        let list = checkout.lists.get("").filter(|list| list.loaded);
        list.is_some_and(|list| {
            let listed = list.refs.iter().find(|item| item.name == *branch);
            listed.map_or(list.next.is_none(), |item| !item.current)
        })
    });
    checkout.status = Some(status);
    if moved || (behind && changed) {
        reload(app, environment, cwd);
    }
    if changed {
        actions::prune_holds(app);
        tx.animated();
    }
}

/// Loads a search unless it is there or on its way.
pub(crate) fn ensure(app: &mut App, environment: &EnvironmentId, cwd: &str, query: &str) {
    let list = get(app, environment, cwd).and_then(|checkout| checkout.lists.get(query));
    if list.is_none_or(|list| !list.loaded && list.loading.is_none()) {
        request(app, environment, cwd, query, None);
    }
}

/// Brings what a picker is about to show up to date, keeping the old list until then.
pub(crate) fn refresh(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    app.call(environment, "vcs.refreshStatus", json!({ "cwd": cwd }), |_, tx, _| tx.live_only());
    request(app, environment, cwd, "", None);
}

/// Loads the first pages again and forgets the searches nobody is looking at.
pub(crate) fn reload(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    let checkouts = &mut app.get_mut::<Branches>().checkouts;
    let Some(checkout) = checkouts.get_mut(&key(environment, cwd)) else { return };
    let shown = checkout.shown.clone();
    checkout.lists.retain(|query, _| query.is_empty() || *query == shown);
    let queries: Vec<String> = checkout.lists.keys().cloned().collect();
    for query in queries {
        request(app, environment, cwd, &query, None);
    }
}

pub(crate) fn load_more(app: &mut App, environment: &EnvironmentId, cwd: &str, query: &str) {
    let list = get(app, environment, cwd).and_then(|checkout| checkout.lists.get(query));
    let next = list.filter(|list| list.loading.is_none()).and_then(|list| list.next.clone());
    if next.is_some() {
        request(app, environment, cwd, query, next);
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Page {
    refs: Vec<Ref>,
    is_repo: bool,
    next_cursor: Option<Value>,
    total_count: usize,
}

/// Asks for refs once, without keeping them.
pub(crate) fn find_refs(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    payload: Value,
    then: impl FnOnce(&mut App, &mut Tx, Option<Vec<Ref>>) + Send + 'static,
) {
    actions::request(app, tx, environment, "vcs.listRefs", payload, move |app, tx, reply| {
        let page = reply.ok().and_then(|reply| Page::deserialize(reply).ok());
        then(app, tx, page.map(|page| page.refs));
    });
}

fn request(
    app: &mut App,
    environment: &EnvironmentId,
    cwd: &str,
    query: &str,
    cursor: Option<Value>,
) {
    if !app.environments.contains_key(environment) {
        return;
    }
    let mut payload = json!({ "cwd": cwd, "limit": PAGE });
    if !query.is_empty() {
        payload["query"] = query.into();
    }
    let more = cursor.is_some();
    if let Some(cursor) = cursor {
        payload["cursor"] = cursor;
    }
    let state = app.get_mut::<Branches>();
    let ticket = state.ticket();
    let checkout = state.checkouts.entry(key(environment, cwd)).or_default();
    let list = checkout.lists.entry(query.to_owned()).or_default();
    list.loading = Some(ticket);
    list.failed = false;
    let (id, folder, asked) = (environment.clone(), cwd.to_owned(), query.to_owned());
    app.call(environment, "vcs.listRefs", payload, move |app, tx, reply| {
        listed(app, &id, &folder, &asked, ticket, more, reply);
        apply_default_base(app, &id, &folder);
        tx.animated();
    });
}

fn listed(
    app: &mut App,
    environment: &EnvironmentId,
    cwd: &str,
    query: &str,
    ticket: u64,
    more: bool,
    reply: Result<Value, RpcError>,
) {
    let checkouts = &mut app.get_mut::<Branches>().checkouts;
    let Some(checkout) = checkouts.get_mut(&key(environment, cwd)) else { return };
    let Some(list) = checkout.lists.get_mut(query) else { return };
    if list.loading != Some(ticket) {
        return;
    }
    list.loading = None;
    let Some(page) = reply.ok().and_then(|reply| Page::deserialize(reply).ok()) else {
        list.failed = true;
        return;
    };
    if more {
        // A ref made between two pages moves the rest along, so the next page can repeat some.
        let known: std::collections::HashSet<String> =
            list.refs.iter().map(|item| item.name.clone()).collect();
        list.refs.extend(page.refs.into_iter().filter(|item| !known.contains(&item.name)));
        list.total = list.total.max(page.total_count);
    } else {
        list.refs = page.refs;
        list.total = page.total_count;
    }
    list.is_repo = page.is_repo;
    list.next = page.next_cursor;
    list.loaded = true;
    checkout.shown = query.to_owned();
}

/// New worktrees start from the default branch until someone picks another.
pub(crate) fn apply_default_base(app: &mut App, environment: &EnvironmentId, cwd: &str) {
    let Some(checkout) = get(app, environment, cwd) else { return };
    let Some(list) = checkout.lists.get("").filter(|list| list.loaded) else { return };
    let Some(base) = logic::default_base(&list.refs).map(|item| item.name.clone()) else { return };
    let waiting = |thread: &&ThreadRef| {
        thread.environment == *environment
            && Place::of(app, thread).is_some_and(|place| {
                !place.started
                    && place.starts_worktree()
                    && place.branch.is_none()
                    && place.root() == cwd
            })
    };
    let drafts = app.get::<Branches>().drafts.keys();
    let threads: Vec<ThreadRef> = drafts.filter(waiting).cloned().collect();
    for thread in threads {
        edit(app, &thread, |draft| draft.branch = Some(base.clone()));
    }
}

/// Keeps a new worktree's base branch across machines if the other one has it too.
pub(crate) fn carry_base(app: &mut App, tx: &mut Tx, thread: &ThreadRef, branch: String) {
    let Some(place) = Place::of(app, thread) else { return };
    let payload = json!({
        "cwd": place.root(),
        "query": &branch,
        "includeMatchingRemoteRefs": true,
        "refresh": true,
        "limit": PAGE,
    });
    let Some(generation) = place.draft.map(|draft| draft.generation) else { return };
    let target = thread.clone();
    app.get_mut::<Branches>().carrying.insert(thread.clone());
    find_refs(app, tx, &thread.environment, payload, move |app, tx, refs| {
        if crate::draft(app, &target).is_none_or(|draft| draft.generation != generation)
            || !app.get_mut::<Branches>().carrying.remove(&target)
        {
            return;
        }
        if refs.is_some_and(|refs| refs.iter().any(|item| item.name == branch)) {
            edit(app, &target, |draft| {
                if draft.mode == Mode::Worktree && draft.worktree_path.is_none() {
                    draft.branch = Some(branch);
                }
            });
            tx.animated();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_keeps_the_half_an_event_leaves_out() {
        let first = json!({
            "_tag": "snapshot",
            "local": { "isRepo": true, "refName": "main", "workingTree": { "rootPath": "/p" } },
            "remote": { "refsRevision": 4 },
        });
        let status = read_status(None, &first);
        assert_eq!((status.branch.as_deref(), status.root.as_deref()), (Some("main"), Some("/p")));
        let local = json!({ "local": { "isRepo": true, "refName": null, "workingTree": {} } });
        let detached = read_status(Some(&status), &local);
        assert_eq!((detached.branch, detached.refs_revision), (None, Some(json!(4))));
        let remote = read_status(Some(&status), &json!({ "remote": { "refsRevision": 5 } }));
        assert_eq!(
            (remote.branch.as_deref(), remote.refs_revision),
            (Some("main"), Some(json!(5)))
        );
    }
}
