//! The repositories and folders each checkout works in.

use std::collections::HashMap;

use rune::{El, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{t, t_in};
use t3_sidebar_chrome::Member;
use t3_store::{ProjectChange, TrackedFolder, update_project};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, SettingsRow, SettingsSection, Tone,
    badge, font, input, labelled, outline_badge,
};

use super::{environment_label, failure};
use crate::pages::words;

const DIALOG: &str = "project-add-folder";
const MOST_FOLDERS: usize = 128;
const MOST_SHOWN: usize = 100;
const LONGEST_NAME: usize = 128;

#[derive(Clone, Deserialize)]
struct Folder {
    name: String,
    path: String,
    #[serde(default)]
    state: Option<State>,
    #[serde(default)]
    discovered: bool,
    #[serde(default)]
    source: String,
}

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum State {
    Git,
    Plain,
    Missing,
}

#[derive(Default)]
struct Listed {
    /// Read from disk. The project's own list can be a moment behind.
    folders: Option<Vec<Folder>>,
    found: Vec<Folder>,
    error: Option<String>,
    loading: bool,
    saving: bool,
}

struct Adding {
    member: Member,
    path: TextEdit,
    /// The folder last asked for, and what it holds.
    directory: String,
    parent: Option<String>,
    entries: Option<Vec<Entry>>,
    error: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    name: String,
    full_path: String,
}

#[derive(Default)]
struct Folders {
    /// By checkout.
    listed: HashMap<String, Listed>,
    adding: Option<Adding>,
}

pub fn register(app: &mut App) {
    app.insert(Folders::default());
}

fn listed<'a>(app: &'a mut App, key: &str) -> &'a mut Listed {
    app.get_mut::<Folders>().listed.entry(key.to_owned()).or_default()
}

pub fn load(app: &mut App, _: &mut Tx, members: &[Member]) {
    for member in members {
        list(app, member);
        let key = member.key.to_string();
        let payload = json!({ "workspaceRoot": member.project.workspace_root });
        app.call(&member.environment, "workspace.scanFolders", payload, move |app, _, answer| {
            if let Ok(answer) = answer {
                listed(app, &key).found = read(&answer["folders"]);
            }
        });
    }
}

fn read(folders: &serde_json::Value) -> Vec<Folder> {
    let folders = folders.as_array().into_iter().flatten();
    folders.filter_map(|folder| Folder::deserialize(folder).ok()).collect()
}

fn list(app: &mut App, member: &Member) {
    let key = member.key.to_string();
    listed(app, &key).loading = true;
    let payload = json!({ "projectId": member.project.id });
    app.call(&member.environment, "workspace.listFolders", payload, move |app, _, answer| {
        let answer = answer.map_err(|error| words::why(app, &error));
        let listed = listed(app, &key);
        listed.loading = false;
        listed.error = None;
        match answer {
            Ok(answer) => listed.folders = Some(read(&answer["folders"])),
            Err(error) => listed.error = Some(error),
        }
    });
}

fn folders(app: &App, member: &Member) -> Vec<Folder> {
    let listed = app.get::<Folders>().listed.get(&*member.key);
    if let Some(folders) = listed.and_then(|listed| listed.folders.as_ref()) {
        return folders.clone();
    }
    let tracked = member.project.tracked_folders.iter().map(|folder| Folder {
        name: folder.name.clone(),
        path: folder.path.clone(),
        state: None,
        discovered: folder.discovered,
        source: String::new(),
    });
    tracked.collect()
}

fn is_busy(app: &App, member: &Member) -> bool {
    let listed = app.get::<Folders>().listed.get(&*member.key);
    listed.is_some_and(|listed| listed.loading || listed.saving)
        || !t3_settings_general::scope::is_ready(app, &member.environment)
}

/// One folder in or out. The server applies it to its own list, which may have changed since.
fn save(app: &mut App, tx: &mut Tx, member: &Member, change: ProjectChange, failed: &'static str) {
    let key = member.key.to_string();
    listed(app, &key).saving = true;
    let again = member.clone();
    let (environment, project) = (&member.environment, &member.project.id);
    let again = Checkout::from(&again);
    update_project(app, tx, environment, project, &change, move |app, tx, result| {
        listed(app, &key).saving = false;
        match result {
            Ok(_) => {
                again.list(app);
                if app.get::<Folders>().adding.is_some() {
                    t3_ui::close(app, tx, DIALOG);
                }
            }
            Err(error) => {
                let title = t(app, failed, &[]);
                failure(app, tx, title, &error);
            }
        }
    });
}

fn track(app: &mut App, tx: &mut Tx, member: &Member, name: String, path: String) {
    let folder = TrackedFolder { path, name, ..Default::default() };
    let change = ProjectChange { track_folders: Some(vec![folder]), ..Default::default() };
    save(app, tx, member, change, "Failed to add folder");
}

fn untrack(app: &mut App, tx: &mut Tx, member: &Member, path: String) {
    let change = ProjectChange { untrack_folders: Some(vec![path]), ..Default::default() };
    save(app, tx, member, change, "Failed to remove folder");
}

pub fn section(app: &App, members: &[Member]) -> Option<El> {
    if members.is_empty() {
        return None;
    }
    let mut section = SettingsSection::new(t(app, "Repositories", &[]));
    for member in members {
        section = section.rows(checkout(app, member));
    }
    Some(section.build(app).key("project-repositories"))
}

fn checkout(app: &App, member: &Member) -> Vec<El> {
    let c = &app.colors;
    let folders = folders(app, member);
    let busy = is_busy(app, member);
    let add = {
        let member = member.clone();
        Button::new(t(app, "Add folder", &[]))
            .key(format!("add-folder:{}", member.key))
            .lead(Icon::Plus)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .disabled(busy || folders.len() >= MOST_FOLDERS)
            .on_press(move |app, tx| open(app, tx, &member))
            .build(app)
    };
    let title = environment_label(app, &member.environment);
    let head = SettingsRow::new(format!("repositories:{}", member.key), title)
        .description(member.project.workspace_root.clone())
        .control(add);
    let mut rows = vec![head.build(app)];
    if folders.is_empty() {
        let words = "Repositories inside this folder are part of the project as soon as they are \
                     there. Add a folder to bring in one from somewhere else.";
        let words = text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap();
        rows.push(col().w_full().px(16.0).py(12.0).child(words));
    }
    for folder in &folders {
        let badge = folder.state.map(|state| match state {
            State::Git => outline_badge(app, t(app, "Git repository", &[])),
            State::Plain => {
                let context = "a plain folder that is not a Git repository";
                outline_badge(app, t_in(app, context, "Folder", &[]))
            }
            State::Missing => {
                let context = "folder state: not found on disk";
                badge(app, t_in(app, context, "Missing", &[]), Tone::Warning)
            }
        });
        let remove = (!folder.discovered).then(|| {
            let (member, path) = (member.clone(), folder.path.clone());
            Button::new(t(app, "Remove", &[]))
                .key(format!("untrack:{}:{}", member.key, folder.path))
                .ghost()
                .size(ButtonSize::Xs)
                .disabled(busy)
                .on_press(move |app, tx| untrack(app, tx, &member, path.clone()))
                .build(app)
        });
        rows.push(folder_row(app, member, folder, badge, remove));
    }
    let listed = app.get::<Folders>().listed.get(&*member.key);
    let suggested = listed.into_iter().flat_map(|listed| &listed.found).filter(|found| {
        found.source == "code-workspace" && !folders.iter().any(|it| it.path == found.path)
    });
    for folder in suggested {
        let (member, own) = (member.clone(), folder.clone());
        let add = Button::new(t(app, "Add", &[]))
            .key(format!("track:{}:{}", member.key, folder.path))
            .ghost()
            .size(ButtonSize::Xs)
            .disabled(busy)
            .on_press({
                let member = member.clone();
                move |app, tx| track(app, tx, &member, own.name.clone(), own.path.clone())
            })
            .build(app);
        let mark = outline_badge(app, t(app, "In workspace file", &[]));
        rows.push(folder_row(app, &member, folder, Some(mark), Some(add)));
    }
    if let Some(error) = listed.and_then(|listed| listed.error.clone()) {
        let words = text(error).font(font::SMALL).color(c.error).wrap().role("alert");
        rows.push(col().w_full().px(16.0).py(12.0).child(words));
    }
    rows
}

fn folder_row(
    app: &App,
    member: &Member,
    folder: &Folder,
    badge: Option<El>,
    control: Option<El>,
) -> El {
    let c = &app.colors;
    let path = shown_path(&folder.path, &member.project.workspace_root).to_owned();
    let name = text(folder.name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(row().w_full().gap(6.0).items_center().child(name).children(badge))
        .child(text(path).font(font::MONO).color(c.text_faint).truncate());
    row()
        .key(format!("folder:{}:{}", member.key, folder.path))
        .w_full()
        .min_h(44.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .child(words)
        .children(control)
}

/// Inside the project a folder goes by its path from there.
fn shown_path<'a>(path: &'a str, root: &str) -> &'a str {
    let inside = path.strip_prefix(root.trim_end_matches(['/', '\\']));
    let inside = inside.and_then(|rest| rest.strip_prefix(['/', '\\']));
    inside.filter(|rest| !rest.is_empty()).unwrap_or(path)
}

/// What a reload needs, since replies cross threads.
struct Checkout {
    environment: EnvironmentId,
    key: String,
}

impl Checkout {
    fn from(member: &Member) -> Self {
        Self { environment: member.environment.clone(), key: member.key.to_string() }
    }

    fn list(&self, app: &mut App) {
        let scope = t3_sidebar_chrome::scope(app);
        let members = scope.groups.iter().flat_map(|group| &group.members);
        let mine = |it: &&Member| it.environment == self.environment && *it.key == *self.key;
        if let Some(member) = members.into_iter().find(mine).cloned() {
            list(app, &member);
        }
    }
}

/// Where a typed path is split: the folder to list, and the start of a name in it.
fn split(path: &str) -> (&str, &str) {
    let at = path.rfind(['/', '\\']).map_or(0, |at| at + 1);
    path.split_at(at)
}

/// The folder above one that ends with a separator.
fn above(directory: &str) -> Option<&str> {
    let (parent, _) = split(directory.strip_suffix(['/', '\\'])?);
    (!parent.is_empty()).then_some(parent)
}

fn is_absolute(path: &str) -> bool {
    let drive = path.as_bytes();
    path.starts_with(['/', '\\'])
        || path.starts_with("~/")
        || (drive.len() > 2 && drive[1] == b':' && matches!(drive[2], b'/' | b'\\'))
}

impl Adding {
    fn shown(&self) -> Vec<&Entry> {
        let filter = split(&self.path.text).1.to_lowercase();
        let entries = self.entries.iter().flatten();
        let mine = |entry: &&Entry| {
            entry.name.to_lowercase().starts_with(&filter)
                && (filter.starts_with('.') || !entry.name.starts_with('.'))
        };
        entries.filter(mine).collect()
    }

    /// The folder's name and path, once the text names one.
    fn chosen(&self) -> Option<(String, String)> {
        let typed = self.path.text.trim();
        let (directory, name) = split(typed);
        let mut entries = self.entries.iter().flatten();
        let exact = entries.find(|it| !name.is_empty() && it.name.eq_ignore_ascii_case(name));
        let path = if let Some(entry) = exact.filter(|_| directory == self.directory) {
            entry.full_path.clone()
        } else if name.is_empty() {
            self.parent.clone().filter(|_| directory == self.directory)?
        } else if is_absolute(typed) {
            typed.to_owned()
        } else {
            return None;
        };
        let trimmed = path.trim_end_matches(['/', '\\']);
        let name: String = split(trimmed).1.chars().take(LONGEST_NAME).collect();
        (!name.is_empty()).then(|| (name, trimmed.to_owned()))
    }
}

fn adding(app: &mut App) -> Option<&mut Adding> {
    app.get_mut::<Folders>().adding.as_mut()
}

fn open(app: &mut App, tx: &mut Tx, member: &Member) {
    let root = member.project.workspace_root.trim_end_matches(['/', '\\']);
    // Repositories beside the project are the common case, so the list starts there.
    let start = split(root).0.to_owned();
    app.get_mut::<Folders>().adding = Some(Adding {
        member: member.clone(),
        path: TextEdit::new(start),
        directory: String::new(),
        parent: None,
        entries: None,
        error: None,
    });
    t3_ui::open(app, tx, DIALOG);
    browse(app);
}

fn go(app: &mut App, path: String) {
    if let Some(adding) = adding(app) {
        adding.path = TextEdit::new(path);
    }
    browse(app);
}

/// Lists the folder in the text when it is not the one shown.
fn browse(app: &mut App) {
    let Some(adding) = adding(app) else { return };
    let directory = split(&adding.path.text).0.to_owned();
    if directory == adding.directory {
        return;
    }
    adding.directory = directory.clone();
    adding.entries = None;
    adding.parent = None;
    adding.error = None;
    if directory.is_empty() {
        return;
    }
    let environment = adding.member.environment.clone();
    let payload = json!({ "partialPath": directory, "cwd": adding.member.project.workspace_root });
    app.call(&environment, "filesystem.browse", payload, move |app, _, answer| {
        let answer = answer.map_err(|error| words::why(app, &error));
        let current = self::adding(app).filter(|adding| adding.directory == directory);
        let Some(adding) = current else { return };
        match answer {
            Ok(answer) => {
                let entries = answer["entries"].as_array().into_iter().flatten();
                adding.entries =
                    Some(entries.filter_map(|entry| Entry::deserialize(entry).ok()).collect());
                adding.parent = answer["parentPath"].as_str().map(str::to_owned);
            }
            Err(error) => adding.error = Some(error),
        }
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(adding) = &app.get::<Folders>().adding else { return };
    let member = adding.member.clone();
    let Some((name, path)) = adding.chosen().filter(|_| !is_busy(app, &member)) else { return };
    track(app, tx, &member, name, path);
}

pub fn dialog(app: &App) {
    let Some(adding) = &app.get::<Folders>().adding else { return };
    let title = t(app, "Add folder", &[]);
    let about = "Track a repository or folder anywhere on this project's machine.";
    let ready = adding.chosen().is_some() && !is_busy(app, &adding.member);
    Dialog::new(DIALOG, title.clone())
        .description(t(app, about, &[]))
        .width(560.0)
        .on_close(|app, _| app.get_mut::<Folders>().adding = None)
        .build(app, |dialog| {
            let label = t(app, "Folder path", &[]);
            let field = input(&adding.path, label.clone(), FieldSize::Md)
                .placeholder("/path/to/repository")
                .text_style(font::MONO)
                .autofocus()
                .on_edit_opt(|app: &mut App| self::adding(app).map(|adding| &mut adding.path))
                .on_submit(submit)
                .build(&app.kit);
            // Typing changes the text first, and the list follows it from here.
            let follow = crate::pages::on_open(
                format!("browse:{}", split(&adding.path.text).0),
                |app, _| browse(app),
            );
            dialog
                .child(labelled(app, label, field, None))
                .child(entries(app, adding).child(follow))
                .cancel(t(app, "Cancel", &[]))
                .action(
                    Button::new(title)
                        .key("project-add-folder-save")
                        .primary()
                        .disabled(!ready)
                        .on_press(submit),
                )
        });
}

fn entries(app: &App, adding: &Adding) -> El {
    let c = &app.colors;
    let line = |key: String, name: String, to: String| {
        row()
            .key(key)
            .w_full()
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .role("button")
            .label(name.clone())
            .focusable(true)
            .press_on_return()
            .cursor(rune::Cursor::Pointer)
            .hover_fill(c.hover())
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, _: &mut Tx| go(app, to.clone()))
            .child(icon(Icon::Folder.glyph(), 16.0).color(c.text_faint))
            .child(text(name).font(font::ROW).color(c.text).truncate().shrink())
    };
    let shown = adding.shown();
    let hidden = shown.len().saturating_sub(MOST_SHOWN);
    let separator = if adding.directory.contains('\\') { '\\' } else { '/' };
    let up = above(&adding.directory)
        .map(|parent| line("folder-up".into(), "..".into(), parent.to_owned()));
    let rows = shown.iter().take(MOST_SHOWN).map(|entry| {
        let to = format!("{}{}{separator}", adding.directory, entry.name);
        line(format!("entry:{}", entry.full_path), entry.name.clone(), to)
    });
    let note = if let Some(error) = &adding.error {
        Some((error.clone(), c.error))
    } else if adding.entries.is_none() && !adding.directory.is_empty() {
        Some((t(app, "Loading folders…", &[]), c.text_muted))
    } else if hidden > 0 {
        let words = t3_prefs::t!(
            app,
            "{count} more. Keep typing to narrow the list.",
            count = t3_prefs::tr(app).count(hidden as i64)
        );
        Some((words, c.text_muted))
    } else {
        None
    };
    let note =
        note.map(|(words, ink)| text(words).font(font::SMALL).color(ink).wrap().px(8.0).py(6.0));
    col()
        .key("folder-entries")
        .w_full()
        .h(256.0)
        .scroll(ScrollSpec::default())
        .child(col().w_full().children(up).children(rows).children(note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_inside_the_project_goes_by_its_path_from_there() {
        assert_eq!(shown_path("/work/app/libs/a", "/work/app"), "libs/a");
        assert_eq!(shown_path("/work/apple", "/work/app"), "/work/apple");
    }

    #[test]
    fn going_up_stops_at_the_top() {
        assert_eq!(above("/home/me/"), Some("/home/"));
        assert_eq!(above("/home/"), Some("/"));
        assert_eq!(above("/"), None);
        assert_eq!(above("~/"), None);
    }
}
