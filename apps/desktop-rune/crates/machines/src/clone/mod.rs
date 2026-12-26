//! "Add to another machine": clones a thread's project where it is missing, brings the files git
//! leaves out, and then moves the thread there.

mod view;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Id, Project, Store, Timestamp, new_id};
use t3_ui::{Toast, close, open, toast};

pub use self::view::dialog;
use crate::{handoff, remote};

const DIALOG: &str = "machines-clone";
/// The most a server reads of one file. A larger one would arrive cut off.
const FILE_LIMIT: u64 = 1024 * 1024;
const FILES_LIMIT: usize = 200;
const REST: Duration = Duration::from_millis(120);

/// Clones by the number of their opening. One goes on when its dialog is dismissed.
#[derive(Default)]
pub struct Clones {
    opened: u64,
    shown: Option<u64>,
    all: BTreeMap<u64, Cloning>,
    /// What is typed in the dialog on screen.
    folder: TextEdit,
    query: TextEdit,
}

struct Cloning {
    thread: ThreadRef,
    project: Arc<Project>,
    to: EnvironmentId,
    machine: String,
    /// Over SSH and over HTTPS, or the one address there is.
    addresses: Vec<String>,
    address: usize,
    /// Where the clone goes, once it is asked for.
    folder: String,
    lists_files: bool,
    searches_files: bool,
    /// Both servers carry exact bytes. Otherwise only text files copy.
    exact: bool,
    /// None until the server has looked.
    files: Option<Result<Listing, String>>,
    /// None until the first list has come.
    picked: Option<BTreeMap<String, u64>>,
    /// The other machine's clones, as it last told.
    clones: Vec<Value>,
    _follow: Option<Subscription>,
    busy: bool,
    error: Option<String>,
    copies: Vec<Copy>,
    started: Option<Started>,
    /// Files still being written, and those that could not be copied.
    left: usize,
    lost: Vec<String>,
}

impl Cloning {
    /// Starting before the files are listed would leave out the env files without a word.
    fn waits(&self) -> bool {
        self.lists_files && self.files.is_none() && self.picked.is_none()
    }

    fn below(&self) -> String {
        let identity = self.project.repository_identity.as_ref();
        let root = identity.and_then(|it| it.root_path.as_deref());
        remote::below(root, &self.project.workspace_root)
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listing {
    files: Vec<File>,
    truncated: bool,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    path: String,
    byte_length: u64,
}

/// A file on its way, read before the clone starts so it is as it was when asked for.
struct Copy {
    path: String,
    contents: Result<String, String>,
}

struct Started {
    project: Id,
    cwd: String,
    /// When an earlier clone of the same project began, which this one is not.
    earlier: Option<Value>,
    seen: bool,
}

fn clones(app: &mut App) -> &mut Clones {
    app.get_mut::<Clones>()
}

fn cloning(app: &mut App, id: u64) -> Option<&mut Cloning> {
    clones(app).all.get_mut(&id)
}

/// The form on screen, while it can still be changed.
fn form(app: &mut App) -> Option<&mut Cloning> {
    let id = clones(app).shown?;
    cloning(app, id).filter(|it| !it.busy)
}

/// The address to clone a project from.
fn address(project: &Project) -> Option<String> {
    let identity = project.repository_identity.as_ref()?;
    let origin = identity.origin.as_ref().and_then(|it| it["remoteUrl"].as_str());
    let url = origin.or_else(|| identity.locator["remoteUrl"].as_str())?;
    Some(remote::without_login(url)).filter(|url| !url.is_empty())
}

fn project_of<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Arc<Project>> {
    let store = app.get::<Store>();
    store.project(&thread.environment, &store.thread(thread)?.project_id)
}

/// Whether a thread's project can be cloned to a machine: this app reaches it, and it has no copy.
pub fn can_clone(app: &App, thread: &ThreadRef, to: &str) -> bool {
    let Some(project) = project_of(app, thread).filter(|it| address(it).is_some()) else {
        return false;
    };
    let key = |it: &Project| it.repository_identity.as_ref().map(|it| it.canonical_key.clone());
    let there =
        app.get::<Store>().projects().any(|(at, it)| **at == *to && key(it) == key(project));
    app.environments.contains_key(to) && server::config(app, to).is_some() && !there
}

pub fn start(app: &mut App, tx: &mut Tx, thread: &ThreadRef, to: &EnvironmentId, machine: &str) {
    let Some(project) = project_of(app, thread).cloned() else { return };
    let Some(url) = address(&project) else { return };
    let settings = server::settings(app, to);
    let folder =
        remote::destination(&settings.add_project_base_directory, &url, settings.ghq_clone_layout);
    let addresses = remote::both(&url).map_or_else(|| vec![url.clone()], Vec::from);
    let address = usize::from(addresses.len() > 1 && !remote::is_ssh(&url));
    let from = &thread.environment;
    let lists_files = server::capability(app, from, "ignoredFileListing");
    let searches_files = lists_files && server::capability(app, from, "ignoredFileSearch");
    let exact = [from, to].iter().all(|it| server::capability(app, it, "base64FileTransfer"));
    clones(app).opened += 1;
    let id = clones(app).opened;
    let follow = app.subscribe(to, "subscribeProjectClones", json!({}), move |app, tx, event| {
        let StreamEvent::Values(mut events) = event else {
            let lost = t!(app, "The connection to the other machine was lost.");
            if cloning(app, id).is_some_and(|it| it.started.is_some()) {
                fail(app, tx, id, lost);
            }
            return;
        };
        let (Some(it), Some(Value::Array(clones))) = (cloning(app, id), events.pop()) else {
            return;
        };
        it.clones = clones;
        check(app, tx, id);
    });
    let cloning = Cloning {
        thread: thread.clone(),
        project,
        to: to.clone(),
        machine: machine.to_owned(),
        addresses,
        address,
        folder: String::new(),
        lists_files,
        searches_files,
        exact,
        files: None,
        picked: None,
        clones: Vec::new(),
        _follow: follow,
        busy: false,
        error: None,
        copies: Vec::new(),
        started: None,
        left: 0,
        lost: Vec::new(),
    };
    let state = clones(app);
    state.shown = Some(id);
    (state.folder, state.query) = (TextEdit::new(folder), TextEdit::default());
    state.all.insert(id, cloning);
    if lists_files {
        list(app, id);
    }
    open(app, tx, DIALOG);
}

/// Asks for the files git ignores, those that match what is typed.
fn list(app: &mut App, id: u64) {
    let query = clones(app).query.text.trim().to_owned();
    let Some(it) = cloning(app, id) else { return };
    let mut payload = json!({ "cwd": it.project.workspace_root });
    if !query.is_empty() {
        payload["query"] = json!(query);
    }
    let from = it.thread.environment.clone();
    app.call(&from, "projects.listIgnoredFiles", payload, move |app, tx, answer| {
        let state = clones(app);
        if state.shown != Some(id) || state.query.text.trim() != query {
            return;
        }
        let Some(it) = cloning(app, id) else { return };
        let read = answer.map_err(|error| error.to_string()).and_then(|answer| {
            serde_json::from_value::<Listing>(answer).map_err(|error| error.to_string())
        });
        if let (None, "", Ok(listing)) = (&it.picked, &*query, &read) {
            let files = listing.files.iter().filter(|it| fits(it) && is_usual(&it.path));
            it.picked = Some(files.map(|it| (it.path.clone(), it.byte_length)).collect());
        }
        it.files = Some(read);
        tx.animated();
    });
}

fn searched(app: &mut App, _: &mut Tx) {
    let Some(id) = clones(app).shown else { return };
    let typed = clones(app).query.text.clone();
    t3_ui::after(app, REST, move |app, _| {
        let state = clones(app);
        if state.shown == Some(id) && state.query.text == typed {
            list(app, id);
        }
    });
}

fn fits(file: &File) -> bool {
    file.byte_length <= FILE_LIMIT
}

/// Env files are the ignored files people almost always want on a new machine.
fn is_usual(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let more = name.strip_prefix(".env.").is_some_and(|rest| !rest.is_empty());
    more || matches!(name, ".env" | ".envrc" | ".dev.vars")
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(id) = clones(app).shown else { return };
    let missing = t!(app, "Choose a folder on the other machine.");
    let folder = clones(app).folder.text.trim().to_owned();
    let Some(it) = form(app).filter(|it| !it.waits()) else { return };
    tx.animated();
    if folder.is_empty() {
        it.error = Some(missing);
        return;
    }
    it.folder = folder;
    (it.busy, it.error, it.started) = (true, None, None);
    it.copies.clear();
    let paths: Vec<String> = it.picked.iter().flatten().map(|(path, _)| path.clone()).collect();
    if paths.is_empty() {
        return launch(app, id);
    }
    let (from, cwd) = (it.thread.environment.clone(), it.project.workspace_root.clone());
    let (count, exact) = (paths.len(), it.exact);
    for path in paths {
        let mut payload = json!({ "cwd": cwd, "relativePath": path });
        if exact {
            payload["encoding"] = json!("base64");
        }
        app.call(&from, "projects.readFile", payload, move |app, _, answer| {
            let contents = match answer {
                Ok(file) if file["truncated"] == true => Err(t!(app, "Too large to copy.")),
                Ok(file) if exact => Ok(file["contents"].as_str().unwrap_or_default().to_owned()),
                Ok(file) => Ok(whole(&file)),
                Err(error) => Err(error.to_string()),
            };
            let Some(it) = cloning(app, id) else { return };
            it.copies.push(Copy { path, contents });
            if it.copies.len() == count {
                launch(app, id);
            }
        });
    }
}

/// The text as it is on disk. Reading takes a leading byte order mark away, which shows as three
/// bytes too few.
fn whole(file: &Value) -> String {
    let text = file["contents"].as_str().unwrap_or_default();
    let mark = file["byteLength"].as_u64() == Some(text.len() as u64 + 3);
    if mark { format!("\u{feff}{text}") } else { text.to_owned() }
}

fn launch(app: &mut App, id: u64) {
    let Some(it) = cloning(app, id) else { return };
    let below = it.below();
    let mut payload = json!({
        "projectId": new_id(),
        "title": it.project.title,
        "createdAt": Timestamp::now().to_iso(),
        "remoteUrl": it.addresses[it.address],
        "destinationPath": it.folder,
    });
    if !below.is_empty() {
        payload["subdirectory"] = json!(below);
    }
    let (to, before) = (it.to.clone(), it.clones.clone());
    app.call(&to, "projectClone.start", payload, move |app, tx, answer| {
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => return fail(app, tx, id, error.to_string()),
        };
        // The server answers with the project that already has the folder, when one does.
        let word = |key: &str| answer[key].as_str().unwrap_or_default().to_owned();
        let project = Id::from(word("projectId"));
        let earlier = before.iter().find(|it| it["projectId"] == *project);
        let earlier = earlier.map(|it| it["startedAt"].clone());
        let Some(it) = cloning(app, id) else { return };
        it.started = Some(Started { project, cwd: word("cwd"), earlier, seen: false });
        check(app, tx, id);
    });
}

/// Goes on once the clone is done.
fn check(app: &mut App, tx: &mut Tx, id: u64) {
    let failed = t!(app, "Could not start the clone.");
    let Some(it) = cloning(app, id) else { return };
    let Some(started) = &mut it.started else { return };
    let clone = it.clones.iter().find(|clone| {
        clone["projectId"] == *started.project
            && Some(&clone["startedAt"]) != started.earlier.as_ref()
    });
    let why = match clone {
        None if !started.seen => return,
        None => failed,
        Some(clone) => match clone["phase"].as_str() {
            Some("running" | "done") => {
                started.seen = true;
                if !it.busy {
                    (it.busy, it.error) = (true, None);
                    tx.animated();
                }
                if clone["phase"] == "done" {
                    return copy(app, tx, id);
                }
                return;
            }
            _ => {
                // Retry keeps the project id. Hold its files for the next attempt.
                started.earlier = Some(clone["startedAt"].clone());
                started.seen = false;
                clone["error"].as_str().map_or(failed, str::to_owned)
            }
        },
    };
    fail(app, tx, id, why);
}

/// Writes the files into the new clone, then moves the thread.
fn copy(app: &mut App, tx: &mut Tx, id: u64) {
    let Some(it) = cloning(app, id) else { return };
    let Some(Started { project, cwd, .. }) = it.started.take() else { return };
    let (below, exact) = (it.below(), it.exact);
    let to = it.to.clone();
    let mut files = Vec::new();
    for file in std::mem::take(&mut it.copies) {
        match file.contents {
            Ok(contents) => files.push((file.path, contents)),
            Err(why) => it.lost.push(format!("{}: {why}", file.path)),
        }
    }
    it.left = files.len();
    if files.is_empty() {
        return finish(app, tx, id, &project);
    }
    for (path, contents) in files {
        let mut payload = json!({ "cwd": cwd, "relativePath": path, "contents": contents });
        if exact {
            payload["encoding"] = json!("base64");
        }
        let project = project.clone();
        if below.is_empty() {
            app.call(&to, "projects.writeFile", payload, move |app, tx, answer| {
                written(app, tx, id, &project, &path, answer.err().map(|why| why.to_string()));
            });
            continue;
        }
        // The server only writes below a registered project's folder. That is the repository's root
        // when the clone lacks the folder this project is in.
        let mut at_root = payload.clone();
        at_root["relativePath"] = json!(format!("{below}/{path}"));
        payload["cwd"] = json!(format!("{cwd}/{below}"));
        let to_root = to.clone();
        app.call(&to, "projects.writeFile", payload, move |app, tx, answer| {
            let Err(why) = answer else { return written(app, tx, id, &project, &path, None) };
            app.call(&to_root, "projects.writeFile", at_root, move |app, tx, answer| {
                written(app, tx, id, &project, &path, answer.err().map(|_| why.to_string()));
            });
        });
    }
}

fn written(app: &mut App, tx: &mut Tx, id: u64, project: &Id, path: &str, error: Option<String>) {
    let Some(it) = cloning(app, id) else { return };
    it.left -= 1;
    it.lost.extend(error.map(|why| format!("{path}: {why}")));
    if it.left == 0 {
        finish(app, tx, id, project);
    }
}

fn finish(app: &mut App, tx: &mut Tx, id: u64, project: &Id) {
    let Some(it) = cloning(app, id) else { return };
    if !it.lost.is_empty() {
        let lost = std::mem::take(&mut it.lost).join("\n");
        return fail(app, tx, id, lost);
    }
    let state = clones(app);
    let Some(it) = state.all.remove(&id) else { return };
    // Dismissed while it ran: the clone stays, but the thread was not asked to move any more.
    if state.shown == Some(id) {
        state.shown = None;
        close(app, tx, DIALOG);
        handoff::start(app, tx, &it.thread, &it.to, &it.machine, Some(project));
    }
}

fn fail(app: &mut App, tx: &mut Tx, id: u64, why: String) {
    let state = clones(app);
    tx.animated();
    if state.shown == Some(id) {
        if let Some(it) = state.all.get_mut(&id) {
            (it.busy, it.error) = (false, Some(why));
        }
    } else if let Some(it) = state.all.remove(&id) {
        let title = t!(app, "Could not add the project to {machine}", machine = it.machine);
        toast(app, tx, Toast::error(title).description(why));
    }
}

fn dismissed(app: &mut App, _: &mut Tx) {
    let state = clones(app);
    let Some(id) = state.shown.take() else { return };
    if state.all.get(&id).is_some_and(|it| !it.busy) {
        state.all.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_files_are_brought_along_unasked() {
        for path in [".env", "web/.env.local", ".envrc", "api/.dev.vars"] {
            assert!(is_usual(path), "{path}");
        }
        for path in [".env.", ".environment", "env", "dist/app.js"] {
            assert!(!is_usual(path), "{path}");
        }
    }

    #[test]
    fn a_byte_order_mark_comes_along() {
        assert_eq!(whole(&json!({ "contents": "A=1", "byteLength": 6 })), "\u{feff}A=1");
        assert_eq!(whole(&json!({ "contents": "A=1", "byteLength": 3 })), "A=1");
    }
}
