//! New threads: launched with a first message, forked, and merged back.

use rune::Tx;
use serde::Serialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError, ThreadRef};

use super::messages::show_sending;
use super::{DISPATCH, NewMessage, SendingMessage, finished, some};
use crate::Done;
use crate::lanes::{self, Job};
use crate::model::{InteractionMode, ModelSelection, RuntimeMode, Thread, ThreadGroup};
use crate::wire::{Id, Timestamp, new_id};

/// Where a new thread works.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Workspace {
    /// The project folder.
    Root {
        #[serde(skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    ExistingWorktree {
        worktree_path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
    },
    /// A new worktree, made before the first run starts.
    Worktree {
        /// The branch it starts from. None lets the server take the project's default.
        #[serde(skip_serializing_if = "Option::is_none")]
        base_ref: Option<String>,
        /// The new branch's name. None lets the server pick one.
        #[serde(skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// Starts from the base branch as the remote has it.
        #[serde(skip_serializing_if = "Option::is_none")]
        start_from_origin: Option<bool>,
        /// Which tracked Git folders get a worktree too. None means all.
        #[serde(skip_serializing_if = "Option::is_none")]
        repositories: Option<Vec<WorktreeRepository>>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct WorktreeRepository {
    pub path: String,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::Root { branch: None }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewThread {
    pub project: Id,
    pub title: String,
    /// Has the server write a better title from the first message.
    pub generate_title: bool,
    pub model_selection: ModelSelection,
    pub runtime_mode: RuntimeMode,
    pub interaction_mode: InteractionMode,
    pub workspace: Workspace,
    pub group: Option<ThreadGroup>,
    /// The first message. Its `text`, `attachments`, `context` and `id` count.
    pub message: Option<NewMessage>,
    /// The thread's id. None picks one.
    pub id: Option<Id>,
    /// The thread `id` exists already, without runs, and is to be set up like this.
    pub reuse_existing: bool,
}

/// Creates a thread and starts its first run. Returns the thread at once, so the user can be taken
/// there: [`crate::Store::sending`] has the message until the server does. A dropped connection
/// does not lose it.
pub fn launch_thread(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    new: NewThread,
    done: impl Done,
) -> ThreadRef {
    let id = new.id.clone().unwrap_or_else(new_id);
    let thread = ThreadRef { environment: environment.clone(), thread: id };
    let message = new.message.as_ref().map(|message| {
        let id = message.id.clone().unwrap_or_else(new_id);
        SendingMessage {
            id,
            text: message.text.clone(),
            attachments: message.attachments.clone(),
            context: message.context.clone(),
            sent_at: Timestamp::now(),
            queued: false,
        }
    });
    let payload = launch_payload(&thread.thread, &new, message.as_ref());
    let method = "orchestration.launchThread";
    let job = match message {
        Some(message) => {
            Job::new(method, payload, finished(show_sending(app, &thread, message, done)))
        }
        None => Job::new(method, payload, finished(done)),
    };
    lanes::send(app, tx, &thread, job.lasting(), None::<fn(&mut Thread, Timestamp, bool)>);
    thread
}

fn launch_payload(thread: &Id, new: &NewThread, message: Option<&SendingMessage>) -> Value {
    let message = message.map(|message| {
        some(json!({
            "messageId": message.id,
            "text": message.text,
            "attachments": message.attachments,
            "context": message.context,
        }))
    });
    some(json!({
        "commandId": new_id(),
        "creationSource": "web",
        "threadId": thread,
        "reuseExistingThread": new.reuse_existing.then_some(true),
        "projectId": new.project,
        "title": new.title,
        "generateTitle": new.generate_title,
        "modelSelection": new.model_selection,
        "runtimeMode": new.runtime_mode,
        "interactionMode": new.interaction_mode,
        "workspaceStrategy": new.workspace,
        "group": new.group,
        "initialMessage": message,
    }))
}

/// Creates a thread without a message. It works in the project folder, or in the worktree of
/// [`Workspace::ExistingWorktree`]; for a new worktree use [`launch_thread`].
pub fn create_thread(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    new: NewThread,
    done: impl Done,
) -> ThreadRef {
    let id = new.id.clone().unwrap_or_else(new_id);
    let thread = ThreadRef { environment: environment.clone(), thread: id };
    let (branch, path) = match new.workspace {
        Workspace::Root { branch } => (branch, None),
        Workspace::ExistingWorktree { worktree_path, branch } => (branch, Some(worktree_path)),
        Workspace::Worktree { .. } => {
            let error = json!({ "message": "A new worktree needs a first message." });
            done(app, tx, Err(RpcError::Failed(error)));
            return thread;
        }
    };
    let mut payload = json!({
        "type": "thread.create",
        "commandId": new_id(),
        "threadId": thread.thread,
        "createdBy": "user",
        "creationSource": "web",
        "projectId": new.project,
        "title": new.title,
        "modelSelection": new.model_selection,
        "runtimeMode": new.runtime_mode,
        "interactionMode": new.interaction_mode,
        "branch": branch,
        "worktreePath": path,
    });
    if let Some(group) = new.group {
        payload["group"] = json!(group);
    }
    let job = Job::new(DISPATCH, payload, finished(done));
    lanes::send(app, tx, &thread, job, None::<fn(&mut Thread, Timestamp, bool)>);
    thread
}

/// Copies the thread as it was after `run`, or as it is now, into a new one, which is returned.
/// A side chat stays with its source instead of joining the lists.
pub fn fork(
    app: &mut App,
    tx: &mut Tx,
    source: &ThreadRef,
    run: Option<&str>,
    side_chat: bool,
    title: Option<&str>,
    done: impl Done,
) -> ThreadRef {
    let target = ThreadRef { environment: source.environment.clone(), thread: new_id() };
    let payload = some(json!({
        "type": "thread.fork",
        "commandId": new_id(),
        "createdBy": "user",
        "creationSource": "web",
        "sourceThreadId": source.thread,
        "targetThreadId": target.thread,
        "sourcePoint": match run {
            Some(run) => json!({ "type": "run", "runId": run }),
            None => json!({ "type": "latest_stable" }),
        },
        "sideChat": side_chat.then_some(true),
        "title": title,
    }));
    let job = Job::new(DISPATCH, payload, finished(done));
    let job = if side_chat { job.lasting() } else { job };
    lanes::send(app, tx, source, job, None::<fn(&mut Thread, Timestamp, bool)>);
    target
}

/// Gives what a fork learned up to `run` to the thread it came from, which is
/// [`crate::ThreadDetail::merge_target`].
pub fn merge_back(
    app: &mut App,
    tx: &mut Tx,
    source: &ThreadRef,
    target: &str,
    run: &str,
    done: impl Done,
) {
    let payload = json!({
        "type": "thread.merge_back",
        "commandId": new_id(),
        "createdBy": "user",
        "creationSource": "web",
        "sourceThreadId": source.thread,
        "targetThreadId": target,
        "sourcePoint": { "type": "run", "runId": run },
    });
    let job = Job::new(DISPATCH, payload, finished(done));
    lanes::send(app, tx, source, job, None::<fn(&mut Thread, Timestamp, bool)>);
}
