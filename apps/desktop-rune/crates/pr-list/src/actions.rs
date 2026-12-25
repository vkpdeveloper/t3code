//! What can be done to a pull request from its row.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{now_ms, server, t};
use t3_store::{
    InteractionMode, ModelSelection, NewThread, Project, RuntimeMode, Store, Workspace,
    create_thread, new_id,
};
use t3_ui::{Confirm, Icon, Toast, confirm, dismiss_toast, toast};

use crate::changes::{self, Action, Change};
use crate::load;
use crate::model::{Failure, Row, State, Summary};
use crate::state::{rebuild, state, state_mut};

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Self::Close => "Close",
            Self::Merge => "Merge",
            Self::Ready => "Ready for review",
            Self::Reopen => "Reopen",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Close => Icon::GitPullRequestClosed,
            Self::Merge => Icon::GitMerge,
            Self::Ready => Icon::CircleCheck,
            Self::Reopen => Icon::RotateCcw,
        }
    }

    pub fn is_final(self) -> bool {
        self == Self::Close
    }

    fn done(self) -> &'static str {
        match self {
            Self::Close => "Pull request closed",
            Self::Merge => "Merge requested",
            Self::Ready => "Marked ready for review",
            Self::Reopen => "Pull request reopened",
        }
    }

    fn failed(self) -> (&'static str, &'static str) {
        match self {
            Self::Close => (
                "Could not close this pull request",
                "The host refused it. Check that you have write access, or that you opened it.",
            ),
            Self::Merge => (
                "Could not merge this pull request",
                "The host refused the merge. Check that you have write access, that the checks it requires have passed, and that the branch is not conflicting.",
            ),
            Self::Ready => (
                "Could not mark this ready for review",
                "The host refused it. Check that you have write access to this repository.",
            ),
            Self::Reopen => (
                "Could not reopen this pull request",
                "The host refused it. Check that you have write access, and that the branch still exists.",
            ),
        }
    }
}

/// The actions its menu offers now.
pub fn available(app: &App, row: &Row) -> Vec<Action> {
    let list = state(app);
    if list.working.contains(&row.key()) {
        return Vec::new();
    }
    let providers = list.overview().map(|merged| merged.providers.as_slice());
    changes::actions(row, providers.unwrap_or_default())
}

/// Merging cannot be undone, so it asks first. The rest runs at once.
pub fn start(app: &mut App, tx: &mut Tx, row: &Row, action: Action) {
    if action != Action::Merge {
        run(app, tx, row, action, json!({}));
        return;
    }
    let row = row.clone();
    let question = Confirm::new(t(app, "Merge pull request?", &[]))
        .body(format!("#{} {}", row.number, row.title))
        .action(t(app, "Merge", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .on_confirm(move |app, tx| merge(app, tx, &row));
    confirm(app, tx, question);
}

fn reference(row: &Row) -> Value {
    json!({ "projectId": row.project_id, "host": row.host, "repository": row.repository,
        "number": row.number })
}

fn with(mut payload: Value, more: &Value) -> Value {
    if let (Some(payload), Some(more)) = (payload.as_object_mut(), more.as_object()) {
        payload.extend(more.clone());
    }
    payload
}

fn names<'a>(value: &'a Value, at: &str) -> Vec<&'a str> {
    let list = value.pointer(at).and_then(Value::as_array);
    list.into_iter().flatten().filter_map(Value::as_str).collect()
}

/// How this can be merged right now, or why it cannot.
fn merge_method(detail: &Value, preferred: Option<&str>) -> Result<String, &'static str> {
    let refused = "This pull request cannot be merged.";
    let field = |name: &str| detail.get(name).and_then(Value::as_str);
    let can = |at| names(detail, at).contains(&"merge");
    if !can("/capabilities/actions")
        || !can("/viewerPermissions/actions")
        || field("state") != Some(State::Open.wire())
        || detail["isDraft"] == true
        || field("mergeability") == Some("conflicting")
    {
        return Err(refused);
    }
    let allowed = |method: &&str| detail["mergeCapabilities"].get(*method) != Some(&json!(false));
    let methods = names(detail, "/capabilities/mergeMethods").into_iter().filter(allowed);
    let methods: Vec<&str> = methods.collect();
    let wanted = [preferred, Some("merge")].into_iter().flatten();
    let method = wanted.into_iter().find(|method| methods.contains(method));
    method.or(methods.first().copied()).map(str::to_owned).ok_or(refused)
}

fn refuse(app: &mut App, tx: &mut Tx, row: &Row, action: Action, reason: Option<String>) {
    state_mut(app).working.remove(&row.key());
    let (title, hint) = action.failed();
    let reason = reason.filter(|r| !r.trim().is_empty()).unwrap_or_else(|| t(app, hint, &[]));
    toast(app, tx, Toast::error(t(app, title, &[])).description(reason));
}

/// Reads the pull request first, because the row may be older than its last push.
fn merge(app: &mut App, tx: &mut Tx, row: &Row) {
    state_mut(app).working.insert(row.key());
    tx.animated();
    let payload = with(reference(row), &json!({ "allowStale": false }));
    let row = row.clone();
    app.call(&row.environment.clone(), "pullRequests.detail", payload, move |app, tx, answer| {
        let detail = match answer {
            Ok(detail) => detail,
            Err(error) => {
                let reason = Failure::read(&error).0.message;
                return refuse(app, tx, &row, Action::Merge, Some(reason));
            }
        };
        let settings = server::project_settings(app, &row.environment, &row.project_id);
        let preferred = settings.pull_request_merge_method.map(|method| json!(method));
        let method = match merge_method(&detail, preferred.as_ref().and_then(Value::as_str)) {
            Ok(method) => method,
            Err(reason) => {
                let reason = t(app, reason, &[]);
                return refuse(app, tx, &row, Action::Merge, Some(reason));
            }
        };
        let more = json!({ "mergeMethod": method, "expectedHeadSha": detail["headSha"] });
        if names(&detail, "/capabilities/stackActions").is_empty() {
            return run(app, tx, &row, Action::Merge, more);
        }
        let (from, payload) = (row.environment.clone(), reference(&row));
        app.call(&from, "pullRequests.stack", payload, move |app, tx, stack| match stack {
            Ok(Value::Null) => run(app, tx, &row, Action::Merge, more),
            Ok(_) => {
                let reason = t(app, "Open this pull request to merge its stack.", &[]);
                refuse(app, tx, &row, Action::Merge, Some(reason));
            }
            Err(error) => {
                let reason = Failure::read(&error).0.message;
                refuse(app, tx, &row, Action::Merge, Some(reason));
            }
        });
    });
}

fn run(app: &mut App, tx: &mut Tx, row: &Row, action: Action, more: Value) {
    let key = row.key();
    let list = state_mut(app);
    list.working.insert(key.clone());
    // A merge can be queued by its host, so it shows once the host has answered.
    if action != Action::Merge {
        list.changes.insert(key.clone(), Change::assumed(row, action, now_ms()));
    }
    rebuild(app);
    tx.animated();
    let asked = json!({ "action": action.wire(), "replyWithSummary": true });
    let payload = with(with(reference(row), &asked), &more);
    let row = row.clone();
    app.call(
        &row.environment.clone(),
        "pullRequests.runAction",
        payload,
        move |app, tx, answer| {
            let answer = match answer {
                Ok(answer) => answer,
                Err(error) => {
                    state_mut(app).changes.remove(&key);
                    rebuild(app);
                    return refuse(app, tx, &row, action, Some(Failure::read(&error).0.message));
                }
            };
            let list = state_mut(app);
            list.working.remove(&key);
            if let Ok(summary) = serde_json::from_value::<Summary>(answer) {
                list.changes.insert(key, Change::answered(&summary, now_ms()));
            }
            rebuild(app);
            toast(app, tx, Toast::success(t(app, action.done(), &[])));
            load::reread(app, tx, &row.environment);
        },
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checkout {
    Worktree,
    Here,
}

fn converted(selection: &impl serde::Serialize) -> Option<ModelSelection> {
    serde_json::from_value(serde_json::to_value(selection).ok()?).ok()
}

/// The model a new thread of this project starts with.
fn model(app: &App, environment: &str, project: &Project) -> Option<ModelSelection> {
    if let Some(own) = &project.default_model_selection {
        return Some(own.clone());
    }
    let settings = server::project_settings(app, environment, &project.id);
    let set = settings.default_model_selection.or(settings.fallback_model_selection);
    if let Some(set) = set.as_ref().and_then(converted) {
        return Some(set);
    }
    let usable = server::providers(app, environment).iter().find(|p| p.enabled && p.installed);
    let provider = usable.filter(|provider| !provider.models.is_empty())?;
    let models = &provider.models;
    let model = models.iter().find(|model| model.is_default).or(models.first())?;
    Some(ModelSelection {
        instance_id: provider.instance_id.as_str().into(),
        model: model.slug.as_str().into(),
        ..ModelSelection::default()
    })
}

fn project(app: &App, environment: &str, id: &str) -> Option<std::sync::Arc<Project>> {
    app.get::<Store>().project(environment, id).cloned()
}

pub fn can_check_out(app: &App, row: &Row) -> bool {
    row.state != State::Merged
        && app.environments.contains_key(&row.environment)
        && project(app, &row.environment, &row.project_id).is_some()
}

/// Puts the pull request's branch in a worktree of its own, or in the project folder, and opens a
/// new thread there.
pub fn check_out(app: &mut App, tx: &mut Tx, row: &Row, how: Checkout) {
    let Some(project) = project(app, &row.environment, &row.project_id) else { return };
    let key = format!("pull-request-checkout-{}", row.key());
    let waiting = t(app, "Preparing the pull request checkout...", &[]);
    toast(app, tx, Toast::loading(waiting).key(&key));
    // The server runs the project's setup script for this thread, so its id is settled now.
    let thread = new_id();
    let mode = if how == Checkout::Worktree { "worktree" } else { "local" };
    let payload = json!({ "cwd": project.workspace_root, "reference": row.url, "mode": mode,
        "threadId": thread });
    let from = row.environment.clone();
    app.call(&from.clone(), "git.preparePullRequestThread", payload, move |app, tx, answer| {
        let failed = |app: &mut App, tx: &mut Tx, reason: String| {
            let title = t(app, "Could not prepare the pull request checkout", &[]);
            toast(app, tx, Toast::error(title).description(reason).key(&key));
        };
        let prepared = match answer {
            Ok(prepared) => prepared,
            Err(error) => return failed(app, tx, Failure::read(&error).0.message),
        };
        let text = |name: &str| prepared.get(name).and_then(Value::as_str).map(str::to_owned);
        let branch = text("branch");
        let workspace = match text("worktreePath") {
            Some(worktree_path) => Workspace::ExistingWorktree { worktree_path, branch },
            None => Workspace::Root { branch },
        };
        let Some(model_selection) = model(app, &from, &project) else {
            return failed(app, tx, t(app, "Choose a model for this project first.", &[]));
        };
        let runtime = server::project_settings(app, &from, &project.id).default_runtime_mode;
        let runtime = serde_json::to_value(runtime).ok();
        let new = NewThread {
            project: project.id.clone(),
            title: t(app, "New thread", &[]),
            model_selection,
            runtime_mode: runtime
                .and_then(|mode| serde_json::from_value::<RuntimeMode>(mode).ok())
                .unwrap_or_default(),
            interaction_mode: InteractionMode::default(),
            workspace,
            id: Some(thread),
            ..NewThread::default()
        };
        let on_head = prepared["isOnPullRequestHead"] != json!(false);
        let done = move |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
            if let Err(error) = result {
                let title = t(app, "Could not open a thread", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()).key(&key));
                return;
            }
            let (title, body) = match how {
                _ if !on_head => (
                    "Checked out, but not confirmed on the latest commit",
                    "This checkout could not be confirmed at the pull request's latest commit, so its code may differ. Local commits or uncommitted work keep a checkout where it is.",
                ),
                Checkout::Here => (
                    "Checked out here",
                    "This repository is on the pull request's branch, with a thread open on it.",
                ),
                Checkout::Worktree => (
                    "Checked out",
                    "The pull request is in its own worktree, with a thread open on it.",
                ),
            };
            dismiss_toast(app, tx, &key);
            let title = t(app, title, &[]);
            let done = if on_head { Toast::success(title) } else { Toast::warning(title) };
            let body = t(app, body, &[]);
            toast(app, tx, done.description(body));
        };
        let thread = create_thread(app, tx, &from, new, done);
        open_thread(app, tx, thread);
    });
}

fn open_thread(app: &mut App, tx: &mut Tx, thread: ThreadRef) {
    app.emit(tx, Navigate(Route::Thread(thread)));
}

/// Shows the pull request beside the list.
pub fn select(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, url: &str) {
    let selection =
        crate::state::Selection { environment: environment.clone(), url: url.to_owned() };
    let list = state_mut(app);
    if list.selected.as_ref() != Some(&selection) {
        list.selected = Some(selection);
    }
    tx.animated();
}

pub fn close_detail(app: &mut App, tx: &mut Tx) {
    let list = state_mut(app);
    list.selected = None;
    list.maximized = false;
    if let Some(key) = &list.at {
        tx.focus(key.clone(), false);
    }
    tx.animated();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_merge_uses_the_preferred_method_only_where_it_is_allowed() {
        let detail = json!({
            "state": "open", "isDraft": false, "mergeability": "mergeable",
            "capabilities": { "actions": ["merge"], "mergeMethods": ["merge", "squash", "rebase"] },
            "viewerPermissions": { "actions": ["merge"] },
            "mergeCapabilities": { "merge": false, "squash": true, "rebase": true },
        });
        assert_eq!(merge_method(&detail, Some("rebase")).as_deref(), Ok("rebase"));
        assert_eq!(merge_method(&detail, Some("merge")).as_deref(), Ok("squash"));
        let draft = with(detail.clone(), &json!({ "isDraft": true }));
        assert!(merge_method(&draft, None).is_err());
        let refused = with(detail, &json!({ "viewerPermissions": { "actions": [] } }));
        assert!(merge_method(&refused, None).is_err());
    }
}
