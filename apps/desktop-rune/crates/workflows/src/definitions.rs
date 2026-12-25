//! The files that define a server's workflows: what is on its disk, and the draft in the editor.

use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::t;
use t3_ui::{Confirm, confirm};

use crate::workflows::{change, state};

/// What a file that is not on disk yet starts as.
const NEW: &str = r#"const { workflow, step, agent, ask, stop } = T3;

workflow(
  "my-workflow",
  { version: 1, payload: Schema.Struct({}) },
  Effect.fn(function* () {
    // yield* agent("first", { project: "/path/to/project", brief: "What to do." });
  }),
);
"#;

#[derive(Clone, Debug, Deserialize)]
pub struct Problem {
    pub message: String,
    pub line: Option<u32>,
}

impl Problem {
    fn of(error: &RpcError) -> Vec<Self> {
        vec![Self { message: error.to_string(), line: None }]
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct File {
    pub name: String,
    pub source: String,
    #[serde(default)]
    pub workflows: Vec<String>,
    #[serde(default)]
    pub problems: Vec<Problem>,
}

/// What the server's folder holds.
#[derive(Clone, Debug, Deserialize)]
pub struct Folder {
    pub directory: String,
    /// The server is set to one file, so none can be added or deleted.
    #[serde(default)]
    pub single: bool,
    pub files: Vec<File>,
    /// Why the files do not work together, when each alone does.
    #[serde(default)]
    pub problems: Vec<Problem>,
}

/// The answer to a save or a delete: whether it happened, and what is wrong with it.
#[derive(Deserialize)]
struct Written {
    changed: bool,
    #[serde(default)]
    problems: Vec<Problem>,
}

pub struct Definitions {
    pub environment: EnvironmentId,
    pub folder: Option<Folder>,
    pub error: Option<String>,
    /// The revision of the runs' list this folder was read for.
    read: Option<Value>,
    pub open: Option<Draft>,
    /// The file to open once the folder is read.
    wanted: Option<String>,
    /// The name being typed for a new file.
    pub naming: Option<TextEdit>,
    /// What the last delete said.
    pub refusal: Option<Refusal>,
}

pub struct Refusal {
    /// The file it is about, or None on the list once the file is gone.
    pub at: Option<String>,
    pub problems: Vec<Problem>,
}

/// The open file.
pub struct Draft {
    pub name: String,
    pub edit: TextEdit,
    /// The text the draft started from, None for a file that is not on disk yet.
    baseline: Option<String>,
    /// The file on disk as this editor last took note of it.
    seen: Option<String>,
    /// The disk moved on under the person's edits. Each change has its own number.
    pub stale: Option<u32>,
    changes: u32,
    pub problems: Vec<Problem>,
    /// The last save wrote the file, so its problems are why it does not run.
    pub written: bool,
    pub failure: Option<String>,
    /// The text a save on its way is writing.
    pub saving: Option<String>,
    pub deleting: bool,
    pub saved: bool,
}

#[derive(Debug, PartialEq)]
enum OnDisk {
    Follow,
    Stale,
    Settle,
    Ignore,
}

/// What a new version of the file on disk means for an editor holding `baseline`. One that lands
/// while a save is out is never the save's own unless it is the saved text itself.
fn on_disk(source: &str, baseline: &str, dirty: bool, saving: Option<&str>) -> OnDisk {
    match (saving, source == baseline) {
        (Some(saving), _) if saving == source => OnDisk::Ignore,
        (Some(_), _) => OnDisk::Stale,
        (None, true) if dirty => OnDisk::Settle,
        (None, true) => OnDisk::Ignore,
        (None, false) if dirty => OnDisk::Stale,
        (None, false) => OnDisk::Follow,
    }
}

fn same(a: &str, b: &str) -> bool {
    a.lines().eq(b.lines()) && a.ends_with(['\n', '\r']) == b.ends_with(['\n', '\r'])
}

impl Draft {
    fn new(name: String, file: Option<&File>) -> Self {
        let source = file.map(|file| file.source.clone());
        Self {
            name,
            edit: TextEdit::new(source.as_deref().unwrap_or(NEW)),
            baseline: source.clone(),
            seen: source,
            stale: None,
            changes: 0,
            problems: Vec::new(),
            written: false,
            failure: None,
            saving: None,
            deleting: false,
            saved: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.baseline.as_deref().is_some_and(|baseline| same(&self.edit.text, baseline))
    }

    /// Takes up the file as it is on disk.
    fn adopt(&mut self) {
        let source = self.seen.clone();
        *self = Self {
            edit: TextEdit::new(source.as_deref().unwrap_or(NEW)),
            baseline: source,
            changes: self.changes,
            ..Self::new(self.name.clone(), None)
        };
        self.seen.clone_from(&self.baseline);
    }

    fn disk(&mut self, file: Option<&File>) {
        let source = file.map(|file| &file.source);
        if source == self.seen.as_ref() {
            return;
        }
        self.seen = source.cloned();
        let (text, baseline) = (source.map(String::as_str), self.baseline.as_deref());
        let (text, baseline) = (text.unwrap_or_default(), baseline.unwrap_or_default());
        match on_disk(text, baseline, self.is_dirty(), self.saving.as_deref()) {
            OnDisk::Stale => {
                self.changes += 1;
                self.stale = Some(self.changes);
            }
            OnDisk::Settle => self.stale = None,
            OnDisk::Follow => self.adopt(),
            OnDisk::Ignore => {}
        }
    }
}

impl Definitions {
    pub fn file(&self) -> Option<&File> {
        let open = self.open.as_ref()?;
        self.folder.as_ref()?.files.iter().find(|file| file.name == open.name)
    }
}

fn definitions(app: &mut App) -> Option<&mut Definitions> {
    change(app).definitions.as_mut()
}

fn draft(app: &mut App) -> Option<&mut Draft> {
    definitions(app)?.open.as_mut()
}

/// Shows the files of `environment`.
pub fn show(app: &mut App, tx: &mut Tx, environment: EnvironmentId) {
    change(app).definitions = Some(Definitions {
        environment,
        folder: None,
        error: None,
        read: None,
        open: None,
        wanted: None,
        naming: None,
        refusal: None,
    });
    read(app);
    // The button that opened this is gone, and the focus with it would land on a neighbour.
    tx.blur();
    tx.animated();
}

/// Opens a file once the folder it is in has been read.
pub fn open_when_read(app: &mut App, name: String) {
    if let Some(open) = definitions(app) {
        open.wanted = Some(name);
    }
}

/// Reads the folder again when what runs has changed since.
pub fn refresh(app: &mut App, _: &mut Tx) {
    let page = state(app);
    let Some(open) = &page.definitions else { return };
    let server = page.server.as_ref().filter(|server| server.id == open.environment);
    let definition = server.and_then(|server| server.runs.as_ref()?.definition.as_ref());
    let Some(revision) = definition.map(|definition| definition.revision.clone()) else { return };
    if open.read.as_ref() != Some(&revision) {
        if let Some(open) = definitions(app) {
            open.read = Some(revision);
        }
        read(app);
    }
}

pub fn read(app: &mut App) {
    let Some(open) = &state(app).definitions else { return };
    let environment = open.environment.clone();
    let from = environment.clone();
    app.call(&environment, "workflows.getDefinition", json!({}), move |app, tx, result| {
        let Some(open) = definitions(app).filter(|open| open.environment == from) else { return };
        match result.map(serde_json::from_value::<Folder>) {
            Ok(Ok(folder)) => {
                if let Some(draft) = &mut open.open {
                    let file = folder.files.iter().find(|file| file.name == draft.name);
                    draft.disk(file);
                    // Why a saved file did not run is old news once the server loads it.
                    if draft.written && file.is_some_and(|file| file.problems.is_empty()) {
                        draft.problems.clear();
                    }
                }
                (open.folder, open.error) = (Some(folder), None);
                if let Some(name) = open.wanted.take() {
                    self::open(app, tx, name);
                }
            }
            Ok(Err(error)) => open.error = Some(error.to_string()),
            Err(error) => open.error = Some(error.to_string()),
        }
        tx.animated();
    });
}

/// Opens a file, or starts one that exists once it is saved.
pub fn open(app: &mut App, tx: &mut Tx, name: String) {
    if let Some(open) = definitions(app) {
        let files = open.folder.iter().flat_map(|folder| &folder.files);
        let file = files.into_iter().find(|file| file.name == name);
        open.open = Some(Draft::new(name, file));
        (open.naming, open.refusal) = (None, None);
        tx.animated();
    }
}

pub fn create(app: &mut App, tx: &mut Tx) {
    let naming = definitions(app).and_then(|open| open.naming.as_ref());
    let wanted = naming.map(|name| name.text.trim().to_owned()).unwrap_or_default();
    if wanted.is_empty() {
        return;
    }
    let known = [".ts", ".mts", ".js", ".mjs"].iter().any(|end| wanted.ends_with(end));
    open(app, tx, if known { wanted } else { format!("{wanted}.ts") });
}

/// Does `then`, after asking when that would lose a draft.
pub fn leave(app: &mut App, tx: &mut Tx, then: impl Fn(&mut App, &mut Tx) + 'static) {
    if !draft(app).is_some_and(|draft| draft.is_dirty()) {
        return then(app, tx);
    }
    let asked = t(app, "Leave without saving? Your changes to this file are lost.", &[]);
    let question = Confirm::new(asked).action(t(app, "Discard", &[])).danger().on_confirm(then);
    confirm(app, tx, question);
}

pub fn close_file(app: &mut App, tx: &mut Tx) {
    if let Some(open) = definitions(app) {
        open.open = None;
        tx.animated();
    }
}

pub fn close(app: &mut App, tx: &mut Tx) {
    change(app).definitions = None;
    tx.animated();
    tx.focus(crate::workflows::LIST, false);
}

/// Drops the draft for what is on disk.
pub fn reload(app: &mut App, tx: &mut Tx) {
    if let Some(draft) = draft(app).filter(|draft| draft.saving.is_none()) {
        draft.adopt();
        tx.animated();
    }
}

/// Undoing every edit over a change on disk leaves nothing of the person's own, so the editor
/// takes up the file as it is now.
pub fn edited(app: &mut App, _: &mut Tx) {
    if let Some(draft) = draft(app)
        && draft.stale.is_some()
        && draft.saving.is_none()
        && !draft.is_dirty()
    {
        draft.adopt();
    }
}

pub fn save(app: &mut App, tx: &mut Tx) {
    let Some(environment) = definitions(app).map(|open| open.environment.clone()) else { return };
    if !crate::common::is_connected(app, &environment) {
        return;
    }
    let ready = |draft: &&mut Draft| draft.is_dirty() && draft.saving.is_none() && !draft.deleting;
    let Some(draft) = draft(app).filter(ready) else { return };
    let text = draft.edit.text.to_string();
    // Saving over a change that was already shown is a choice. One that lands meanwhile is not.
    let overwrote = draft.stale;
    (draft.saving, draft.failure) = (Some(text.clone()), None);
    let name = draft.name.clone();
    // The button just pressed is off until there is something new to save.
    tx.focus(format!("workflow-file-{name}"), false);
    tx.animated();
    let payload = json!({ "name": name, "source": text });
    app.call(&environment, "workflows.saveDefinition", payload, move |app, tx, result| {
        let Some(draft) = self::draft(app).filter(|draft| draft.name == name) else { return };
        draft.saving = None;
        tx.animated();
        match result.map(serde_json::from_value::<Written>) {
            Ok(Ok(written)) => {
                (draft.problems, draft.written) = (written.problems, written.changed);
                if written.changed {
                    draft.baseline = Some(text);
                    draft.saved = true;
                    if draft.stale == overwrote {
                        draft.stale = None;
                    }
                }
                read(app);
            }
            Ok(Err(error)) => draft.failure = Some(error.to_string()),
            Err(error) => draft.failure = Some(error.to_string()),
        }
    });
}

/// Asks first, then takes the open file away.
pub fn delete(app: &mut App, tx: &mut Tx) {
    let Some((environment, name)) = definitions(app)
        .and_then(|open| Some((open.environment.clone(), open.open.as_ref()?.name.clone())))
    else {
        return;
    };
    let asked = t(
        app,
        "Delete {file}? The workflows it defines can no longer be started.",
        &[("file", (&name).into())],
    );
    let question =
        Confirm::new(asked).action(t(app, "Delete", &[])).danger().on_confirm(move |app, tx| {
            if let Some(draft) = draft(app) {
                draft.deleting = true;
            }
            tx.animated();
            let target = name.clone();
            let payload = json!({ "name": name });
            app.call(
                &environment,
                "workflows.deleteDefinition",
                payload,
                move |app, tx, result| {
                    deleted(app, tx, target, result);
                },
            );
        });
    confirm(app, tx, question);
}

fn deleted(app: &mut App, tx: &mut Tx, name: String, result: Result<Value, RpcError>) {
    let Some(open) = definitions(app) else { return };
    let (gone, problems) = match result.map(serde_json::from_value::<Written>) {
        Ok(Ok(written)) => (written.changed, written.problems),
        Ok(Err(error)) => (false, vec![Problem { message: error.to_string(), line: None }]),
        Err(error) => (false, Problem::of(&error)),
    };
    let here = open.open.as_ref().is_some_and(|draft| draft.name == name);
    if let Some(draft) = open.open.as_mut().filter(|_| here) {
        draft.deleting = false;
    }
    if gone && here {
        open.open = None;
    }
    let at = (!gone).then_some(name);
    open.refusal = (!problems.is_empty()).then_some(Refusal { at, problems });
    tx.animated();
    read(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(source: &str) -> File {
        File { name: "a.ts".into(), source: source.into(), workflows: vec![], problems: vec![] }
    }

    #[test]
    fn a_change_on_disk_never_replaces_a_draft() {
        assert_eq!(on_disk("new", "old", false, None), OnDisk::Follow);
        assert_eq!(on_disk("new", "old", true, None), OnDisk::Stale);
        assert_eq!(on_disk("old", "old", true, None), OnDisk::Settle);
        assert_eq!(on_disk("mine", "old", true, Some("mine")), OnDisk::Ignore);
        assert_eq!(on_disk("theirs", "old", true, Some("mine")), OnDisk::Stale);
    }

    #[test]
    fn an_editor_follows_its_file_until_someone_types() {
        let mut draft = Draft::new("a.ts".into(), Some(&file("one\n")));
        assert!(!draft.is_dirty() && draft.baseline.is_some());
        draft.disk(Some(&file("two\n")));
        assert_eq!((&*draft.edit.text, draft.is_dirty()), ("two\n", false));
        draft.edit = TextEdit::new("two\r\n");
        assert!(!draft.is_dirty(), "line endings alone are not a change");
        draft.edit = TextEdit::new("mine\n");
        draft.disk(Some(&file("three\n")));
        assert_eq!((&*draft.edit.text, draft.stale), ("mine\n", Some(1)));
        draft.adopt();
        assert_eq!((&*draft.edit.text, draft.stale, draft.is_dirty()), ("three\n", None, false));
        assert!(Draft::new("b.ts".into(), None).is_dirty(), "a new file can be saved as it is");
    }
}
