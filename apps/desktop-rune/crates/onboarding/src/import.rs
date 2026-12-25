//! Finds the folders the person's agents worked in and imports them as projects with their threads.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use rune::Tx;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::{now_ms, parse_time, server, t, tr, ui_state};
use t3_store::{Id, NewProject, Store, create_project};

use crate::agents;
use crate::setup::reason;
use crate::welcome::{self, Welcome};

const RECENT_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const RECENT_THREADS: u64 = 3;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub path: String,
    pub title: String,
    pub project_id: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub thread_count: u64,
    pub last_active_at: Option<String>,
    /// `Some(None)` is a folder without git; `None` comes from servers too old to look.
    #[serde(default, deserialize_with = "present")]
    pub git: Option<Option<Git>>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Git {
    pub remote_key: Option<String>,
    pub repository: Option<String>,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Scan {
    pub candidates: Vec<Candidate>,
    #[serde(default)]
    pub truncated: bool,
}

/// What the person picked. Kept between launches, so an import a quit cut short can resume.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Selection {
    known_keys: Vec<String>,
    keys: Vec<String>,
    opted_out: bool,
}

pub struct Import {
    /// Agent history is read only after the person asks.
    pub asked: bool,
    pub scan: Option<Scan>,
    pub scanning: bool,
    pub scan_error: Option<String>,
    selection: Option<Selection>,
    pub include_usage: bool,
    /// Settings opened the page to import projects.
    pub review: bool,
    pub reviewing: bool,
    pub closed_groups: HashSet<String>,
    pub other_open: bool,
    /// From Start until the landing.
    pub busy: bool,
    pub importing: bool,
    /// Counts runs, so a reply from one the page left behind is dropped.
    run: u32,
    left: VecDeque<Candidate>,
    order: Vec<String>,
    skipped: u64,
    /// By folder and kept between tries, so trying again skips what is done but still counts it.
    imported: HashMap<String, u64>,
    done: HashSet<String>,
    projects: HashMap<String, Id>,
}

impl Default for Import {
    fn default() -> Self {
        Self {
            asked: false,
            scan: None,
            scanning: false,
            scan_error: None,
            selection: None,
            include_usage: true,
            review: false,
            reviewing: false,
            closed_groups: HashSet::new(),
            other_open: false,
            busy: false,
            importing: false,
            run: 0,
            left: VecDeque::new(),
            order: Vec::new(),
            skipped: 0,
            imported: HashMap::new(),
            done: HashSet::new(),
            projects: HashMap::new(),
        }
    }
}

fn selection_key(environment: &str) -> String {
    format!("t3code:welcome-import-selection:{environment}")
}

impl Import {
    pub fn open(app: &App, environment: &str, review: bool) -> Self {
        let selection: Option<Selection> = ui_state::get(app, &selection_key(environment));
        let asked = selection.is_some() || review;
        Self { asked, selection, review, reviewing: review, ..Self::default() }
    }

    pub fn candidates(&self) -> &[Candidate] {
        self.scan.as_ref().map_or(&[], |scan| &scan.candidates)
    }
}

/// The names of the agents whose history can be read here: "Claude Code, Codex, and Pi".
pub fn sources_label(app: &App, environment: &str) -> Option<String> {
    let on = |driver: &str| {
        let providers = server::providers(app, environment);
        providers.iter().any(|provider| provider.enabled && provider.driver == driver)
    };
    let names: Vec<&str> = agents::IMPORT_SOURCES
        .iter()
        .filter(|(driver, _)| on(driver))
        .map(|(_, name)| *name)
        .collect();
    Some(match names.as_slice() {
        [] => return None,
        [one] => (*one).to_owned(),
        [one, two] => format!("{one} and {two}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    })
}

/// Reads the agents' history if the person asked for it.
pub fn scan(app: &mut App) {
    let welcome = app.get_mut::<Welcome>();
    let Some(home) = welcome.environment.clone() else { return };
    let (asked, scanning) = (welcome.import.asked, welcome.import.scanning);
    if !asked || scanning || !app.environments.contains_key(&home) {
        return;
    }
    let import = &mut app.get_mut::<Welcome>().import;
    import.scanning = true;
    app.call(&home.clone(), "agentSessions.scan", json!({}), move |app, tx, result| {
        if app.get::<Welcome>().environment.as_ref() != Some(&home) {
            return;
        }
        let scan = result.and_then(|value| {
            serde_json::from_value::<Scan>(value.clone()).map_err(|_| RpcError::Defect(value))
        });
        // An interrupted scan starts again with the connection.
        let failure = scan.as_ref().err().filter(|error| !matches!(error, RpcError::Interrupted));
        let failure = failure.map(|error| reason(app, error, "Try again."));
        let import = &mut app.get_mut::<Welcome>().import;
        import.scanning = false;
        import.scan_error = failure;
        if let Ok(scan) = scan {
            import.scan = Some(scan);
        }
        tx.animated();
    });
}

/// The person asked to find their projects, and maybe to show usage from the same agents.
pub fn find(app: &mut App, tx: &mut Tx) {
    let welcome = app.get_mut::<Welcome>();
    welcome.import.asked = true;
    let usage = welcome.import.include_usage;
    let home = welcome.environment.clone();
    tx.animated();
    scan(app);
    let Some(home) = home.filter(|_| usage) else { return };
    let settings = server::settings(app, &home);
    let readable = server::providers(app, &home)
        .iter()
        .filter(|provider| provider.enabled && agents::is_import_source(&provider.driver));
    let accounts: Vec<_> = readable
        .filter_map(|provider| {
            let saved = settings.provider_instances.get(&provider.instance_id).cloned();
            let mut instance = saved.unwrap_or_else(|| server::ProviderInstance {
                driver: provider.driver.clone(),
                ..Default::default()
            });
            if instance.rest.contains_key("usageAccess") {
                return None;
            }
            instance.rest.insert("usageAccess".into(), "allowed".into());
            Some((provider.instance_id.clone(), instance))
        })
        .collect();
    for (id, instance) in accounts {
        server::set_provider_instance(app, tx, &home, &id, Some(&instance));
    }
}

/// One folder under the rules the server compares folders by.
pub fn same_path(path: &str) -> String {
    let path = path.trim();
    let bytes = path.as_bytes();
    let drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    let trimmed = path.trim_end_matches(['/', '\\']);
    let trimmed = if trimmed.is_empty() { path } else { trimmed };
    if drive || path.starts_with("\\\\") {
        trimmed.replace('/', "\\").to_lowercase()
    } else {
        trimmed.to_owned()
    }
}

/// Which folders are not projects yet. The scan can be older than the project list.
fn is_new<'a>(app: &'a App, environment: &'a str) -> impl Fn(&Candidate) -> bool + 'a {
    let projects = app.get::<Store>().projects().filter(move |(home, _)| &***home == environment);
    let roots: HashSet<String> = projects.map(|(_, it)| same_path(&it.workspace_root)).collect();
    move |candidate| candidate.project_id.is_none() && !roots.contains(&same_path(&candidate.path))
}

fn existing_project(app: &App, environment: &str, candidate: &Candidate) -> Option<Id> {
    let path = same_path(&candidate.path);
    let mut projects = app.get::<Store>().projects();
    candidate.project_id.as_deref().map(Id::from).or_else(|| {
        let found = projects.find(|(home, project)| {
            &***home == environment && same_path(&project.workspace_root) == path
        });
        found.map(|(_, project)| project.id.clone())
    })
}

fn is_recent(candidate: &Candidate, now: i64) -> bool {
    let active = candidate.last_active_at.as_deref().and_then(parse_time);
    candidate.git != Some(None)
        && candidate.thread_count >= RECENT_THREADS
        && active.is_some_and(|at| at >= now - RECENT_MS && at <= now)
}

/// The list and what is checked in it.
pub struct Picks {
    pub selected: HashSet<String>,
    pub new: usize,
    /// What checking the box picks: recent new projects, else any new ones, else all of them.
    pub defaults: Vec<String>,
}

pub fn picks(app: &App) -> Picks {
    let welcome = app.get::<Welcome>();
    let environment = welcome.environment.as_deref().unwrap_or_default();
    pick(&welcome.import, is_new(app, environment), now_ms())
}

fn pick(import: &Import, is_new: impl Fn(&Candidate) -> bool, now: i64) -> Picks {
    let all = import.candidates();
    let fresh: Vec<&Candidate> = all.iter().filter(|candidate| is_new(candidate)).collect();
    let recent: Vec<&Candidate> =
        fresh.iter().copied().filter(|candidate| is_recent(candidate, now)).collect();
    let checked = |candidate: &Candidate| {
        let usual = recent.iter().any(|it| it.path == candidate.path);
        import.selection.as_ref().map_or(usual, |saved| {
            let known = saved.known_keys.contains(&candidate.path);
            !saved.opted_out && if known { saved.keys.contains(&candidate.path) } else { usual }
        })
    };
    let selected: HashSet<String> =
        all.iter().filter(|it| checked(it)).map(|it| it.path.clone()).collect();
    let paths = |list: &[&Candidate]| list.iter().map(|it| it.path.clone()).collect();
    let defaults = match (recent.is_empty(), fresh.is_empty()) {
        (false, _) => paths(&recent),
        (true, false) => paths(&fresh),
        (true, true) => all.iter().map(|it| it.path.clone()).collect(),
    };
    let new = fresh.iter().filter(|it| selected.contains(&it.path)).count();
    Picks { selected, new, defaults }
}

pub fn select(app: &mut App, paths: impl IntoIterator<Item = String>, opted_out: bool) {
    let keys = paths.into_iter().collect();
    let welcome = app.get_mut::<Welcome>();
    let known_keys = welcome.import.candidates().iter().map(|it| it.path.clone()).collect();
    let selection = Selection { known_keys, keys, opted_out };
    let home = welcome.environment.clone();
    welcome.import.selection = Some(selection.clone());
    if let Some(home) = home {
        ui_state::set(app, &selection_key(&home), &selection);
    }
}

/// Checks or unchecks some of the list.
pub fn toggle(app: &mut App, paths: &[String], on: bool) {
    let mut selected = picks(app).selected;
    for path in paths {
        if on {
            selected.insert(path.clone());
        } else {
            selected.remove(path);
        }
    }
    select(app, selected, false);
}

pub fn forget_selection(app: &mut App, environment: &str) {
    app.get_mut::<Welcome>().import.selection = None;
    ui_state::remove(app, &selection_key(environment));
}

pub struct Group {
    pub key: String,
    pub label: String,
    pub candidates: Vec<Candidate>,
    pub threads: u64,
    pub last_active_at: Option<String>,
}

/// Folders by repository, latest first, and then the ones without git.
pub fn group(candidates: &[Candidate]) -> (Vec<Group>, Vec<Candidate>) {
    let mut groups: Vec<Group> = Vec::new();
    let mut other = Vec::new();
    for candidate in candidates {
        let git = match &candidate.git {
            Some(None) => {
                other.push(candidate.clone());
                continue;
            }
            Some(Some(git)) => Some(git),
            None => None,
        };
        let key = match git.and_then(|git| git.remote_key.as_ref()) {
            Some(remote) => format!("remote:{remote}"),
            None => format!("path:{}", candidate.path),
        };
        if let Some(group) = groups.iter_mut().find(|group| group.key == key) {
            group.threads += candidate.thread_count;
            group.last_active_at =
                group.last_active_at.take().max(candidate.last_active_at.clone());
            group.candidates.push(candidate.clone());
            continue;
        }
        let repository = git.and_then(|git| git.repository.clone());
        groups.push(Group {
            key,
            label: repository.unwrap_or_else(|| candidate.title.clone()),
            candidates: vec![candidate.clone()],
            threads: candidate.thread_count,
            last_active_at: candidate.last_active_at.clone(),
        });
    }
    groups.sort_by(|a, b| {
        let latest = b.last_active_at.cmp(&a.last_active_at);
        latest.then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
    });
    (groups, other)
}

/// A path as the folder's parent and its name, so the name stays when there is no room.
pub fn split_path(path: &str) -> (&str, &str) {
    let trimmed = path.trim_end_matches(['/', '\\']);
    let drive_root = trimmed.len() == 2 && trimmed.ends_with(':') && trimmed.len() < path.len();
    let share = path.strip_prefix("\\\\").or_else(|| path.strip_prefix("//"));
    let share_root = share
        .is_some_and(|rest| rest.trim_end_matches(['/', '\\']).split(['/', '\\']).count() <= 2);
    if trimmed.is_empty() || drive_root || share_root {
        return ("", path);
    }
    match trimmed.rfind(['/', '\\']) {
        Some(at) => trimmed.split_at(at + 1),
        None => ("", trimmed),
    }
}

/// Imports what is checked, one project at a time, then finishes. With the list hidden it only
/// finishes.
pub fn start(app: &mut App, tx: &mut Tx, visible: bool) {
    let selected = if visible { picks(app).selected } else { HashSet::new() };
    let welcome = app.get_mut::<Welcome>();
    let import = &mut welcome.import;
    let picked: VecDeque<Candidate> =
        import.candidates().iter().filter(|it| selected.contains(&it.path)).cloned().collect();
    import.busy = true;
    import.run += 1;
    import.skipped = 0;
    import.importing = !picked.is_empty();
    import.order = picked.iter().map(|it| it.path.clone()).collect();
    let run = import.run;
    tx.animated();
    if picked.is_empty() {
        welcome::finish(app, tx, None, None, 0);
        return;
    }
    import.left = picked;
    // Stored now, so after a restart in the middle these stay checked even once they exist.
    select(app, selected, false);
    next(app, tx, run);
}

fn next(app: &mut App, tx: &mut Tx, run: u32) {
    let welcome = app.get_mut::<Welcome>();
    let Some(home) = welcome.environment.clone() else { return };
    let import = &mut welcome.import;
    if import.run != run {
        return;
    }
    let candidate = loop {
        match import.left.pop_front() {
            None => return ended(app, tx),
            Some(candidate) if import.done.contains(&candidate.path) => {}
            Some(candidate) => break candidate,
        }
    };
    if let Some(project) = existing_project(app, &home, &candidate) {
        return import_threads(app, home, candidate, project, run);
    }
    let new = NewProject {
        title: candidate.title.clone(),
        workspace_root: candidate.path.clone(),
        ..NewProject::default()
    };
    let created = Rc::new(OnceCell::new());
    let (owner, answer) = (home.clone(), Rc::clone(&created));
    let id = create_project(app, tx, &home, new, move |app, tx, result| {
        match answer.get().filter(|_| result.is_ok()) {
            Some(project) => import_threads(app, owner, candidate, Id::clone(project), run),
            None => next(app, tx, run),
        }
    });
    let _ = created.set(id);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Imported {
    imported_count: u64,
    skipped_count: u64,
}

fn import_threads(app: &App, home: EnvironmentId, from: Candidate, project: Id, run: u32) {
    let payload = json!({"projectId": project, "expectedWorkspaceRoot": from.path});
    app.call(&home, "agentSessions.import", payload, move |app, tx, result| {
        let import = &mut app.get_mut::<Welcome>().import;
        if import.run != run {
            return;
        }
        let counts = result.ok().and_then(|it| serde_json::from_value::<Imported>(it).ok());
        if let Some(counts) = counts {
            *import.imported.entry(from.path.clone()).or_default() += counts.imported_count;
            import.skipped += counts.skipped_count;
            import.projects.insert(from.path.clone(), project);
            if counts.skipped_count == 0 {
                import.done.insert(from.path);
            }
        }
        next(app, tx, run);
    });
}

fn ended(app: &mut App, tx: &mut Tx) {
    let import = &app.get::<Welcome>().import;
    let threads = |path: &String| import.imported.get(path).copied().unwrap_or(0);
    let imported: u64 = import.order.iter().map(threads).sum();
    let all_done = import.order.iter().all(|path| import.done.contains(path));
    // Land in the first project that brought history, else the first one that worked.
    let landing = import
        .order
        .iter()
        .find(|path| threads(path) > 0)
        .or_else(|| import.order.iter().find(|path| import.done.contains(*path)))
        .and_then(|path| import.projects.get(path).cloned());
    let skipped = import.skipped;
    let warning = (!all_done).then(|| warning(app, imported, skipped));
    welcome::finish(app, tx, landing, warning, imported);
}

fn warning(app: &App, imported: u64, skipped: u64) -> String {
    let count = |source: &str, number: u64| {
        t(app, source, &[("count", i64::try_from(number).unwrap_or(i64::MAX).into())])
    };
    let failed = "{count, plural, one {{count} thread could not be imported.} other {{count} threads could not be imported.}}";
    match (imported, skipped) {
        (0, 0) => t(app, "Could not import thread history.", &[]),
        (0, _) => count(failed, skipped),
        (_, 0) => count(
            "{count, plural, one {Imported {count} thread. Some thread history could not be imported.} other {Imported {count} threads. Some thread history could not be imported.}}",
            imported,
        ),
        _ => {
            let done = count(
                "{count, plural, one {Imported {count} thread.} other {Imported {count} threads.}}",
                imported,
            );
            format!("{done} {}", count(failed, skipped))
        }
    }
}

/// How long ago a folder was last worked in, in as few letters as possible.
pub fn age(app: &App, last_active_at: Option<&str>) -> String {
    let at = last_active_at.and_then(parse_time);
    at.map_or_else(String::new, |at| tr(app).ago_short(at, now_ms()))
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn candidate(path: &str, git: Value, threads: u64, at: &str) -> Candidate {
        let mut value = json!({
            "path": path, "title": path, "sources": ["codex"], "threadCount": threads,
            "lastActiveAt": at, "alreadyImported": false,
        });
        if git != json!("missing") {
            value["git"] = git;
        }
        serde_json::from_value(value).expect("a candidate")
    }

    fn repository(name: &str) -> Value {
        json!({"remoteKey": format!("github.com/{name}"), "repository": name})
    }

    const NOW: &str = "2026-06-30T12:00:00.000Z";

    fn list() -> Vec<Candidate> {
        vec![
            candidate("/w/app", repository("me/app"), 5, "2026-06-29T10:00:00.000Z"),
            candidate("/w/app-2", repository("me/app"), 1, "2026-06-30T10:00:00.000Z"),
            candidate("/w/old", repository("me/old"), 9, "2025-01-01T10:00:00.000Z"),
            candidate("/w/notes", Value::Null, 9, "2026-06-30T10:00:00.000Z"),
            candidate("/w/plain", json!("missing"), 3, "2026-06-28T10:00:00.000Z"),
        ]
    }

    #[test]
    fn worktrees_of_one_repository_share_a_group() {
        let (groups, other) = group(&list());
        let labels: Vec<_> = groups.iter().map(|it| (it.label.as_str(), it.threads)).collect();
        assert_eq!(labels, [("me/app", 6), ("/w/plain", 3), ("me/old", 9)]);
        assert_eq!(groups[0].last_active_at.as_deref(), Some("2026-06-30T10:00:00.000Z"));
        assert_eq!(other.len(), 1);
    }

    #[test]
    fn recent_repositories_start_checked_and_a_saved_choice_wins() {
        let now = parse_time(NOW).expect("a time");
        let scan = Some(Scan { candidates: list(), truncated: false });
        let mut import = Import { scan, ..Import::default() };
        let picked = |import: &Import, new: fn(&Candidate) -> bool| {
            let picks = pick(import, new, now);
            let mut selected: Vec<_> = picks.selected.into_iter().collect();
            selected.sort();
            (selected, picks.new)
        };
        assert_eq!(picked(&import, |_| true), (vec!["/w/app".into(), "/w/plain".into()], 2));
        assert_eq!(picked(&import, |it| it.path != "/w/app"), (vec!["/w/plain".into()], 1));

        import.selection = Some(Selection {
            known_keys: vec!["/w/app".into(), "/w/old".into()],
            keys: vec!["/w/old".into()],
            opted_out: false,
        });
        assert_eq!(picked(&import, |_| true), (vec!["/w/old".into(), "/w/plain".into()], 2));
        import.selection = Some(Selection { opted_out: true, ..Selection::default() });
        assert_eq!(picked(&import, |_| true), (Vec::new(), 0));
    }

    #[test]
    fn paths_keep_their_name() {
        assert_eq!(split_path("/home/me/app/"), ("/home/me/", "app"));
        assert_eq!(split_path("C:\\work\\app"), ("C:\\work\\", "app"));
        for whole in ["/", "C:\\", "\\\\host\\share\\", "app"] {
            assert_eq!(split_path(whole), ("", whole));
        }
        assert_eq!(same_path("C:/Work/App/"), same_path("c:\\work\\app"));
        assert_ne!(same_path("/Work"), same_path("/work"));
    }
}
