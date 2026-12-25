//! The scripts of a project or an environment, and those a repository's `t3.json` offers.

use std::collections::HashSet;

use rune::{Chord, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::keys;
use t3_prefs::server::{self, ServerSettings};
use t3_settings_general::scope::Target;
use t3_store::{Id, Project, ProjectScript, ScriptIcon, Store};
use t3_ui::Icon;

use crate::pages::scoped::overridden;

/// The setting that holds them, by wire name.
pub const SETTING: &str = "defaultProjectScripts";
/// Commands are `script.<id>.run`, and the server refuses a longer id.
const MAX_ID: usize = 24;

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

pub fn command(id: &str) -> String {
    format!("script.{id}.run")
}

fn read(scripts: &Value) -> Vec<ProjectScript> {
    let scripts = scripts.as_array().into_iter().flatten();
    scripts.filter_map(|script| ProjectScript::deserialize(script).ok()).collect()
}

fn of_project(settings: &ServerSettings, project: &Project) -> Vec<ProjectScript> {
    let own = settings.project_settings_overrides.get(&*project.id);
    if let Some(own) = own.and_then(|own| own.get(SETTING)) {
        return read(own);
    }
    // Servers that have not moved scripts into the settings yet keep them on the project.
    if !settings.project_settings_folded && !project.scripts.is_empty() {
        return project.scripts.clone();
    }
    read(&json!(settings.default_project_scripts))
}

pub fn of(app: &App, target: &Target) -> Vec<ProjectScript> {
    let settings = server::settings(app, &target.environment);
    let project = target.project.as_ref();
    let project = project.and_then(|id| app.get::<Store>().project(&target.environment, id));
    match project {
        Some(project) => of_project(settings, project),
        None => read(&json!(settings.default_project_scripts)),
    }
}

/// Whether the project has scripts of its own to drop.
pub fn is_own(app: &App, target: &Target) -> bool {
    overridden(app, target, SETTING).is_some()
}

pub fn write(app: &mut App, tx: &mut Tx, target: &Target, scripts: &[ProjectScript]) {
    let scripts = serde_json::from_value(json!(scripts)).unwrap_or_default();
    let change = move |settings: &mut ServerSettings| {
        settings.default_project_scripts = Vec::clone(&scripts);
    };
    match &target.project {
        Some(project) => server::update_project(app, tx, &target.environment, project, change),
        None => server::update(app, tx, &target.environment, change),
    }
}

/// Shortcuts go by script id across a whole environment, so a new id avoids every project's.
pub fn ids_in_use(app: &App, environment: &str) -> Vec<Id> {
    let settings = server::settings(app, environment);
    let own = settings.project_settings_overrides.values().filter_map(|own| own.get(SETTING));
    let shell = app.get::<Store>().shell(environment);
    let projects = shell.into_iter().flat_map(|shell| shell.projects());
    own.flat_map(read)
        .chain(read(&json!(settings.default_project_scripts)))
        .chain(projects.flat_map(|project| of_project(settings, project)))
        .map(|script| script.id)
        .collect()
}

pub fn next_id(name: &str, taken: &[Id]) -> Id {
    let taken: HashSet<&str> = taken.iter().map(|id| &**id).collect();
    let words = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let mut base = words.collect::<Vec<_>>().join("-").to_ascii_lowercase();
    base.truncate(MAX_ID);
    let base = match base.trim_end_matches('-') {
        "" => "script",
        base => base,
    };
    let numbered = (2..).map(|number| {
        let suffix = format!("-{number}");
        format!("{}{suffix}", &base[..base.len().min(MAX_ID - suffix.len())])
    });
    let mut ids = std::iter::once(base.to_owned()).chain(numbered);
    ids.find(|id| !taken.contains(&**id)).unwrap_or_default().into()
}

/// Adds the script, or puts it in place of the one with its id. One script runs on setup and one
/// on settle, so those that had the role it claims lose it.
fn with_saved(mut scripts: Vec<ProjectScript>, saved: ProjectScript) -> Vec<ProjectScript> {
    for script in scripts.iter_mut().filter(|script| script.id != saved.id) {
        if saved.run_on_worktree_create {
            script.run_on_worktree_create = false;
        }
        if saved.run_on_settle == Some(true) && script.run_on_settle == Some(true) {
            script.run_on_settle = Some(false);
        }
    }
    match scripts.iter_mut().find(|script| script.id == saved.id) {
        Some(script) => *script = saved,
        None => scripts.push(saved),
    }
    scripts
}

/// Saves the script on every target and returns its id. One with an empty id is new and gets one.
pub fn save(app: &mut App, tx: &mut Tx, targets: &[Target], mut script: ProjectScript) -> Id {
    if script.id.is_empty() {
        let taken: Vec<Id> =
            targets.iter().flat_map(|target| ids_in_use(app, &target.environment)).collect();
        script.id = next_id(&script.name, &taken);
    }
    let id = script.id.clone();
    for target in targets {
        let scripts = with_saved(of(app, target), script.clone());
        write(app, tx, target, &scripts);
    }
    id
}

pub fn delete(app: &mut App, tx: &mut Tx, targets: &[Target], id: &Id) {
    for target in targets {
        let mut left = of(app, target);
        left.retain(|script| script.id != *id);
        write(app, tx, target, &left);
    }
    // Another project may have the same script, and then its shortcut stays.
    if !targets.iter().any(|target| ids_in_use(app, &target.environment).contains(id)) {
        bind(app, tx, &command(id), None);
    }
}

/// The plain shortcut of a script. One with a condition was written by hand and is left alone.
pub fn binding(app: &App, command: &str) -> Option<keys::Binding> {
    let bindings = keys::bindings(app);
    let mine = |it: &&keys::Binding| &*it.command == command && it.when.is_none();
    bindings.iter().rev().find(mine).cloned()
}

pub fn bind(app: &mut App, tx: &mut Tx, command: &str, chord: Option<Chord>) {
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

/// A script of the repository's `t3.json`, offered until the project has it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileScript {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub icon: ScriptIcon,
    #[serde(default)]
    run_on_worktree_create: bool,
    #[serde(default)]
    run_on_settle: bool,
    #[serde(default)]
    stop_on_settle: bool,
    #[serde(rename = "async")]
    in_background: Option<bool>,
    preview_url: Option<String>,
    #[serde(default)]
    auto_open_preview: bool,
}

impl FileScript {
    pub fn into_script(self) -> ProjectScript {
        let preview_url = self.preview_url.filter(|url| !url.trim().is_empty());
        let wait = self.run_on_worktree_create && self.in_background == Some(false);
        ProjectScript {
            id: Id::from(""),
            name: self.name,
            command: self.command,
            icon: self.icon,
            run_on_worktree_create: self.run_on_worktree_create,
            run_on_settle: self.run_on_settle.then_some(true),
            stop_on_settle: self.stop_on_settle.then_some(true),
            in_background: wait.then_some(false),
            auto_open_preview: preview_url.is_some().then_some(self.auto_open_preview),
            preview_url,
        }
    }
}

/// The scripts in a `t3.json`, or `None` when the app cannot read it.
pub fn read_file(contents: &str) -> Option<Vec<FileScript>> {
    let file: Value = serde_json::from_str(&plain_json(contents)).ok()?;
    let scripts = match file.as_object()?.get("scripts") {
        Some(scripts) => Vec::<FileScript>::deserialize(scripts).ok()?,
        None => Vec::new(),
    };
    let usable = |script: &FileScript| {
        script.icon != ScriptIcon::Unknown
            && !script.name.trim().is_empty()
            && !script.command.trim().is_empty()
    };
    scripts.iter().all(usable).then_some(scripts)
}

/// Those the project does not have yet, by command or by name.
pub fn importable(file: &[FileScript], scripts: &[ProjectScript]) -> Vec<FileScript> {
    let has = |wanted: &FileScript| {
        scripts.iter().any(|script| {
            script.command == wanted.command
                || script.name.to_lowercase() == wanted.name.to_lowercase()
        })
    };
    file.iter().filter(|script| !has(script)).cloned().collect()
}

/// People write the file by hand, so comments and trailing commas are fine.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = rest.next() {
        match (c, rest.peek()) {
            ('\\', _) if quoted => {
                out.push(c);
                out.extend(rest.next());
            }
            ('"', _) => {
                quoted = !quoted;
                out.push(c);
            }
            ('/', Some('/')) if !quoted => while rest.next_if(|c| *c != '\n').is_some() {},
            ('/', Some('*')) if !quoted => {
                rest.next();
                let mut last = ' ';
                for c in rest.by_ref() {
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
            }
            (']' | '}', _) if !quoted => {
                let kept = out.trim_end().len();
                if out[..kept].ends_with(',') {
                    out.truncate(kept - 1);
                }
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_with_comments_reads_and_one_with_a_wrong_icon_does_not() {
        let file = r#"{ "scripts": [ // shared
            { "name": "Dev", "command": "bun dev // x", "icon": "play", },
        ], }"#;
        let scripts = read_file(file).unwrap();
        assert_eq!(scripts[0].command, "bun dev // x");
        assert_eq!(read_file(&file.replace("play", "rocket")), None);
        assert_eq!(read_file("{ oops"), None);
        assert_eq!(read_file("{}"), Some(Vec::new()));
    }
}
