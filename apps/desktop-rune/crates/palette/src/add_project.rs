//! Adding a project: the machine, then where it comes from, then its folder.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::rc::Rc;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{server, t};
use t3_store::{
    Id, NewProject, ProjectChange, Store, create_project, quiet, set_workspace, update_project,
};
use t3_ui::{Icon, Toast, toast};

pub use crate::clone::{CloneOf, Hosts, Source, discover};
use crate::item::{Group, Item, Lead, Row, Under, rows};
use crate::new_thread::{failed, new_thread, open_project};
use crate::state::{Page, Purpose, begin, close, finish, open_at, palette, push};
use crate::{browse, clone, paths};

/// Machines a project can be added on, this one first.
fn machines(app: &App) -> Vec<EnvironmentId> {
    let first = server::primary_environment(app);
    let mut machines: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    machines.sort_by_cached_key(|id| {
        (first.as_ref() != Some(id), app.environments[id].label.to_lowercase())
    });
    machines
}

/// Opens the first step that has a choice in it.
pub fn start(app: &mut App, tx: &mut Tx) {
    let machines = machines(app);
    let page = match machines.as_slice() {
        [] => {
            if palette(app).open {
                close(app, tx);
            }
            let title = t(app, "Connect an environment", &[]);
            let help = t(app, "No connected environment can add a project", &[]);
            toast(app, tx, Toast::info(title).description(help));
            return app.emit(tx, Navigate(Route::Settings("connections")));
        }
        [only] => Page::Sources(only.clone()),
        _ => Page::Environments,
    };
    if palette(app).open { push(app, tx, page, "") } else { open_at(app, tx, page, "") }
}

/// Says so when a machine is gone.
pub fn connected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) -> bool {
    let known = app.environments.contains_key(environment);
    if !known {
        let title = t(app, "Environment unavailable", &[]);
        let help = t(app, "The selected environment is not connected.", &[]);
        toast(app, tx, Toast::error(title).description(help));
    }
    known
}

pub fn environments(app: &App) -> Group {
    let first = server::primary_environment(app);
    let items = machines(app).into_iter().map(|id| {
        let label = app.environments[&id].label.clone();
        let lead = Lead::Machine(id.clone());
        let to = id.clone();
        let mut item = Item::new(format!("machine:{id}"), label, lead, move |app, tx| {
            push(app, tx, Page::Sources(to.clone()), "");
        })
        .terms(&["environment", "machine", &id])
        .more();
        if first.as_ref() == Some(&id) {
            item.note = Some(t(app, "This device", &[]));
        }
        item
    });
    Group::new("environments", t(app, "Environments", &[]), items.collect())
}

/// Whether a machine has a place for projects made from a name.
pub fn new_projects_root(app: &App, environment: &str) -> Option<String> {
    let root = server::config(app, environment)?.get("newProjectsRoot")?.as_str()?;
    Some(root.to_owned())
}

/// The machine "New project" is for: the open thread's, or the first that can.
pub fn new_project_machine(app: &App) -> Option<EnvironmentId> {
    let here = crate::state::place(app).map(|place| place.environment);
    let can = |id: &EnvironmentId| new_projects_root(app, id).is_some();
    here.filter(can).or_else(|| machines(app).into_iter().find(can))
}

pub fn sources(app: &App, environment: &EnvironmentId) -> Group {
    let t = |text| t(app, text, &[]);
    let mut items = Vec::new();
    let mut add = |key: &str, title, note, icon, terms: &[&str], page: Page, typed: String| {
        let open = move |app: &mut App, tx: &mut Tx| {
            browse::forget(app);
            push(app, tx, page.clone(), &typed);
        };
        let mut item = Item::new(key, t(title), Lead::Icon(icon), open).terms(terms).more();
        item.under = Under::Note(t(note));
        items.push(item);
    };
    if new_projects_root(app, environment).is_some() {
        let page = Page::NewProject(environment.clone());
        let note = "Start a new Git repository from a name";
        let terms = ["create", "empty", "git init", "repository"];
        add("source:new", "New project", note, Icon::FolderGit2, &terms, page, String::new());
    }
    let first = paths::first(&server::settings(app, environment).add_project_base_directory);
    let page = Page::Folder(environment.clone(), Purpose::AddProject);
    let terms = ["browse", "directory", "path", "disk"];
    let note = "Browse a folder on disk";
    add("source:folder", "Local folder", note, Icon::Folder, &terms, page, first);
    let page = Page::Repository(environment.clone(), Source::Url);
    let terms = ["clone", "remote", "repository", "repo", "https", "ssh"];
    let note = "Clone from a remote URL";
    add("source:url", "Git URL", note, Icon::Link, &terms, page, String::new());
    items.extend(clone::sources(app, environment));
    Group::new("sources", t("Sources"), items)
}

/// The project that is that folder already.
fn at_folder(app: &App, environment: &EnvironmentId, folder: &str) -> Option<(Id, bool)> {
    let shell = app.get::<Store>().shell(environment)?;
    let found = shell.projects().find(|project| paths::same(&project.workspace_root, folder))?;
    Some((found.id.clone(), found.archived_at.is_some()))
}

/// What the button of the folder step says.
pub fn folder_label(app: &App, environment: &EnvironmentId, purpose: &Purpose) -> String {
    let missing = browse::exists(app, environment, palette(app).typed()) == Some(false);
    let text = match purpose {
        Purpose::AddProject if missing => "Create & Add",
        Purpose::AddProject => "Add",
        Purpose::Clone(clone) => {
            // A clone makes its own folder. Only the one above can be missing.
            let typed = paths::without_end_slash(palette(app).typed());
            let inside = typed.strip_suffix(clone.folder.as_str());
            let inside = inside.unwrap_or_else(|| paths::split(typed).0);
            match browse::exists(app, environment, inside) {
                Some(false) => "Create & Clone",
                _ => "Clone",
            }
        }
        _ => "Use folder",
    };
    t(app, text, &[])
}

/// Takes the folder that is typed.
pub fn submit_folder(app: &mut App, tx: &mut Tx) {
    let Page::Folder(environment, purpose) = palette(app).page().clone() else { return };
    let typed = palette(app).typed().to_owned();
    use_folder(app, tx, &environment, &purpose, &typed);
}

pub fn use_folder(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    purpose: &Purpose,
    typed: &str,
) {
    if palette(app).working || !connected(app, tx, environment) {
        return;
    }
    let title = match purpose {
        Purpose::AddProject => "Failed to add project",
        Purpose::Clone(_) => "Clone failed",
        _ => "Could not change the folder",
    };
    let folder = match browse::resolve(app, environment, typed) {
        Ok(folder) => folder,
        Err(why) => {
            let title = t(app, title, &[]);
            return toast(app, tx, Toast::error(title).description(why));
        }
    };
    match purpose {
        Purpose::AddProject => add(app, tx, environment, folder),
        Purpose::Clone(clone) => clone::start(app, tx, environment, clone, folder),
        Purpose::Thread(thread) => {
            let branch = app.get::<Store>().thread(thread).and_then(|row| row.branch.clone());
            set_workspace(
                app,
                tx,
                thread,
                branch.as_deref(),
                Some(&folder),
                move |app, tx, done| {
                    if let Err(error) = done {
                        failed(app, tx, title, &error);
                    }
                },
            );
            close(app, tx);
        }
        Purpose::Project(project) => {
            let change = ProjectChange { workspace_root: Some(folder), ..Default::default() };
            update_project(app, tx, environment, project, &change, move |app, tx, done| {
                if let Err(error) = done {
                    failed(app, tx, title, &error);
                }
            });
            close(app, tx);
        }
    }
}

/// Opens the project a folder is, which it becomes first if it was none. The folder comes from
/// outside the palette.
pub fn open_folder(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, folder: String) {
    close(app, tx);
    add(app, tx, environment, folder);
}

fn add(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, folder: String) {
    if let Some((project, archived)) = at_folder(app, environment, &folder) {
        if archived {
            let change = ProjectChange { archived: Some(false), ..Default::default() };
            update_project(app, tx, environment, &project, &change, quiet);
        }
        close(app, tx);
        return open_project(app, tx, environment, &project);
    }
    let visit = palette(app).open.then(|| begin(app));
    let new = NewProject {
        title: paths::name(&folder).to_owned(),
        workspace_root: folder,
        create_folder: true,
        default_model_selection: None,
    };
    // The id is only known once the command is on its way.
    let made = Rc::new(OnceCell::<Id>::new());
    let (home, known) = (environment.clone(), made.clone());
    let id = create_project(app, tx, environment, new, move |app, tx, done| {
        let here = visit.is_none_or(|visit| finish(app, visit));
        match (done, known.get()) {
            (Ok(()), Some(project)) if here => {
                close(app, tx);
                new_thread(app, tx, &home, project);
            }
            (Err(error), _) => failed(app, tx, "Failed to add project", &error),
            _ => {}
        }
    });
    let _: Result<(), Id> = made.set(id);
}

/// The folder name a project gets, as the server makes it.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => slug.push(c),
            _ if !slug.is_empty() && !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    slug.truncate(64);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "project".into() } else { slug.into() }
}

/// "Creates ~/projects/name" for what is typed.
pub fn new_project_summary(app: &App, environment: &EnvironmentId) -> Option<String> {
    let typed = palette(app).typed().trim();
    let root = new_projects_root(app, environment).filter(|_| !typed.is_empty())?;
    let path = paths::join(&root, &slug(typed));
    Some(match crate::search::machine(app, environment) {
        Some(machine) => {
            let words = [("path", (&path).into()), ("environment", (&machine).into())];
            t(app, "Creates {path} on {environment}", &words)
        }
        None => t(app, "Creates {path}", &[("path", (&path).into())]),
    })
}

pub fn new_project_rows(app: &App, environment: &EnvironmentId) -> Vec<Row> {
    let to = Page::Sources(environment.clone());
    let title = t(app, "Add existing project", &[]);
    let mut item = Item::new("existing", title, Lead::Icon(Icon::FolderPlus), move |app, tx| {
        push(app, tx, to.clone(), "");
    })
    .more();
    item.under = Under::Note(t(app, "Open a folder or clone a repository", &[]));
    let mut groups = vec![Group::new("existing", "", vec![item])];
    let options: Vec<_> = machines(app)
        .into_iter()
        .filter_map(|id| {
            let root = new_projects_root(app, &id)?;
            let label = app.environments[&id].label.clone();
            let selected = &id == environment;
            let mut item = Item::new(
                format!("new-on:{id}"),
                label,
                Lead::Machine(id.clone()),
                move |app, tx| {
                    let state = crate::state::palette_mut(app);
                    if let Some(level) = state.levels.last_mut() {
                        level.page = Page::NewProject(id.clone());
                        crate::state::edited(app, tx);
                        tx.focus(crate::state::FIELD, false);
                    }
                },
            )
            .note(root)
            .stays();
            item.trail = selected.then(|| t(app, "Current", &[]));
            Some(item)
        })
        .collect();
    if options.len() > 1 {
        groups.push(Group::new("machines", t(app, "Environments", &[]), options));
    }
    rows(groups)
}

pub fn submit_new_project(app: &mut App, tx: &mut Tx) {
    let Page::NewProject(environment) = palette(app).page().clone() else { return };
    let name = palette(app).typed().trim().to_owned();
    if name.is_empty() || palette(app).working || !connected(app, tx, &environment) {
        return;
    }
    let (home, visit) = (environment.clone(), begin(app));
    let input = json!({ "name": name });
    app.call(&environment, "projects.createNew", input, move |app, tx, answer| {
        let here = finish(app, visit);
        let value = match answer {
            Ok(value) => value,
            Err(error) => return failed(app, tx, "Failed to create project", &error),
        };
        if let Some(why) = value.get("commitError").and_then(Value::as_str) {
            let title = t(app, "Could not make the first commit", &[]);
            toast(app, tx, Toast::error(title).description(why));
        }
        if here {
            close(app, tx);
            new_thread(app, tx, &home, value["projectId"].as_str().unwrap_or_default());
        }
    });
}

/// The system's own folder window, for this machine's files.
pub fn pick_on_disk(app: &mut App, tx: &mut Tx) {
    let Page::Folder(environment, purpose) = palette(app).page().clone() else { return };
    let title = t(app, "Choose a folder", &[]);
    let visit = palette(app).visit;
    t3_ui::choose_folder(tx, &title, move |app: &mut App, folder: PathBuf, tx: &mut Tx| {
        if palette(app).open && palette(app).visit == visit {
            use_folder(app, tx, &environment, &purpose, &folder.to_string_lossy());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slugs_match_the_folder_the_server_makes() {
        assert_eq!(slug("My  App!"), "my-app");
        assert_eq!(slug("--"), "project");
        assert_eq!(slug("a/b.c"), "a-b-c");
    }
}
