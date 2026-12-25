//! A project's scripts: the button that runs one, the menu of all of them, and their editor.

pub mod editor;
pub mod model;
mod run;
mod save;

use std::collections::HashMap;

use rune::{El, Tx, row};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{keys, t, ui_state};
use t3_store::{Id, Project, ProjectScript, ScriptIcon};
use t3_ui::{Icon, Menu, MenuItem, Placement, icon, menu, status_dot};

use crate::{Header, Width, current, shortcut, thread_and_project, tools};
use model::FileScript;
pub use run::run;

type ProjectKey = (EnvironmentId, Id);

#[derive(Default)]
pub struct Scripts {
    /// What each project's `t3.json` offers.
    files: HashMap<ProjectKey, Vec<FileScript>>,
    terminals: run::Terminals,
    editor: Option<editor::Editor>,
}

pub fn register(app: &mut App) {
    run::register(app);
    editor::register(app);
    app.on::<keys::RunScript>(|app, tx, wanted| {
        let Some(thread) = current(app).cloned() else { return };
        if thread.environment != wanted.environment {
            return;
        }
        let Some((_, project)) = thread_and_project(app, &thread) else { return };
        let scripts = model::of_project(app, &thread.environment, project);
        if let Some(script) = scripts.iter().find(|script| *script.id == *wanted.script) {
            run(app, tx, &thread, script);
        }
    });
}

fn last_run_key(project: &str) -> String {
    format!("header.last-script.{project}")
}

pub fn glyph(icon: ScriptIcon) -> Icon {
    match icon {
        ScriptIcon::Test => Icon::FlaskConical,
        ScriptIcon::Lint => Icon::ListChecks,
        ScriptIcon::Configure => Icon::Wrench,
        ScriptIcon::Build => Icon::Hammer,
        ScriptIcon::Debug => Icon::Bug,
        ScriptIcon::Play | ScriptIcon::Unknown => Icon::Play,
    }
}

fn command(script: &ProjectScript) -> String {
    format!("script.{}.run", script.id)
}

/// The script's icon, with a dot on it while the script runs.
fn mark(app: &App, thread: &ThreadRef, script: &ProjectScript, size: f32) -> El {
    let running = run::is_running(app, thread, &script.id);
    let dot = row().absolute(size - 4.0, size - 5.0).child(status_dot(app.colors.success, 6.0));
    let glyph = icon(glyph(script.icon), size).color(app.colors.text_muted);
    row().size(size, size).child(glyph).children(running.then_some(dot.key("running")))
}

pub fn control(
    app: &App,
    key: &str,
    thread: &ThreadRef,
    project: &Project,
    scripts: &[ProjectScript],
    width: Width,
) -> El {
    let load = {
        let (environment, project) = (thread.environment.clone(), project.clone());
        move |app: &mut App, _: &mut Tx| load_file(app, &environment, &project)
    };
    let last: Option<String> = ui_state::get(app, &last_run_key(&project.id));
    let fill_menu =
        |menu: Menu| fill(app, menu.placement(Placement::BottomEnd), thread, project, scripts);
    let control = if let Some(script) = model::primary(scripts, last.as_deref()) {
        let (reference, wanted) = (thread.clone(), script.clone());
        let named = width == Width::Wide;
        let tip = t3_prefs::t!(app, "Run {name}", name = script.name.clone());
        let main = tools::button(script.name.clone(), named, mark(app, thread, script, 14.0))
            .key("run-script")
            .tooltip(tip.clone())
            .shortcut(shortcut(app, &command(script)))
            .on_press(move |app, tx| run(app, tx, &reference, &wanted))
            .build(app)
            .label(tip)
            .max_w(150.0);
        let chevron = tools::chevron(app, t(app, "Script actions", &[]));
        tools::split(main, menu(app, key, chevron, fill_menu))
    } else {
        let (label, glyph) =
            if scripts.is_empty() && importable(app, thread, project, scripts).is_empty() {
                ("Add action", Icon::Plus)
            } else {
                ("Actions", Icon::Wrench)
            };
        let glyph_el = icon(glyph, 14.0).color(app.colors.text_muted);
        let button = tools::button(t(app, label, &[]), false, glyph_el).tooltip(t(app, label, &[]));
        if glyph == Icon::Plus {
            let (environment, project) = (thread.environment.clone(), project.id.clone());
            button
                .key("add-script")
                .on_press(move |app, tx| editor::open(app, tx, &environment, &project, None))
                .build(app)
        } else {
            menu(app, key, button.build(app), fill_menu)
        }
    };
    // Keyed by project, so another project's file is read when its thread opens.
    row().key(format!("scripts-{}", project.id)).on_mount(load).child(control)
}

fn importable(
    app: &App,
    thread: &ThreadRef,
    project: &Project,
    scripts: &[ProjectScript],
) -> Vec<FileScript> {
    let files = &app.get::<Header>().scripts.files;
    let file = files.get(&(thread.environment.clone(), project.id.clone()));
    file.map(|file| model::importable(file, scripts)).unwrap_or_default()
}

fn full_name(app: &App, script: &ProjectScript) -> String {
    let name = script.name.clone();
    match (script.run_on_worktree_create, script.run_on_settle == Some(true)) {
        (true, true) => t3_prefs::t!(app, "{name} (setup, on settle)", name = name),
        (true, false) => t3_prefs::t!(app, "{name} (setup)", name = name),
        (false, true) => t3_prefs::t!(app, "{name} (on settle)", name = name),
        (false, false) => name,
    }
}

pub fn fill(
    app: &App,
    menu: Menu,
    thread: &ThreadRef,
    project: &Project,
    scripts: &[ProjectScript],
) -> Menu {
    let (environment, id) = (&thread.environment, &project.id);
    let runs = scripts.iter().map(|script| {
        let (reference, wanted) = (thread.clone(), script.clone());
        MenuItem::new(full_name(app, script))
            .key(format!("run-{}", script.id))
            .lead(mark(app, thread, script, 14.0))
            .shortcut(shortcut(app, &command(script)))
            .on_select(move |app, tx| run(app, tx, &reference, &wanted))
    });
    let edits = scripts.iter().map(|script| {
        let (environment, id, wanted) = (environment.clone(), id.clone(), script.clone());
        MenuItem::new(script.name.clone())
            .key(format!("edit-{}", script.id))
            .icon(glyph(script.icon))
            .on_select(move |app, tx| editor::open(app, tx, &environment, &id, Some(&wanted)))
    });
    let mut menu = menu.min_width(200.0).items(runs);
    if !scripts.is_empty() {
        menu = menu.separator();
    }
    let found = importable(app, thread, project, scripts);
    if !found.is_empty() {
        menu = menu.label(t(app, "From t3.json", &[]));
        menu = menu.items(found.into_iter().map(|script| {
            let (environment, id) = (environment.clone(), id.clone());
            MenuItem::new(script.name.clone())
                .key(format!("import-{}", script.name))
                .icon(Icon::Download)
                .on_select(move |app, tx| save::import(app, tx, &environment, &id, &script))
        }));
        menu = menu.separator();
    }
    if !scripts.is_empty() {
        let edit = MenuItem::new(t(app, "Edit action", &[])).icon(Icon::Pencil);
        menu = menu.item(edit.submenu(|menu| menu.items(edits)));
    }
    let (environment, id) = (environment.clone(), id.clone());
    menu.item(
        MenuItem::new(t(app, "Add action", &[]))
            .icon(Icon::Plus)
            .on_select(move |app, tx| editor::open(app, tx, &environment, &id, None)),
    )
}

/// Reads the scripts the repository offers. A project without a `t3.json` offers none.
fn load_file(app: &mut App, environment: &EnvironmentId, project: &Project) {
    let key = (environment.clone(), project.id.clone());
    let wanted = json!({
        "cwd": project.workspace_root,
        "relativePath": "t3.json",
        "allowMissing": true,
    });
    app.call(environment, "projects.readFile", wanted, move |app, tx, reply| {
        let file = reply.as_ref().ok().and_then(|file| file["contents"].as_str());
        let found = file.map(model::read_file).unwrap_or_default();
        let files = &mut app.get_mut::<Header>().scripts.files;
        if files.insert(key, found.clone()).unwrap_or_default() != found {
            tx.animated();
        }
    });
}

fn text_of<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}
