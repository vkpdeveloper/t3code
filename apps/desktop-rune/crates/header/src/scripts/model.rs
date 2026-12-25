//! Which scripts a project has, and how a change to one affects the others.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::server::{self, ServerSettings};
use t3_store::{Id, Project, ProjectScript, ScriptIcon, Store};

/// The setting that holds a project's own scripts, by wire name.
pub const SETTING: &str = "defaultProjectScripts";
/// Commands are `script.<id>.run`, and the server refuses a longer id.
const MAX_ID: usize = 24;

fn read(scripts: &Value) -> Vec<ProjectScript> {
    let scripts = scripts.as_array().into_iter().flatten();
    scripts.filter_map(|script| ProjectScript::deserialize(script).ok()).collect()
}

fn defaults(settings: &ServerSettings) -> Vec<ProjectScript> {
    read(&json!(settings.default_project_scripts))
}

fn resolve(settings: &ServerSettings, project: &Project) -> Vec<ProjectScript> {
    let own = settings.project_settings_overrides.get(&*project.id);
    if let Some(own) = own.and_then(|own| own.get(SETTING)) {
        return read(own);
    }
    if !settings.project_settings_folded && !project.scripts.is_empty() {
        return project.scripts.clone();
    }
    defaults(settings)
}

pub fn of_project(app: &App, environment: &str, project: &Project) -> Vec<ProjectScript> {
    resolve(server::settings(app, environment), project)
}

/// Shortcuts go by script id across a whole environment, so a new id avoids every project's.
pub fn ids_in_use(app: &App, environment: &str) -> Vec<Id> {
    let settings = server::settings(app, environment);
    let own = settings.project_settings_overrides.values().filter_map(|own| own.get(SETTING));
    let shell = app.get::<Store>().shell(environment);
    let projects = shell.into_iter().flat_map(|shell| shell.projects());
    own.flat_map(read)
        .chain(defaults(settings))
        .chain(projects.flat_map(|project| resolve(settings, project)))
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

/// The one on the button: what was run last, else the first that does not run by itself.
pub fn primary<'a>(
    scripts: &'a [ProjectScript],
    last_run: Option<&str>,
) -> Option<&'a ProjectScript> {
    let on_settle = |script: &ProjectScript| script.run_on_settle == Some(true);
    let last = scripts.iter().find(|script| Some(&*script.id) == last_run);
    last.or_else(|| scripts.iter().find(|it| !it.run_on_worktree_create && !on_settle(it)))
        .or_else(|| scripts.iter().find(|it| !on_settle(it)))
}

/// Adds the script, or puts it in place of the one with its id. One script runs on setup and one
/// on settle, so those that had the role it claims lose it.
pub fn with_saved(mut scripts: Vec<ProjectScript>, saved: ProjectScript) -> Vec<ProjectScript> {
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

/// A script of the repository's `t3.json`, offered until the project has it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileScript {
    pub name: String,
    pub command: String,
    pub icon: ScriptIcon,
    pub run_on_worktree_create: bool,
    pub run_on_settle: bool,
    pub stop_on_settle: bool,
    #[serde(rename = "async")]
    pub in_background: bool,
    pub preview_url: Option<String>,
    pub auto_open_preview: bool,
}

impl Default for FileScript {
    fn default() -> Self {
        Self {
            name: String::new(),
            command: String::new(),
            icon: ScriptIcon::Play,
            run_on_worktree_create: false,
            run_on_settle: false,
            stop_on_settle: false,
            in_background: true,
            preview_url: None,
            auto_open_preview: false,
        }
    }
}

impl FileScript {
    pub fn into_script(self, id: Id) -> ProjectScript {
        let preview_url = self.preview_url.filter(|url| !url.trim().is_empty());
        ProjectScript {
            id,
            name: self.name,
            command: self.command,
            icon: self.icon,
            run_on_worktree_create: self.run_on_worktree_create,
            run_on_settle: self.run_on_settle.then_some(true),
            stop_on_settle: self.stop_on_settle.then_some(true),
            in_background: (self.run_on_worktree_create && !self.in_background).then_some(false),
            auto_open_preview: preview_url.is_some().then_some(self.auto_open_preview),
            preview_url,
        }
    }
}

/// The scripts in a `t3.json`. People write it by hand, so comments and trailing commas are fine.
pub fn read_file(contents: &str) -> Vec<FileScript> {
    let Ok(file) = serde_json::from_str::<Value>(&plain_json(contents)) else {
        return Vec::new();
    };
    let scripts = file["scripts"].as_array().into_iter().flatten().take(50);
    let scripts = scripts.filter_map(|script| FileScript::deserialize(script).ok());
    let trimmed = scripts.map(|mut script| {
        script.name = script.name.trim().into();
        script.command = script.command.trim().into();
        script
    });
    trimmed.filter(|script| !script.name.is_empty() && !script.command.is_empty()).collect()
}

/// Those the project does not have yet, by command or by name.
pub fn importable(file: &[FileScript], scripts: &[ProjectScript]) -> Vec<FileScript> {
    let has = |wanted: &FileScript| {
        scripts.iter().any(|script| {
            script.command.trim() == wanted.command
                || script.name.trim().to_lowercase() == wanted.name.to_lowercase()
        })
    };
    file.iter().filter(|script| !has(script)).cloned().collect()
}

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

    fn script(id: &str) -> ProjectScript {
        ProjectScript { id: id.into(), name: id.into(), command: id.into(), ..Default::default() }
    }

    #[test]
    fn ids_are_short_and_never_repeat() {
        let taken: Vec<Id> = vec!["test".into(), "test-2".into()];
        assert_eq!(&*next_id("  Run it: all! ", &taken), "run-it-all");
        assert_eq!(&*next_id("Test", &taken), "test-3");
        assert_eq!(&*next_id("日本", &taken), "script");
        let long = next_id("abcdefghijklmnopqrstuvwxyz", &[]);
        assert_eq!(&*long, "abcdefghijklmnopqrstuvwx");
        assert_eq!(&*next_id("abcdefghijklmnopqrstuvwxyz", &[long]), "abcdefghijklmnopqrstuv-2");
    }

    #[test]
    fn saving_a_setup_script_takes_the_role_from_the_other_one() {
        let setup = ProjectScript { run_on_worktree_create: true, ..script("a") };
        let settle = ProjectScript { run_on_settle: Some(true), ..script("b") };
        let saved = ProjectScript { run_on_worktree_create: true, ..script("c") };
        let scripts = with_saved(vec![setup, settle.clone()], saved.clone());
        assert_eq!(scripts, [script("a"), settle, saved]);
    }

    #[test]
    fn the_button_has_the_last_run_or_an_ordinary_script() {
        let setup = ProjectScript { run_on_worktree_create: true, ..script("a") };
        let settle = ProjectScript { run_on_settle: Some(true), ..script("b") };
        let all = [settle.clone(), setup, script("c")];
        assert_eq!(primary(&all, None).map(|it| &*it.id), Some("c"));
        assert_eq!(primary(&all, Some("a")).map(|it| &*it.id), Some("a"));
        assert_eq!(primary(&all[..2], Some("gone")).map(|it| &*it.id), Some("a"));
        assert_eq!(primary(&[settle], None), None);
    }

    #[test]
    fn the_project_file_may_have_comments_and_trailing_commas() {
        let file = read_file(
            r#"{ // shared
              "scripts": [
                { "name": " Dev ", "command": "bun dev // not a comment", "icon": "play", },
                { "name": "Build", "command": "bun run build" /* slow */ },
                { "name": "", "command": "x" },
              ],
            }"#,
        );
        assert_eq!(file.len(), 2);
        assert_eq!((&*file[0].name, &*file[0].command), ("Dev", "bun dev // not a comment"));
        let have = ProjectScript { name: "BUILD".into(), command: "make".into(), ..script("b") };
        assert_eq!(importable(&file, &[have]), file[..1]);
    }
}
