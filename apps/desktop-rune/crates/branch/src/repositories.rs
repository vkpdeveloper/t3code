//! Which of a project's tracked repositories a new worktree covers.

use rune::{El, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{t, ui_state};
use t3_store::{Id, Project};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Menu, MenuItem, Placement, input, menu,
    search_input,
};

use crate::draft::edit;
use crate::place::Place;
use crate::{Branches, logic};

/// Above this many the server covers none until someone chooses.
const TAKEN_BY_DEFAULT: usize = 8;
const FILTER_ABOVE: usize = 8;

/// A tracked folder a worktree can be made of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Repository {
    name: String,
    path: String,
    /// As seen from the project folder, when it is inside.
    relative: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Folder {
    name: String,
    path: String,
    state: String,
    has_commits: Option<bool>,
}

fn key(name: &str, environment: &str, project: &str) -> String {
    format!("{name}:{environment}/{project}")
}

pub(crate) fn remembered(app: &App, environment: &str, project: &str) -> Option<Vec<String>> {
    ui_state::get(app, &key("worktree-repositories", environment, project))
}

/// The branch the repositories start from where they have it. None is each one's default.
pub(crate) fn base_branch(app: &App, environment: &str, project: &str) -> Option<String> {
    let typed: Option<String> = ui_state::get(app, &key("worktree-base", environment, project));
    typed.filter(|branch| !branch.is_empty())
}

/// Until the folders have loaded, tracking any counts.
pub(crate) fn tracks_any(app: &App, place: &Place) -> bool {
    let known = choices(app, place.environment(), &place.project.id);
    known.map_or(!place.project.tracked_folders.is_empty(), |known| !known.is_empty())
}

fn choices<'a>(
    app: &'a App,
    environment: &EnvironmentId,
    project: &Id,
) -> Option<&'a [Repository]> {
    let known = &app.get::<Branches>().repositories;
    known.get(&(environment.clone(), project.clone())).map(Vec::as_slice)
}

pub(crate) fn load(app: &mut App, environment: &EnvironmentId, project: &Id) {
    let payload = json!({ "projectId": project });
    let (id, owner) = (environment.clone(), project.clone());
    app.call(environment, "workspace.listFolders", payload, move |app, tx, reply| {
        let project = app.get::<t3_store::Store>().project(&id, &owner).cloned();
        if let (Ok(reply), Some(project)) = (reply, project) {
            let found = read(&reply, &project);
            app.get_mut::<Branches>().repositories.insert((id, owner), found);
            tx.animated();
        }
    });
}

fn read(reply: &Value, project: &Project) -> Vec<Repository> {
    let folders = reply.get("folders").and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    let folders = folders.iter().filter_map(|folder| Folder::deserialize(folder).ok());
    folders
        .filter(|folder| folder.state == "git" && folder.has_commits != Some(false))
        .map(|folder| Repository {
            relative: logic::relative(&folder.path, &project.workspace_root)
                .filter(|path| !path.is_empty())
                .map(str::to_owned),
            name: folder.name,
            path: folder.path,
        })
        .collect()
}

struct Selection {
    paths: Vec<String>,
    needs_choice: bool,
}

fn select(choices: &[Repository], chosen: Option<&[String]>) -> Selection {
    let all = || choices.iter().map(|choice| choice.path.clone());
    match chosen {
        Some(chosen) => Selection {
            paths: all().filter(|path| chosen.contains(path)).collect(),
            needs_choice: false,
        },
        None if choices.len() <= TAKEN_BY_DEFAULT => {
            Selection { paths: all().collect(), needs_choice: false }
        }
        None => Selection { paths: Vec::new(), needs_choice: true },
    }
}

fn selection_label(app: &App, selection: &Selection, choices: usize) -> String {
    match selection.paths.len() {
        0 if selection.needs_choice => t(app, "Choose repositories", &[]),
        0 => t(app, "No repositories", &[]),
        count if count == choices && count != 1 => t(app, "All repositories", &[]),
        count => t!(
            app,
            "{count, plural, one {{count} repository} other {{count} repositories}}",
            count = count
        ),
    }
}

fn choose(app: &mut App, tx: &mut Tx, thread: &ThreadRef, paths: Vec<String>) {
    let Some(place) = Place::of(app, thread) else { return };
    let saved = key("worktree-repositories", place.environment(), &place.project.id);
    ui_state::set(app, &saved, &paths);
    edit(app, thread, |draft| draft.repositories = Some(paths));
    tx.animated();
}

/// Offered beside the place while the draft is to start a worktree in a project that tracks
/// repositories.
pub(crate) fn control(app: &App, place: &Place) -> Option<El> {
    if place.server.is_some()
        || !place.starts_worktree()
        || place.project.tracked_folders.is_empty()
    {
        return None;
    }
    let choices = choices(app, place.environment(), &place.project.id)?;
    if choices.is_empty() {
        return None;
    }
    let chosen = place.draft.and_then(|draft| draft.repositories.as_deref());
    let selection = select(choices, chosen);
    let label = selection_label(app, &selection, choices.len());
    let kind =
        if selection.needs_choice { ButtonKind::WarningOutline } else { ButtonKind::GhostMuted };
    let trigger = Button::new(label.clone())
        .lead(Icon::FolderGit)
        .kind(kind)
        .size(ButtonSize::Sm)
        .build(app)
        .label(t!(app, "Repositories in the new worktree: {selection}", selection = label));
    Some(menu(app, "branch-repositories", trigger, |menu| {
        fill(app, place, menu.placement(Placement::TopStart), choices, &selection, chosen.is_some())
    }))
}

fn fill(
    app: &App,
    place: &Place,
    mut menu: Menu,
    choices: &[Repository],
    selection: &Selection,
    chosen: bool,
) -> Menu {
    let state = app.get::<Branches>();
    let filter = state.repository_filter.text.trim().to_lowercase();
    if choices.len() > FILTER_ABOVE {
        let placeholder = t(app, "Filter repositories", &[]);
        menu = menu.custom(
            search_input(&state.repository_filter, placeholder, FieldSize::Compact)
                .on_edit(|app: &mut App| &mut app.get_mut::<Branches>().repository_filter)
                .autofocus()
                .build(&app.kit),
        );
    }
    let title = if selection.needs_choice {
        "Choose the repositories this thread works on"
    } else {
        "Each gets its own worktree on the thread's branch"
    };
    menu = menu.label(t(app, title, &[]));
    let fits = |choice: &&Repository| {
        let path = choice.relative.as_deref().unwrap_or(&choice.path);
        choice.name.to_lowercase().contains(&filter) || path.to_lowercase().contains(&filter)
    };
    let shown: Vec<_> = choices.iter().filter(fits).collect();
    if shown.is_empty() {
        menu = menu.item(MenuItem::new(t(app, "No repositories match", &[])).disabled(true));
    }
    let picks = |paths: Vec<String>| {
        let thread = place.thread.clone();
        move |app: &mut App, tx: &mut Tx| choose(app, tx, &thread, paths.clone())
    };
    for choice in shown {
        let on = selection.paths.contains(&choice.path);
        let next = choices.iter().map(|other| &other.path).filter(|path| {
            if **path == choice.path { !on } else { selection.paths.contains(path) }
        });
        let mut item = MenuItem::new(&choice.name)
            .key(&choice.path)
            .checked(on)
            .keep_open()
            .on_select(picks(next.cloned().collect()));
        if let Some(path) = choice.relative.as_ref().filter(|path| **path != choice.name) {
            item = item.detail(path);
        }
        menu = menu.item(item);
    }
    if !place.is_repo(app) {
        let title = t(app, "Start from this branch where a repository has it", &[]);
        menu = menu.separator().label(title).custom(base_field(app, place));
    }
    let all: Vec<String> = choices.iter().map(|choice| choice.path.clone()).collect();
    let everything = selection.paths.len() == all.len();
    menu.separator()
        .item(
            MenuItem::new(t(app, "Select all", &[]))
                .disabled(everything)
                .keep_open()
                .on_select(picks(all)),
        )
        .item(
            MenuItem::new(t(app, "Select none", &[]))
                .disabled(chosen && selection.paths.is_empty())
                .keep_open()
                .on_select(picks(Vec::new())),
        )
}

fn base_field(app: &App, place: &Place) -> El {
    let saved = key("worktree-base", place.environment(), &place.project.id);
    let opened = saved.clone();
    let field =
        input(&app.get::<Branches>().base_branch, t(app, "Base branch", &[]), FieldSize::Compact)
            .placeholder(t(app, "Each repository's default branch", &[]))
            .on_edit(|app: &mut App| &mut app.get_mut::<Branches>().base_branch)
            .build(&app.kit);
    rune::col()
        .key("worktree-base")
        .w_full()
        .child(field)
        .on_mount(move |app: &mut App, _: &mut Tx| {
            let typed: String = ui_state::get(app, &opened).unwrap_or_default();
            app.get_mut::<Branches>().base_branch = rune::TextEdit::new(typed);
        })
        // Saved on the way out: a half-typed name is no branch.
        .on_unmount(move |app: &mut App, _: &mut Tx| {
            let typed = app.get::<Branches>().base_branch.text.trim().to_owned();
            ui_state::set(app, &saved, &typed);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repositories(count: usize) -> Vec<Repository> {
        let one = |n: usize| Repository {
            name: format!("r{n}"),
            path: format!("/p/r{n}"),
            relative: None,
        };
        (0..count).map(one).collect()
    }

    #[test]
    fn few_repositories_are_all_taken_and_many_need_a_choice() {
        assert_eq!(select(&repositories(8), None).paths.len(), 8);
        let many = select(&repositories(9), None);
        assert!(many.needs_choice && many.paths.is_empty());
        // One that is no longer tracked drops out of a remembered choice.
        let chosen = ["/p/r1".to_owned(), "/gone".to_owned()];
        assert_eq!(select(&repositories(9), Some(&chosen)).paths, ["/p/r1"]);
    }
}
