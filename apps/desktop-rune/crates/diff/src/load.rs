//! Reads changes from the server. Lists come first and each file's lines follow when they are
//! about to be seen. Patches are parsed away from the UI thread.

use std::collections::HashSet;
use std::sync::Arc;
use std::thread;

use rune::Tx;
use rune_kit::diff::{FileDiff, FileStatus, Side, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::server;
use t3_store::Store;
use t3_ui::Toast;

use crate::model::{Diffs, Ends, Entry, Panel, Patch, Phase, layout};
use crate::scope::{self, Query, Repository, Target};
use crate::{menus, paths, picture, viewed};

/// Limits the server sets on one read of many files.
const GROUP_FILES: usize = 32;
const GROUP_LINES: usize = 3000;
const READS_AT_ONCE: usize = 4;
const CUT_MARK: &str = "\n\n[truncated]";

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Source {
    kind: String,
    commit_subject: Option<String>,
    base_ref: Option<String>,
    head_ref: Option<String>,
    merge_base: Option<String>,
    diff: String,
    truncated: bool,
    patches_deferred: bool,
    files: Option<Vec<Stat>>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stat {
    path: String,
    previous_path: Option<String>,
    change_type: Option<String>,
    additions: f64,
    deletions: f64,
    fingerprint: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Preview {
    sources: Vec<Source>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TurnDiff {
    diff: String,
    repositories: Vec<RepositoryDiff>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RepositoryDiff {
    relative_path: String,
    diff: String,
}

struct Loaded {
    entries: Vec<Entry>,
    ends: Ends,
    cut: bool,
}

/// Brings back what the person set for this thread before. Does nothing the second time.
pub fn open(app: &mut App, thread: &ThreadRef) {
    if app.get::<Diffs>().panel(thread).is_none() {
        viewed::restore(app, thread);
        menus::restore_base(app, thread);
    }
}

/// Reads again what a lost connection may have missed.
pub fn reconnected(app: &mut App, thread: &ThreadRef) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    for entry in &mut panel.entries {
        if entry.patch == Patch::Loading {
            entry.patch = Patch::Waiting;
        }
    }
    panel.reading = 0;
    repositories(app, thread);
    refresh(app, thread);
}

/// Starts whatever the panel is missing. Safe to call as often as anything changes.
pub fn ensure(app: &mut App, thread: &ThreadRef) {
    let layout = layout(app);
    app.get_mut::<Diffs>().panel_mut(thread).relayout(layout);
    let target = scope::target(app, thread);
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    panel.folds_of = target.scope.clone();
    let same = target.query.as_ref().ok() == panel.asked.as_ref();
    if !same || panel.epoch != Some(target.epoch) {
        start(app, thread, target);
    }
}

pub fn refresh(app: &mut App, thread: &ThreadRef) {
    let target = scope::target(app, thread);
    start(app, thread, target);
}

fn start(app: &mut App, thread: &ThreadRef, target: Target) {
    let connected = app.environments.contains_key(&thread.environment);
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    panel.ticket += 1;
    panel.epoch = Some(target.epoch);
    let query = target.query.ok();
    if panel.asked != query {
        panel.clear();
        panel.asked = query.clone();
    }
    let Some(query) = query else {
        (panel.phase, panel.busy) = (Phase::Idle, false);
        return;
    };
    if !connected {
        // Asked again once the server is back; what is on screen stays.
        (panel.epoch, panel.busy) = (None, false);
        return;
    }
    panel.busy = true;
    if !matches!(panel.phase, Phase::Ready) || panel.entries.is_empty() {
        panel.phase = Phase::Loading;
    }
    let ticket = panel.ticket;
    let (method, payload) = match &query {
        Query::Git { .. } => {
            let mut payload = query.comparison();
            payload["metadataOnly"] = json!(true);
            ("review.getDiffPreview", payload)
        }
        Query::Turns { from, .. } => {
            let mut payload = query.comparison();
            payload["threadId"] = json!(thread.thread);
            if *from == 0 {
                ("orchestration.getFullThreadDiff", payload)
            } else {
                payload["fromTurnCount"] = json!(from);
                ("orchestration.getTurnDiff", payload)
            }
        }
    };
    let thread = thread.clone();
    let environment = thread.environment.clone();
    app.call(&environment, method, payload, move |app, tx, reply| {
        let read = move |value: Value| match query {
            Query::Git { .. } => read_preview(value, query.source_kind()),
            Query::Turns { .. } => read_turns(value),
        };
        off_thread(app, tx, reply, read, move |app, tx, loaded| {
            arrived(app, tx, &thread, ticket, loaded);
        });
    });
}

/// Runs `work` on the reply away from the UI thread, then `then` back on it.
fn off_thread<T: Send + 'static>(
    app: &mut App,
    tx: &mut Tx,
    reply: Result<Value, RpcError>,
    work: impl FnOnce(Value) -> Result<T, String> + Send + 'static,
    then: impl FnOnce(&mut App, &mut Tx, Result<T, String>) + Send + 'static,
) {
    let value = match reply {
        Ok(value) => value,
        Err(error) => return then(app, tx, Err(error.to_string())),
    };
    let Some(handle) = app.handle.clone() else { return };
    thread::spawn(move || {
        let done = work(value);
        handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, done));
    });
}

fn arrived(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    ticket: u64,
    loaded: Result<Loaded, String>,
) {
    let layout = layout(app);
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    if panel.ticket != ticket {
        return;
    }
    panel.busy = false;
    match loaded {
        Ok(loaded) => {
            (panel.ends, panel.cut, panel.phase) = (loaded.ends, loaded.cut, Phase::Ready);
            panel.replace(layout, loaded.entries);
            reveal(app, tx, thread);
            fill(app, thread);
        }
        // An older list is still worth reading when a refresh of it fails.
        Err(reason) if !panel.entries.is_empty() => {
            let title = t3_prefs::t(app, "Could not refresh the diff", &[]);
            t3_ui::toast(app, tx, Toast::error(title).description(reason));
        }
        Err(reason) => panel.phase = Phase::Failed(reason),
    }
}

fn read_preview(value: Value, kind: &str) -> Result<Loaded, String> {
    let preview: Preview = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut sources = preview.sources;
    let at = sources.iter().position(|source| source.kind == kind);
    let Some(source) = at.map(|at| sources.swap_remove(at)) else {
        return Ok(Loaded { entries: Vec::new(), ends: Ends::default(), cut: false });
    };
    let mut entries: Vec<Entry> = Vec::new();
    let mut parsed = if source.diff.is_empty() { Vec::new() } else { parse(&source.diff) };
    match source.files {
        Some(stats) => {
            for stat in stats {
                let counts = (stat.additions as usize, stat.deletions as usize);
                let ready = parsed.iter().position(|file| file.path() == stat.path);
                let mut entry = Entry::listed(
                    stat.path,
                    stat.previous_path,
                    stat.change_type,
                    counts,
                    stat.fingerprint.as_deref(),
                );
                if let Some(ready) = ready.filter(|_| !source.patches_deferred && !source.truncated)
                {
                    entry.take_patch(parsed.swap_remove(ready), false);
                }
                entries.push(entry);
            }
        }
        None => entries.extend(parsed.into_iter().map(Entry::whole)),
    }
    let ends = Ends {
        kind: source.kind,
        base: source.base_ref,
        head: source.head_ref,
        merge_base: source.merge_base,
        subject: source.commit_subject,
    };
    Ok(Loaded { entries, ends, cut: source.truncated })
}

fn read_turns(value: Value) -> Result<Loaded, String> {
    let turns: TurnDiff = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut cut = false;
    let mut read = |patch: &str| {
        let whole = patch.strip_suffix(CUT_MARK);
        cut |= whole.is_some();
        parse(whole.unwrap_or(patch))
    };
    let mut entries: Vec<Entry> = read(&turns.diff).into_iter().map(Entry::whole).collect();
    for repository in &turns.repositories {
        // Each repository names its files from its own root; the list is one tree.
        entries.extend(read(&repository.diff).into_iter().map(|mut file| {
            for path in [&mut file.old_path, &mut file.new_path].into_iter().flatten() {
                *path = paths::join(&repository.relative_path, path);
            }
            let mut entry = Entry::whole(file);
            entry.from_folder = true;
            entry
        }));
    }
    Ok(Loaded { entries, ends: Ends::default(), cut })
}

/// Reads the lines of files that are open and in view, or all of them at once when there are few.
/// Returns whether any read began, which changes what the panel shows.
pub fn fill(app: &mut App, thread: &ThreadRef) -> bool {
    let mut began = false;
    let groups_allowed = server::capability(app, &thread.environment, "reviewFileGroups");
    loop {
        let panel = app.get_mut::<Diffs>().panel_mut(thread);
        let Some(query @ Query::Git { .. }) = panel.asked.clone() else {
            return began;
        };
        if panel.reading >= READS_AT_ONCE {
            return began;
        }
        let small = groups_allowed
            && panel.entries.len() <= GROUP_FILES
            && panel.entries.iter().map(|entry| entry.added + entry.removed).sum::<usize>()
                <= GROUP_LINES;
        let near = files_near(panel);
        let mut wanted = Vec::new();
        for (file, &index) in panel.shown.iter().enumerate() {
            let entry = &panel.entries[index];
            let open = !panel.diff.collapsed(file) && near.contains(&file);
            if entry.patch == Patch::Waiting && (small || open) {
                wanted.push(index);
            }
        }
        let group = group(&panel.entries, &wanted, groups_allowed);
        if group.is_empty() {
            break;
        }
        for &index in &group {
            panel.entries[index].patch = Patch::Loading;
        }
        panel.reading += 1;
        began = true;
        read_group(app, thread, &query, group);
    }
    picture::fill(app, thread) || began
}

/// The files on screen and about a screen either side.
pub fn files_near(panel: &Panel) -> HashSet<usize> {
    let rows = panel.diff.visible_rows();
    let margin = rows.len().max(40);
    let near = rows.start.saturating_sub(margin)..(rows.end + margin).min(panel.diff.row_count());
    near.filter_map(|row| panel.diff.row_meta(row)).map(|row| row.file).collect()
}

/// The first files of `wanted` that fit one read. Renames are compared as pairs, which the server
/// does for one kind of file at a time, so the two never mix.
fn group(entries: &[Entry], wanted: &[usize], allowed: bool) -> Vec<usize> {
    let Some(&first) = wanted.first() else { return Vec::new() };
    if !allowed || entries[first].alone {
        return vec![first];
    }
    let renamed = entries[first].previous.is_some();
    let mut lines = 0;
    let mut group = Vec::new();
    let alike =
        |index: &&usize| entries[**index].previous.is_some() == renamed && !entries[**index].alone;
    for &index in wanted.iter().filter(alike) {
        lines += entries[index].added + entries[index].removed;
        if group.len() == GROUP_FILES || (!group.is_empty() && lines > GROUP_LINES) {
            break;
        }
        group.push(index);
    }
    group
}

/// What a read of one or more files brought: each path with its lines, or why it has none.
type Patches = Vec<(String, Result<(FileDiff, bool), String>)>;

fn read_group(app: &mut App, thread: &ThreadRef, query: &Query, group: Vec<usize>) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let ticket = panel.ticket;
    let mut payload = query.comparison();
    if let Some(base) = &panel.ends.merge_base {
        payload["mergeBase"] = json!(base);
    }
    let mut files: Vec<Value> = Vec::new();
    let mut names = Vec::new();
    for index in group {
        let entry = &panel.entries[index];
        let mut file = json!({
            "path": entry.path,
            "previousPath": entry.previous,
            "sourceKind": query.source_kind(),
        });
        if let Some(change) = &entry.change {
            file["changeType"] = json!(change);
        }
        files.push(file);
        names.push(entry.path.clone());
    }
    let alone = files.len() == 1;
    if alone {
        payload["file"] = files.remove(0);
    } else {
        payload["files"] = json!(files);
    }
    let environment = thread.environment.clone();
    let thread = thread.clone();
    app.call(&environment, "review.getDiffPreview", payload, move |app, tx, reply| {
        let listed = names.clone();
        off_thread(
            app,
            tx,
            reply,
            move |value| read_patches(value, &listed),
            move |app, _, got| {
                let layout = layout(app);
                let panel = app.get_mut::<Diffs>().panel_mut(&thread);
                panel.reading = panel.reading.saturating_sub(1);
                if panel.ticket == ticket {
                    let patches = got.unwrap_or_else(|reason| {
                        names.into_iter().map(|name| (name, Err(reason.clone()))).collect()
                    });
                    panel.rebuild(layout, |entries| install(entries, patches, alone));
                } else {
                    // A newer list replaced this one; its files ask for themselves.
                    for entry in &mut panel.entries {
                        if entry.patch == Patch::Loading {
                            entry.patch = Patch::Waiting;
                        }
                    }
                }
                fill(app, &thread);
            },
        );
    });
}

fn install(entries: &mut [Entry], patches: Patches, alone: bool) {
    for (path, patch) in patches {
        let Some(entry) = entries.iter_mut().find(|entry| entry.path == path) else { continue };
        match patch {
            Ok((file, cut)) => entry.take_patch(file, cut),
            Err(reason) if alone => entry.patch = Patch::Failed(reason),
            // One bad file fails a whole group, so each gets a read of its own.
            Err(_) => {
                entry.patch = Patch::Waiting;
                entry.alone = true;
            }
        }
    }
}

fn read_patches(value: Value, names: &[String]) -> Result<Patches, String> {
    let preview: Preview = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let mut found: Patches = Vec::new();
    for source in &preview.sources {
        for file in parse(&source.diff) {
            found.push((file.path().to_owned(), Ok((file, source.truncated))));
        }
    }
    for name in names {
        if !found.iter().any(|(path, _)| path == name) {
            found.push((name.clone(), Err(String::new())));
        }
    }
    Ok(found)
}

pub fn retry(app: &mut App, thread: &ThreadRef, file: usize) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    if let Some(&entry) = panel.shown.get(file) {
        panel.entries[entry].patch = Patch::Waiting;
    }
    fill(app, thread);
}

/// Reads a file's whole text, to open the unchanged lines around its changes.
pub fn read_text(app: &mut App, tx: &mut Tx, thread: &ThreadRef, file: usize) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let ticket = panel.ticket;
    let Some(entry) = panel.entry(file) else { return };
    let path = entry.path.clone();
    let old = entry.previous.clone().unwrap_or_else(|| path.clone());
    let change = entry.change.clone().unwrap_or_else(|| {
        match entry.status {
            FileStatus::Added => "new",
            FileStatus::Deleted => "deleted",
            FileStatus::Renamed | FileStatus::Copied => "rename-changed",
            _ => "change",
        }
        .to_owned()
    });
    let Some(Query::Git { cwd, .. }) = &panel.asked else {
        panel.diff.fail_file_text(file);
        let title = t3_prefs::t(app, "Diff file contents are unavailable for this selection.", &[]);
        return t3_ui::toast(app, tx, Toast::error(title));
    };
    let payload = json!({
        "cwd": cwd, "sourceKind": panel.ends.kind, "changeType": change,
        "baseRef": panel.ends.base, "headRef": panel.ends.head, "oldPath": old, "newPath": path,
    });
    let environment = thread.environment.clone();
    let thread = thread.clone();
    app.call(&environment, "review.getDiffFileContents", payload, move |app, tx, reply| {
        let text = reply.map_err(|error| error.to_string()).and_then(|value| {
            let text = value.get("newContents").and_then(Value::as_str);
            text.map(Arc::<str>::from).ok_or_else(|| "The server sent no text.".to_owned())
        });
        let panel = app.get_mut::<Diffs>().panel_mut(&thread);
        let Some(file) = panel.file_of(&path).filter(|_| panel.ticket == ticket) else { return };
        let problem = match text {
            Ok(text) if fits(&panel.diff.files()[file], &text) => {
                panel.attach(file, text);
                return crate::head::spring_under(tx, crate::file::head_key(file));
            }
            Ok(_) => "This file changed since the diff was loaded. Refresh the diff to expand it.",
            Err(_) => "Diff file contents are unavailable for this selection.",
        };
        panel.diff.fail_file_text(file);
        let title = t3_prefs::t(app, problem, &[]);
        t3_ui::toast(app, tx, Toast::error(title));
    });
}

/// Whether the hunks still describe this text. Opening lines of a newer one would show nonsense.
fn fits(file: &FileDiff, text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let shown = file.hunks.iter().flat_map(|hunk| &hunk.lines);
    shown.filter_map(|line| Some((line.number(Side::New)?, &line.text))).all(|(number, text)| {
        lines.get(number as usize - 1).is_some_and(|line| line.trim_end() == text.trim_end())
    })
}

/// Opens the file the panel was sent to and brings it to the top.
pub fn reveal(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let layout = layout(app);
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let Some(path) = panel.reveal.clone() else { return };
    if panel.file_of(&path).is_none() && panel.entries.iter().any(|entry| entry.path == path) {
        panel.rebuild(layout, |_| {});
    }
    if let Some(file) = panel.file_of(&path) {
        panel.set_folded(file, false);
        panel.diff.scroll_to_file(file, tx);
        panel.reveal = None;
    }
    fill(app, thread);
}

/// The other repositories whose changes a thread can show: the ones it changed first, then the
/// rest of its worktrees, or of the project's folders when it works in place.
pub fn repositories(app: &mut App, thread: &ThreadRef) {
    let store = app.get::<Store>();
    let changed = store.detail(thread).map(scope::changed_repositories).unwrap_or_default();
    let row = store.thread(thread);
    let project = row.and_then(|row| store.project(&thread.environment, &row.project_id));
    let tracks = project.is_some_and(|project| !project.tracked_folders.is_empty());
    let request = row.filter(|_| tracks).map(|row| match &row.worktree_path {
        Some(path) => ("workspace.taskFolder", json!({ "worktreePath": path })),
        None => ("workspace.listFolders", json!({ "projectId": row.project_id })),
    });
    let folder = scope::thread_folder(app, thread);
    app.get_mut::<Diffs>().panel_mut(thread).repositories = changed.clone();
    let Some((method, payload)) = request else { return };
    let thread = thread.clone();
    let environment = thread.environment.clone();
    app.call(&environment, method, payload, move |app, _, reply| {
        let Ok(value) = reply else { return };
        let mut all = reached(&value, folder.as_deref());
        for repository in changed.into_iter().rev() {
            // A checkpoint keeps the folder it was taken in, which a moved thread has left.
            let at = all.iter().position(|reached| reached.path == repository.path);
            let current = at.map_or(repository, |at| all.remove(at));
            all.insert(0, current);
        }
        app.get_mut::<Diffs>().panel_mut(&thread).repositories = all;
    });
}

fn reached(value: &Value, thread_folder: Option<&str>) -> Vec<Repository> {
    let text = |value: &Value, key: &str| Some(value.get(key)?.as_str()?.to_owned());
    if let Some(list) = value.pointer("/taskFolder/repositories").and_then(Value::as_array) {
        let read = |item: &Value| {
            Some(Repository {
                path: text(item, "repositoryPath")?,
                name: text(item, "name")?,
                cwd: text(item, "worktreePath")?,
            })
        };
        return list.iter().filter_map(read).collect();
    }
    let folders = value.get("folders").and_then(Value::as_array);
    let read = |item: &Value| {
        let path = text(item, "path")?;
        let git = text(item, "state")? == "git" && Some(path.as_str()) != thread_folder;
        if !git {
            return None;
        }
        Some(Repository { name: text(item, "name")?, cwd: path.clone(), path })
    };
    folders.into_iter().flatten().filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_takes_files_of_one_kind_up_to_the_server_limits() {
        let entry = |lines: usize, previous: Option<&str>| {
            Entry::listed("a".into(), previous.map(Into::into), None, (lines, 0), None)
        };
        let files = [entry(2000, None), entry(5, Some("b")), entry(900, None), entry(200, None)];
        assert_eq!(group(&files, &[0, 1, 2, 3], true), [0, 2]);
        assert_eq!(group(&files, &[1, 2, 3], true), [1]);
        assert_eq!(group(&files, &[0, 2], false), [0]);
        let huge = [entry(9000, None), entry(1, None)];
        assert_eq!(group(&huge, &[0, 1], true), [0]);
    }

    #[test]
    fn repository_files_are_named_from_the_thread_folder() {
        let patch = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n";
        let reply = json!({
            "diff": format!("{patch}\n\n[truncated]"),
            "repositories": [{ "relativePath": "libs/ui", "diff": patch }],
        });
        let loaded = read_turns(reply).unwrap();
        let paths: Vec<_> = loaded.entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(paths, ["x", "libs/ui/x"]);
        assert!(loaded.cut);
    }
}
