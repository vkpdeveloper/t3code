//! Writing a project's scripts, and the shortcuts that run them.

use rune::{Chord, Tx};
use serde_json::{Map, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{keys, server};
use t3_store::{Id, ProjectScript, Store};
use t3_ui::{Toast, toast};

use super::model::{self, FileScript};

fn scripts(app: &App, environment: &str, project: &str) -> Option<Vec<ProjectScript>> {
    let project = app.get::<Store>().project(environment, project)?;
    Some(model::of_project(app, environment, project))
}

fn write(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    scripts: &[ProjectScript],
) {
    if server::capability(app, environment, "projectSettingsOverrides") {
        server::update(app, tx, environment, |settings| {
            let own = settings.project_settings_overrides.entry(project.to_string());
            own.or_default().insert(model::SETTING.into(), json!(scripts));
        });
    } else {
        let own = json!({ &**project: scripts });
        let patch = Map::from_iter([("projectScriptOverrides".to_owned(), own)]);
        server::patch(app, tx, environment, patch);
    }
}

pub fn save(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    script: ProjectScript,
    chord: Option<Chord>,
) {
    let Some(before) = scripts(app, environment, project) else { return };
    let command = super::command(&script);
    write(app, tx, environment, project, &model::with_saved(before, script));
    bind(app, tx, &command, chord);
}

pub fn delete(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, project: &Id, script: &Id) {
    let Some(mut left) = scripts(app, environment, project) else { return };
    left.retain(|other| other.id != *script);
    write(app, tx, environment, project, &left);
    // Another project may have the same script, and then its shortcut stays.
    if !model::ids_in_use(app, environment).contains(script) {
        bind(app, tx, &format!("script.{script}.run"), None);
    }
}

pub fn import(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    script: &FileScript,
) {
    let id = model::next_id(&script.name, &model::ids_in_use(app, environment));
    let Some(before) = scripts(app, environment, project) else {
        let title = t3_prefs::t!(app, "Failed to import {name}.", name = script.name.clone());
        return toast(app, tx, Toast::error(title));
    };
    let script = script.clone().into_script(id);
    write(app, tx, environment, project, &model::with_saved(before, script));
}

/// The plain shortcut of a script. One with a condition was written by hand and is left alone.
pub fn binding(app: &App, command: &str) -> Option<keys::Binding> {
    let bindings = keys::bindings(app);
    let mine = |it: &&keys::Binding| &*it.command == command && it.when.is_none();
    bindings.iter().rev().find(mine).cloned()
}

fn bind(app: &mut App, tx: &mut Tx, command: &str, chord: Option<Chord>) {
    let old = binding(app, command);
    match (chord, &old) {
        (Some(chord), old) if old.as_ref().is_none_or(|old| old.chord != chord) => {
            let new = keys::Binding { command: command.into(), chord, when: None };
            keys::save(app, tx, &new, old.as_ref());
        }
        (None, Some(old)) => keys::remove(app, tx, old),
        _ => {}
    }
}
