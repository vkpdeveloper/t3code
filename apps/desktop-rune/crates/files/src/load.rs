//! Reads folders, search results and git status from the server, and keeps them current.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, StreamEvent, ThreadRef};
use t3_prefs::t;
use t3_store::{Item, ItemBody, Status, Store};

use crate::changes::Changes;
use crate::state::{
    Browser, Files, Item as Shown, Land, Root, browser, browser_mut, finish_reveal, rebuild,
    remembered_open, root_of,
};
use crate::tree::{self, Entry, Path, Tree};

const MAX_REQUESTS: usize = 4;
const MAX_RESULTS: usize = 200;
const TYPING_PAUSE: std::time::Duration = std::time::Duration::from_millis(120);

/// Runs `work` off the UI thread and hands `then` what it made.
pub fn background<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else { return };
    let run = move || {
        let made = work();
        handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, made));
    };
    // The only failure is a machine that cannot start one more thread.
    let _ = std::thread::Builder::new().name("files".into()).spawn(run);
}

/// Makes the browser of `root`, if there is none yet.
pub fn ensure(app: &mut App, thread: &ThreadRef, root: &Root) {
    if browser(app, root).is_none() {
        let open = remembered_open(app, root);
        let local = is_local(&root.environment);
        let browser = Browser::new(root.clone(), thread.clone(), local, open);
        app.get_mut::<Files>().browsers.insert(root.clone(), browser);
    }
}

/// A panel for `thread` appeared.
pub fn shown(app: &mut App, thread: &ThreadRef, root: &Root) {
    ensure(app, thread, root);
    let Some(browser) = browser_mut(app, root) else { return };
    browser.panels += 1;
    browser.thread = thread.clone();
    if browser.panels == 1 {
        mark_stale(browser);
        follow_status(app, root);
        request_if_needed(app, root, "");
        load_visible(app, root);
    }
}

pub fn hidden(app: &mut App, root: &Root) {
    let Some(browser) = browser_mut(app, root) else { return };
    browser.panels = browser.panels.saturating_sub(1);
    if browser.panels == 0 {
        browser.status = None;
        browser.waiting.clear();
    }
}

/// The server and the app run on the same machine when they share a folder with the same id in it.
fn is_local(environment: &str) -> bool {
    std::fs::read_to_string(t3_prefs::state_dir().join("environment-id"))
        .is_ok_and(|id| id.trim() == environment)
}

fn mark_stale(browser: &mut Browser) {
    for listing in browser.tree.folders.values_mut() {
        listing.stale = true;
        listing.error = None;
    }
}

/// Reads again what is on screen, and the rest once it comes on screen.
pub fn refresh(app: &mut App, tx: &mut Tx, root: &Root) {
    let Some(browser) = browser_mut(app, root) else { return };
    mark_stale(browser);
    rebuild(app, tx, root, Land::Glide);
    request_if_needed(app, root, "");
    load_visible(app, root);
    if self::browser(app, root).is_some_and(|browser| !browser.search.query().is_empty()) {
        ask(app, root);
    }
}

/// Reads `folders` again now, on screen or not, after they were changed from here.
pub fn reread(app: &mut App, root: &Root, folders: impl IntoIterator<Item = Path>) {
    for folder in folders {
        let Some(browser) = browser_mut(app, root) else { return };
        let Some(listing) = browser.tree.folders.get_mut(&folder) else { continue };
        listing.stale = true;
        listing.error = None;
        // An answer already on its way may be from before the change.
        listing.loading = false;
        request_if_needed(app, root, &folder);
    }
}

/// Loads the open folders on screen that have not been or may have changed.
pub fn load_visible(app: &mut App, root: &Root) {
    let Some(browser) = browser(app, root).filter(|b| b.panels > 0 && b.search.found.is_none())
    else {
        return;
    };
    let on_screen = browser.visible.clone().filter_map(|index| browser.item(index));
    let rows = on_screen.flat_map(|item| match item {
        Shown::Row(row) => std::slice::from_ref(row),
        Shown::Block { rows, .. } => rows,
    });
    let wanted: Vec<Path> = rows.filter(|row| row.is_open()).map(|row| row.path.clone()).collect();
    for folder in wanted {
        request_if_needed(app, root, &folder);
    }
}

pub fn request_if_needed(app: &mut App, root: &Root, folder: &str) {
    if !app.environments.contains_key(&root.environment) {
        return;
    }
    let Some(browser) = browser_mut(app, root) else { return };
    let listing = browser.tree.folders.get(folder);
    if !listing.is_none_or(|listing| listing.wants_loading()) {
        return;
    }
    let folder: Path = folder.into();
    if browser.requests >= MAX_REQUESTS {
        if !browser.waiting.contains(&folder) {
            browser.waiting.push_back(folder);
        }
        return;
    }
    browser.requests += 1;
    browser.tree.folders.entry(folder.clone()).or_default().loading = true;
    let payload = json!({ "cwd": root.cwd, "directoryPath": folder });
    let to = root.clone();
    app.call(
        &root.environment,
        "projects.listEntries",
        payload,
        move |app, tx, result| match result {
            Ok(reply) => {
                let parent = folder.clone();
                let read = move || (read_entries(&reply, Some(&parent)), is_truncated(&reply));
                background(app, read, move |app, tx, (entries, truncated)| {
                    listed(app, tx, &to, &folder, Ok((entries, truncated)));
                });
                tx.live_only();
            }
            Err(error) => listed(app, tx, &to, &folder, Err(error.to_string())),
        },
    );
}

fn is_truncated(reply: &Value) -> bool {
    reply.get("truncated").and_then(Value::as_bool).unwrap_or(false)
}

/// Reads and sorts the entries of a reply. `parent` keeps only what is directly inside it.
fn read_entries(reply: &Value, parent: Option<&str>) -> Vec<Entry> {
    let sent = reply.get("entries").and_then(Value::as_array);
    let read = |entry: &Value| {
        let path = entry.get("path")?.as_str()?;
        let wanted = !path.is_empty() && parent.is_none_or(|p| crate::path::parent(path) == p);
        wanted.then(|| Entry {
            path: path.into(),
            folder: entry.get("kind").and_then(Value::as_str) == Some("directory"),
            ignored: entry.get("ignored").and_then(Value::as_bool).unwrap_or(false),
        })
    };
    let mut entries: Vec<Entry> = sent.into_iter().flatten().filter_map(read).collect();
    tree::sort(&mut entries);
    entries
}

fn listed(
    app: &mut App,
    tx: &mut Tx,
    root: &Root,
    folder: &Path,
    result: Result<(Vec<Entry>, bool), String>,
) {
    let Some(browser) = browser_mut(app, root) else { return };
    browser.requests = browser.requests.saturating_sub(1);
    let tree = &mut browser.tree;
    let is_first = tree.folders.get(folder).is_none_or(|listing| listing.entries.is_none());
    match result {
        Ok((entries, truncated)) => {
            tree.list(folder, entries, truncated);
            // A folder that holds only a folder opens along with it.
            if is_first && tree.open.contains(folder) {
                let ignored = tree.find(folder).is_some_and(|entry| entry.ignored);
                let end = tree.chain_end(folder, ignored);
                tree.open.insert(end);
            }
            if browser.opens_all {
                let inside: Vec<Path> = tree.all_folders().cloned().collect();
                tree.open.extend(inside);
            }
        }
        Err(error) => {
            let listing = tree.folders.entry(folder.clone()).or_default();
            (listing.loading, listing.stale) = (false, false);
            listing.error = Some(error);
        }
    }
    rebuild(app, tx, root, Land::Glide);
    finish_reveal(app, tx, root);
    if let Some(next) = browser_mut(app, root).and_then(|browser| browser.waiting.pop_front()) {
        request_if_needed(app, root, &next);
    }
    load_visible(app, root);
}

/// The search text changed.
pub fn search_changed(app: &mut App, tx: &mut Tx, root: &Root) {
    let Some(browser) = browser_mut(app, root) else { return };
    browser.search.asked += 1;
    let asked = browser.search.asked;
    if browser.search.query().is_empty() {
        browser.search.found = None;
        browser.search.loading = false;
        browser.search.error = None;
        rebuild(app, tx, root, Land::AtOnce);
        // Back to where the person was before searching.
        if let Some(row) = self::browser(app, root).and_then(|browser| browser.cursor_row()) {
            let key = row.key.clone();
            tx.scroll_center_in(crate::view::SCROLLER, &*key);
        }
        load_visible(app, root);
        return;
    }
    browser.search.loading = true;
    let to = root.clone();
    t3_ui::after(app, TYPING_PAUSE, move |app, tx| {
        if self::browser(app, &to).is_some_and(|browser| browser.search.asked == asked) {
            ask(app, &to);
        }
        tx.live_only();
    });
}

pub fn ask(app: &mut App, root: &Root) {
    let Some(browser) = browser_mut(app, root) else { return };
    browser.search.asked += 1;
    browser.search.error = None;
    let asked = browser.search.asked;
    let query = browser.search.query();
    let payload = json!({ "cwd": root.cwd, "query": query, "limit": MAX_RESULTS });
    let to = root.clone();
    app.call(&root.environment, "projects.searchEntries", payload, move |app, tx, result| {
        let failed = t!(app, "Unable to search files.");
        let Some(browser) = browser_mut(app, &to).filter(|b| b.search.asked == asked) else {
            return tx.live_only();
        };
        let search = &mut browser.search;
        search.loading = false;
        match result {
            Ok(reply) => {
                search.truncated = is_truncated(&reply);
                let best = reply.pointer("/entries/0/path").and_then(Value::as_str);
                search.found = Some(Tree::of_results(read_entries(&reply, None)));
                rebuild(app, tx, &to, Land::AtOnce);
                select_best(app, tx, &to, best);
            }
            Err(error) => {
                let error = error.to_string();
                search.error = Some(if error.is_empty() { failed } else { error });
            }
        }
    });
}

/// Return in the search field opens what is selected, so the best match is.
fn select_best(app: &mut App, tx: &mut Tx, root: &Root, best: Option<&str>) {
    let Some(browser) = browser_mut(app, root) else { return };
    let row = best.and_then(|best| tree::position(&browser.rows, best)).map(|at| &browser.rows[at]);
    if let Some(row) = row {
        tx.scroll_into_view_in(crate::view::SCROLLER, &*row.key);
        let path = row.path.clone();
        browser.selection.only(path);
    }
}

fn follow_status(app: &mut App, root: &Root) {
    let to = root.clone();
    let payload = json!({ "cwd": root.cwd });
    let on = move |app: &mut App, tx: &mut Tx, event| {
        let StreamEvent::Values(events) = event else { return tx.live_only() };
        let changes = events.iter().rev().find_map(|event| Changes::from_event(event, &to.cwd));
        let (Some(_), Some(browser)) = (&changes, browser_mut(app, &to)) else {
            return tx.live_only();
        };
        if browser.changes == changes {
            return tx.live_only();
        }
        tx.animated();
        // Something was written since, so there may be new files as well.
        if std::mem::replace(&mut browser.changes, changes).is_some() {
            refresh(app, tx, &to);
        }
    };
    let status = app.subscribe(&root.environment, "subscribeVcsStatus", payload, on);
    if let Some(browser) = browser_mut(app, root) {
        browser.status = status;
    }
}

pub fn connected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let browsers = app.get_mut::<Files>().browsers.iter_mut();
    let mut again = Vec::new();
    for (root, browser) in browsers.filter(|(root, _)| root.environment == *environment) {
        // Nothing asked of the old connection will be answered.
        browser.requests = 0;
        browser.waiting.clear();
        for listing in browser.tree.folders.values_mut() {
            listing.loading = false;
        }
        if browser.panels > 0 {
            again.push(root.clone());
        }
    }
    for root in again {
        follow_status(app, &root);
        refresh(app, tx, &root);
    }
}

/// Reads again after the agent did something that may have changed files.
pub fn work_done(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some((root, _)) = root_of(app, thread) else { return };
    if browser(app, &root).is_none_or(|browser| browser.panels == 0) {
        return;
    }
    let store = app.get::<Store>();
    let Some(detail) = store.detail(thread) else { return };
    let item = detail.items().rev().find(|item| may_have_written(item));
    let checkpoint = detail.checkpoints.last().map(|checkpoint| &*checkpoint.id);
    let branch = store.thread(thread).and_then(|thread| thread.branch.as_deref());
    let work = format!("{:?} {checkpoint:?} {branch:?}", item.map(|item| &*item.id));
    let Some(browser) = browser_mut(app, &root) else { return };
    let last = browser.last_work.replace(work);
    if last.is_some() && last != browser.last_work {
        refresh(app, tx, &root);
    }
}

fn may_have_written(item: &Item) -> bool {
    let wrote = matches!(
        item.body,
        ItemBody::CommandExecution(_)
            | ItemBody::FileChange(_)
            | ItemBody::DynamicTool(_)
            | ItemBody::Subagent(_)
    );
    let ended = matches!(
        item.status,
        Status::Completed | Status::Failed | Status::Cancelled | Status::Interrupted
    );
    wrote && ended
}
