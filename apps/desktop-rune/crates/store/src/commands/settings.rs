//! What a thread's next runs use.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};

use super::{dispatch, dispatch_shown};
use crate::Done;
use crate::model::{InteractionMode, ModelSelection, RuntimeMode, Thread};
use crate::wire::Timestamp;

pub fn set_model(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    model: ModelSelection,
    done: impl Done,
) {
    let fields = json!({ "modelSelection": model });
    let change = move |thread: &mut Thread, _, _| {
        thread.provider_instance_id.clone_from(&model.instance_id);
        thread.model_selection.clone_from(&model);
    };
    dispatch_shown(app, tx, thread, "thread.model-selection.set", fields, change, done);
}

pub fn set_runtime_mode(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    mode: RuntimeMode,
    done: impl Done,
) {
    let change = move |thread: &mut Thread, _, _| thread.runtime_mode = mode;
    let fields = json!({ "runtimeMode": mode });
    dispatch_shown(app, tx, thread, "thread.runtime-mode.set", fields, change, done);
}

pub fn set_interaction_mode(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    mode: InteractionMode,
    done: impl Done,
) {
    let change = move |thread: &mut Thread, _, _| thread.interaction_mode = mode;
    let fields = json!({ "interactionMode": mode });
    dispatch_shown(app, tx, thread, "thread.interaction-mode.set", fields, change, done);
}

/// Which tools and MCP servers this thread turns on or off against the defaults, in the shape of
/// [`Thread::tool_overrides`].
pub fn set_tool_overrides(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    overrides: Value,
    done: impl Done,
) {
    let fields = json!({ "toolOverrides": overrides });
    dispatch(app, tx, thread, "thread.tool-overrides.set", fields, done);
}

/// Moves the thread to another branch, and to a worktree or, with None, the project folder.
pub fn set_workspace(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    branch: Option<&str>,
    worktree_path: Option<&str>,
    done: impl Done,
) {
    let fields = json!({ "branch": branch, "worktreePath": worktree_path });
    dispatch(app, tx, thread, "thread.metadata.update", fields, done);
}

/// Undo a failed checkout only if another pick hasn't moved the thread on.
pub fn restore_workspace(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    branch: Option<&str>,
    worktree_path: Option<&str>,
    expected_branch: &str,
    done: impl Done,
) {
    let fields = json!({
        "branch": branch, "worktreePath": worktree_path, "expectedBranch": expected_branch,
    });
    dispatch(app, tx, thread, "thread.metadata.update", fields, done);
}

/// What to do when a usage limit resets.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoverLimit {
    /// The run the limit stopped.
    pub run: crate::Id,
    pub reset_at: Timestamp,
    pub auto_resume: Option<bool>,
    pub snooze: Option<bool>,
}

pub fn recover_from_limit(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    recovery: &RecoverLimit,
    done: impl Done,
) {
    let recovery = super::some(json!({
        "runId": recovery.run,
        "resetAt": recovery.reset_at,
        "autoResume": recovery.auto_resume,
        "snooze": recovery.snooze,
    }));
    let fields = json!({ "limitRecovery": recovery });
    dispatch(app, tx, thread, "thread.metadata.update", fields, done);
}
