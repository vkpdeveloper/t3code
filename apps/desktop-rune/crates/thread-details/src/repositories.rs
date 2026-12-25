//! The project's other repositories: the ones this thread changed, was given or asked to see.

use std::cmp::Reverse;

use rune::{El, Side, Tx, row, text};
use serde::{Deserialize, Serialize};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{t, ui_state};
use t3_store::{Checkpoint, CheckpointScope, Store};
use t3_ui::{Icon, Menu, MenuItem, Toast, disclosure_chevron, font, menu, motion, toast};

use crate::feed::{Folder, TaskFolder};
use crate::live::{self, Topic};
use crate::row::{line, line_counts, lines, mark, name, pressable};
use crate::state::{begin, finish, fold, is_busy, set_shown, shown, state};
use crate::workspace::{base_name, folder, repository};

const FIRST: usize = 4;
const ADDING: &str = "add-repository";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pin {
    path: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Repository {
    path: String,
    name: String,
    /// Where Git runs: the repository, or the thread's worktree of it.
    pub cwd: String,
    is_pinned: bool,
}

fn pins(app: &App, thread: &ThreadRef) -> Vec<Pin> {
    ui_state::get(app, &format!("thread-details.{}", fold(thread, "repositories")))
        .unwrap_or_default()
}

fn set_pins(app: &mut App, thread: &ThreadRef, pins: &[Pin]) {
    let key = format!("thread-details.{}", fold(thread, "repositories"));
    if pins.is_empty() { ui_state::remove(app, &key) } else { ui_state::set(app, &key, &pins) }
}

/// Whether there are repositories to add: the project's own for a thread in its folder, the task
/// folder's for one in a worktree.
pub(crate) fn can_reach_more(app: &App, thread: &ThreadRef) -> bool {
    let store = app.get::<Store>();
    let Some(record) = store.thread(thread) else { return false };
    if record.worktree_path.is_some() {
        return state(app).live.task_folder.is_some();
    }
    let project = store.project(&thread.environment, &record.project_id);
    project.is_some_and(|project| !project.tracked_folders.is_empty())
}

pub(crate) fn listed(app: &App, thread: &ThreadRef) -> Vec<Repository> {
    let Some(own) = folder(app, thread) else { return Vec::new() };
    let detail = app.get::<Store>().detail(thread);
    let changed = detail.map(|it| changed(&it.checkpoint_scopes, &it.checkpoints));
    let changed = changed.unwrap_or_default();
    match &state(app).live.task_folder {
        Some(task) => in_task_folder(task, changed),
        None => {
            let pins = if can_reach_more(app, thread) { pins(app, thread) } else { Vec::new() };
            in_place(&own, pins, changed)
        }
    }
}

/// The repositories with a checkpoint here, the last changed first.
fn changed(scopes: &[CheckpointScope], checkpoints: &[Checkpoint]) -> Vec<Repository> {
    let mut found: Vec<(Option<i64>, Repository)> = Vec::new();
    for scope in scopes {
        let Some(path) = &scope.repository_path else { continue };
        let taken = checkpoints.iter().filter(|it| it.scope_id == scope.id && it.run_id.is_some());
        let last = taken.map(|checkpoint| checkpoint.ordinal_within_scope).max();
        let name = scope.label.clone().unwrap_or_else(|| base_name(&scope.cwd).to_owned());
        let (path, cwd) = (path.clone(), scope.cwd.clone());
        found.push((last, Repository { path, name, cwd, is_pinned: false }));
    }
    found.sort_by(|(_, a), (_, b)| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    found.sort_by_key(|(last, _)| Reverse(*last));
    found.into_iter().map(|(_, repository)| repository).collect()
}

fn in_place(own: &str, pins: Vec<Pin>, changed: Vec<Repository>) -> Vec<Repository> {
    let pinned = pins.into_iter().map(|Pin { path, name }| Repository {
        cwd: path.clone(),
        path,
        name,
        is_pinned: true,
    });
    let mut listed: Vec<Repository> = Vec::new();
    for repository in pinned.chain(changed) {
        if repository.path != own && listed.iter().all(|it| it.path != repository.path) {
            listed.push(repository);
        }
    }
    listed
}

/// Never one outside the task folder: that would be someone else's checkout.
fn in_task_folder(task: &TaskFolder, changed: Vec<Repository>) -> Vec<Repository> {
    let (mut first, inside): (Vec<_>, Vec<_>) = changed
        .into_iter()
        .partition(|it| task.repositories.iter().any(|own| own.repository_path == it.path));
    let mut own: Vec<Repository> = Vec::new();
    let order = |path: &str, first: &[Repository]| first.iter().position(|it| it.path == path);
    for repository in &task.repositories {
        own.push(Repository {
            path: repository.repository_path.clone(),
            name: repository.name.clone(),
            cwd: repository.worktree_path.clone(),
            is_pinned: false,
        });
    }
    own.sort_by_key(|it| order(&it.path, &first).unwrap_or(usize::MAX));
    first.clear();
    let root = task.root.trim_end_matches(['/', '\\']);
    let is_inside = |cwd: &str| {
        cwd.strip_prefix(root).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
    };
    own.extend(inside.into_iter().filter(|it| is_inside(&it.cwd)));
    own
}

pub(crate) fn shown_count(app: &App, thread: &ThreadRef) -> usize {
    shown(app, &fold(thread, "repositories"), FIRST)
}

fn opened_key(thread: &ThreadRef) -> String {
    format!("thread-details.{}", fold(thread, "repository"))
}

fn set_opened(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: Option<&str>) {
    match path {
        Some(path) => ui_state::set(app, &opened_key(thread), &path),
        None => ui_state::remove(app, &opened_key(thread)),
    }
    tx.animated();
}

pub(crate) fn rows(app: &App, thread: &ThreadRef) -> Vec<El> {
    let c = &app.colors;
    let listed = listed(app, thread);
    let reaches_more = can_reach_more(app, thread);
    let count = shown_count(app, thread);
    let mut rows: Vec<El> = Vec::new();
    for (index, repository) in listed.iter().enumerate() {
        let key = format!("repository-{}", repository.path);
        rows.push(motion::expand(key, index < count, section(app, thread, repository)));
    }
    let knows_folder = state(app).live.vcs.contains_key(&folder(app, thread).unwrap_or_default());
    if listed.is_empty() && reaches_more && knows_folder && repository(app, thread).is_none() {
        let words = match state(app).live.task_folder {
            None => "Repositories appear here once this thread changes them.",
            Some(_) => "This thread has no repository worktrees yet.",
        };
        let words = text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap();
        rows.push(row().w_full().px(10.0).py(8.0).child(words.min_w(0.0).shrink()));
    }
    if listed.len() > FIRST {
        let open = count > FIRST;
        let words = if open {
            t(app, "Show fewer", &[])
        } else {
            t3_prefs::t!(app, "Show {count} more", count = (listed.len() - FIRST) as i64)
        };
        let list = fold(thread, "repositories");
        let next = if open { FIRST } else { usize::MAX };
        let label = motion::label(words.clone(), font::ROW_MEDIUM, c.text_muted);
        let more = line("repositories-more").expanded(open).pl(36.0).child(label);
        rows.push(pressable(app, more, words, move |app: &mut App, tx: &mut Tx| {
            set_shown(app, tx, &list, next);
        }));
    }
    if reaches_more {
        rows.push(others(app, thread, &listed));
    }
    rows
}

fn section(app: &App, thread: &ThreadRef, repository: &Repository) -> El {
    let c = &app.colors;
    let opened: Option<String> = ui_state::get(app, &opened_key(thread));
    let open = repository.is_pinned && opened.as_deref() == Some(repository.path.as_str());
    let vcs = state(app).live.vcs.get(&repository.cwd);
    let detail = vcs.map(|vcs| match &vcs.local.ref_name {
        _ if !vcs.local.is_repo => t(app, "Not a Git repository", &[]),
        Some(branch) => branch.clone(),
        None => t(app, "Detached HEAD", &[]),
    });
    let vcs = vcs.filter(|vcs| vcs.local.is_repo);
    let pull = vcs
        .and_then(|vcs| vcs.remote.as_ref()?.pr.as_ref())
        .map(|pull| text(format!("#{}", pull.number)).font(font::SMALL).color(c.text_muted));
    let changes = vcs.map(|vcs| vcs.changes()).filter(|lines| lines.count() > 0);
    let changes =
        changes.map(|lines| line_counts(app, &repository.cwd, lines.insertions, lines.deletions));

    let words = text(detail.clone().unwrap_or_default()).font(font::ROW).color(c.text_muted);
    let chevron = disclosure_chevron(app, open, 14.0);
    let chevron = if repository.is_pinned { chevron } else { chevron.opacity(0.0) };
    let head = line(format!("repository-{}-row", repository.path))
        .help(lines([Some(repository.name.clone()), detail.clone()]))
        .help_side(Side::Left)
        .child(row().w(16.0).justify_center().child(chevron))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(6.0)
                .items_center()
                .child(
                    text(repository.name.clone())
                        .font(font::ROW_MEDIUM)
                        .color(c.text_prose)
                        .truncate()
                        .max_w(130.0),
                )
                .child(words.truncate().min_w(0.0).shrink()),
        )
        .children(pull)
        .children(changes);
    if !repository.is_pinned {
        return head;
    }
    let label = t3_prefs::t!(app, "Repository {name}", name = repository.name.clone());
    let (reference, path) = (thread.clone(), repository.path.clone());
    let head = pressable(app, head.expanded(open), label, move |app: &mut App, tx: &mut Tx| {
        set_opened(app, tx, &reference, (!open).then_some(path.as_str()));
    });
    let words = t(app, "Remove from this thread", &[]);
    let remove = line("remove")
        .child(mark(app, Icon::PinOff))
        .child(name(app, words.clone()).color(c.text_muted));
    let (reference, path) = (thread.clone(), repository.path.clone());
    let remove = pressable(app, remove, words, move |app: &mut App, tx: &mut Tx| {
        let mut pins = pins(app, &reference);
        pins.retain(|pin| pin.path != path);
        set_pins(app, &reference, &pins);
        set_opened(app, tx, &reference, None);
        live::sync(app);
    });
    let more = motion::expand("more", open, row().w_full().pl(16.0).child(remove));
    rune::col().w_full().child(head).child(more)
}

/// What can still be added: tracked repositories that are neither the thread's own nor listed.
fn addable<'a>(folders: &'a [Folder], own: &str, listed: &[Repository]) -> Vec<&'a Folder> {
    let is_new = |folder: &&Folder| {
        folder.state == "git"
            && folder.path != own
            && listed.iter().all(|repository| repository.path != folder.path)
    };
    folders.iter().filter(is_new).collect()
}

fn others(app: &App, thread: &ThreadRef, listed: &[Repository]) -> El {
    let live = &state(app).live;
    let is_adding = is_busy(app, ADDING);
    let label = if is_adding {
        t(app, "Adding a worktree...", &[])
    } else {
        t(app, "Other repositories...", &[])
    };
    let trigger = line("other-repositories")
        .child(mark(app, Icon::Plus))
        .child(name(app, label.clone()).color(app.colors.text_muted))
        .role("button")
        .label(label)
        .hover_fill(app.colors.row_highlight)
        .focusable(true)
        .press_on_return();
    if is_adding {
        return trigger.disabled(true);
    }
    let own = match &live.task_folder {
        Some(task) => task.project_root.clone(),
        None => folder(app, thread).unwrap_or_default(),
    };
    menu(app, "thread-details-repositories", trigger, |menu| {
        let only = |menu: Menu, words| menu.item(MenuItem::new(t(app, words, &[])).disabled(true));
        let Some(folders) = &live.folders else { return only(menu, "Loading repositories...") };
        let folders = addable(folders, &own, listed);
        if folders.is_empty() {
            return only(menu, "No other repositories");
        }
        menu.items(folders.into_iter().map(|folder| {
            let (thread, folder) = (thread.clone(), folder.clone());
            MenuItem::new(folder.name.clone())
                .key(folder.path.clone())
                .icon(Icon::FolderGit)
                .on_select(move |app, tx| add(app, tx, &thread, &folder))
        }))
    })
}

fn add(app: &mut App, tx: &mut Tx, thread: &ThreadRef, folder: &Folder) {
    if state(app).live.task_folder.is_some() {
        add_worktree(app, tx, thread, folder);
        return;
    }
    let mut pins = pins(app, thread);
    pins.push(Pin { path: folder.path.clone(), name: folder.name.clone() });
    set_pins(app, thread, &pins);
    // One past the first few would land folded away, out of sight.
    if pins.len() > FIRST {
        set_shown(app, tx, &fold(thread, "repositories"), usize::MAX);
    }
    set_opened(app, tx, thread, Some(&folder.path));
    live::sync(app);
}

fn add_worktree(app: &mut App, tx: &mut Tx, thread: &ThreadRef, folder: &Folder) {
    if !begin(app, tx, ADDING) {
        return;
    }
    let payload = json!({ "threadId": thread.thread, "repositoryPath": folder.path });
    let (reference, name) = (thread.clone(), folder.name.clone());
    let method = "workspace.addTaskFolderRepository";
    app.call(&thread.environment, method, payload, move |app, tx, done| {
        finish(app, tx, ADDING);
        if let Err(error) = done {
            let title = t3_prefs::t!(app, "Could not add {name}", name = name);
            toast(app, tx, Toast::error(title).description(error.to_string()));
            return;
        }
        set_shown(app, tx, &fold(&reference, "repositories"), usize::MAX);
        let worktree =
            app.get::<Store>().thread(&reference).and_then(|it| it.worktree_path.clone());
        if let Some(path) = worktree {
            live::refresh(app, &Topic::TaskFolder(path));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::TaskRepository;

    fn repository(path: &str) -> Repository {
        let name = base_name(path).to_owned();
        Repository { path: path.into(), name, cwd: path.into(), is_pinned: false }
    }

    fn paths(listed: &[Repository]) -> Vec<&str> {
        listed.iter().map(|it| &*it.path).collect()
    }

    #[test]
    fn pins_come_first_and_the_threads_own_folder_never_shows() {
        let pin = |path: &str| Pin { path: path.into(), name: path.into() };
        let changed = vec![repository("/a"), repository("/own"), repository("/b")];
        let listed = in_place("/own", vec![pin("/b"), pin("/own")], changed);
        assert_eq!(paths(&listed), ["/b", "/a"]);
        assert!(listed[0].is_pinned && !listed[1].is_pinned);
    }

    #[test]
    fn a_task_folder_lists_its_worktrees_and_what_is_inside_them() {
        let task = |name: &str| TaskRepository {
            repository_path: format!("/src/{name}"),
            worktree_path: format!("/task/{name}"),
            name: name.into(),
        };
        let root = "/task".to_owned();
        let repositories = vec![task("api"), task("web")];
        let folder = TaskFolder { root, repositories, ..TaskFolder::default() };
        let changed =
            ["/src/web", "/elsewhere", "/task/web/sub", "/tasks/other"].map(repository).to_vec();
        let listed = in_task_folder(&folder, changed);
        assert_eq!(paths(&listed), ["/src/web", "/src/api", "/task/web/sub"]);
        assert_eq!(listed[0].cwd, "/task/web");
    }
}
