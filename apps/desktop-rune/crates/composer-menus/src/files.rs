//! Files and folders of the thread's workspace, found by the server.

use serde::Deserialize;
use serde_json::json;
use t3_core::{App, ThreadRef};

use crate::fold::fold;
use crate::state::{Menus, rebuild};

const LIMIT: usize = 80;
const LONGEST_QUERY: usize = 256;

#[derive(Clone, Debug, Deserialize)]
pub struct Entry {
    pub path: String,
    pub kind: String,
}

impl Entry {
    pub fn is_directory(&self) -> bool {
        self.kind == "directory"
    }
}

/// One search runs at a time and only the latest query waits, so fast typing never queues.
#[derive(Default)]
pub struct Files {
    wanted: Option<Search>,
    running: bool,
    /// The list was opened again: what is here shows, but is asked for anew.
    stale: bool,
    found: Option<(Search, Vec<Entry>)>,
}

#[derive(Clone, Debug, PartialEq)]
struct Search {
    cwd: String,
    query: String,
}

impl Files {
    /// The connection was lost, and with it the answer.
    pub fn lost(&mut self) {
        self.running = false;
    }

    /// Whether the answer to the latest query is still on its way.
    pub fn is_pending(&self) -> bool {
        let answered = self.found.as_ref().map(|(search, _)| search);
        self.wanted.is_some() && (self.stale || self.wanted.as_ref() != answered)
    }

    /// What was found. Until the answer comes, the last one's entries that still fit, so the
    /// list does not empty and fill at every key.
    pub fn entries(&self) -> Vec<&Entry> {
        let (Some(wanted), Some((searched, entries))) = (&self.wanted, &self.found) else {
            return Vec::new();
        };
        if wanted.cwd != searched.cwd {
            return Vec::new();
        }
        let settled = wanted == searched;
        let query = fold(&wanted.query);
        entries.iter().filter(|entry| settled || fold(&entry.path).contains(&query)).collect()
    }
}

/// Searches `cwd`. `opened` when the list was closed before.
pub fn search(app: &mut App, thread: &ThreadRef, cwd: Option<String>, query: &str, opened: bool) {
    let query: String = query.trim().chars().take(LONGEST_QUERY).collect();
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    menu.files.wanted = cwd.map(|cwd| Search { cwd, query });
    menu.files.stale |= opened;
    send(app, thread);
}

fn send(app: &mut App, thread: &ThreadRef) {
    let connected = app.environments.contains_key(&thread.environment);
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    if menu.files.running || !menu.files.is_pending() || !connected {
        return;
    }
    let Some(search) = menu.files.wanted.clone() else { return };
    menu.files.running = true;
    let payload = json!({ "cwd": search.cwd, "query": search.query, "limit": LIMIT });
    let thread = thread.clone();
    let environment = thread.environment.clone();
    app.call(&environment, "projects.searchEntries", payload, move |app, _, reply| {
        let entries = reply.map(|reply| crate::links::list(reply, "entries")).unwrap_or_default();
        answered(app, &thread, search, entries);
    });
}

fn answered(app: &mut App, thread: &ThreadRef, search: Search, entries: Vec<Entry>) {
    let Some(menu) = app.get_mut::<Menus>().find(thread) else { return };
    menu.files.running = false;
    menu.files.stale = false;
    // An answer to an older query is still closer than the one before it.
    menu.files.found = Some((search, entries));
    rebuild(app, thread);
    send(app, thread);
}
