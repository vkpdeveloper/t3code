//! Projects. The server answers with the finished project, and the row follows on the stream.

use rune::Tx;
use serde::Serialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};

use super::{finished, some};
use crate::lanes::{self, Job};
use crate::model::{ModelSelection, ProjectIcon, ProjectScript, TrackedFolder};
use crate::wire::{Id, new_id};
use crate::{Done, Store};

fn mutate(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    kind: &str,
    fields: Value,
    done: impl Done,
) {
    let mut payload = json!({ "type": kind, "commandId": new_id(), "projectId": project });
    if let (Value::Object(payload), Value::Object(fields)) = (&mut payload, fields) {
        payload.extend(fields);
    }
    let job = Job::new("projects.mutate", payload, finished(done));
    lanes::push(app, tx, (environment.clone(), project.clone()), job);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewProject {
    pub title: String,
    /// An absolute path on the server.
    pub workspace_root: String,
    /// Makes the folder when it is missing, instead of refusing.
    pub create_folder: bool,
    pub default_model_selection: Option<ModelSelection>,
}

/// Adds a project and returns its id.
pub fn create_project(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    new: NewProject,
    done: impl Done,
) -> Id {
    let id = new_id();
    let fields = some(json!({
        "title": new.title,
        "workspaceRoot": new.workspace_root,
        "createWorkspaceRootIfMissing": new.create_folder.then_some(true),
        "defaultModelSelection": new.default_model_selection,
    }));
    mutate(app, tx, environment, &id, "project.create", fields, done);
    id
}

/// What to change about a project. None leaves a field alone; `Some(None)` clears it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectChange {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model_selection: Option<Option<ModelSelection>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_pull: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_icon: Option<Option<ProjectIcon>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub favicon_path: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_thread_env_mode: Option<Option<Id>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scripts: Option<Vec<ProjectScript>>,
    /// Replaces the whole list. Prefer the two below, which cannot undo someone else's change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracked_folders: Option<Vec<TrackedFolder>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_folders: Option<Vec<TrackedFolder>>,
    /// Paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untrack_folders: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

pub fn update_project(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    change: &ProjectChange,
    done: impl Done,
) {
    mutate(app, tx, environment, project, "project.update", json!(change), done);
}

/// The threads someone agreed to delete along with a project.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfirmedThreads {
    pub threads: Vec<Id>,
    /// [`crate::Shell::sequence`] when they were counted.
    pub sequence: u64,
}

impl Store {
    /// Every thread of a project as of now, for asking before [`delete_project`].
    pub fn threads_to_confirm(&self, environment: &str, project: &str) -> Option<ConfirmedThreads> {
        let shell = self.shell(environment)?;
        let mine = shell.threads().filter(|thread| &*thread.project_id == project);
        Some(ConfirmedThreads {
            threads: mine.map(|thread| thread.id.clone()).collect(),
            sequence: shell.sequence(),
        })
    }
}

/// Removes a project from the app; its folder stays. The server refuses one that has threads
/// unless they were `confirmed`, and also when it has gained or changed any since.
pub fn delete_project(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    confirmed: Option<&ConfirmedThreads>,
    done: impl Done,
) {
    let fields = some(json!({
        "force": confirmed.map(|_| true),
        "expectedThreadIds": confirmed.map(|it| &it.threads),
        "snapshotSequence": confirmed.map(|it| it.sequence),
    }));
    mutate(app, tx, environment, project, "project.delete", fields, done);
}
