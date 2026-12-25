//! Hands a pull request to an agent: into the open thread's composer, or a new thread on its code.

use rune::Tx;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use t3_core::intent::{AddContext, InsertText, Navigate};
use t3_core::{App, Route, ThreadRef};
use t3_pr_code::Task;
use t3_prefs::{server, t};
use t3_store::{ModelSelection, NewThread, Store, Workspace, create_thread, new_id};
use t3_ui::{Toast, dismiss_toast, toast};

use crate::actions;
use crate::state::{Failure, Key, Panels, pr};
use crate::wire::Detail;

const TOAST: &str = "pr-checkout";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checkout {
    /// Its own folder. Nothing that is open moves.
    Worktree,
    /// Switches the branch the project folder is on.
    Here,
}

/// The thread whose composer is on screen beside the panel.
pub fn beside(app: &App, key: &Key) -> Option<ThreadRef> {
    match &app.route {
        Route::Thread(thread) if thread.environment == key.environment => Some(thread.clone()),
        _ => None,
    }
}

/// Puts a task in the composer beside the panel, or in a new thread on the pull request's branch.
pub fn hand_off(app: &mut App, tx: &mut Tx, key: &Key, task: impl FnOnce(&Detail, bool) -> Task) {
    let Some(detail) = pr(app, key).and_then(|pr| pr.detail.value.clone()) else { return };
    match beside(app, key) {
        Some(thread) => {
            compose(app, tx, &thread, task(&detail, true));
            let title = t(app, "Added to the composer", &[]);
            toast(app, tx, Toast::success(title));
        }
        None => check_out(app, tx, key, Checkout::Worktree, Some(task(&detail, false))),
    }
}

fn compose(app: &mut App, tx: &mut Tx, thread: &ThreadRef, task: Task) {
    for (label, body) in task.context {
        app.emit(tx, AddContext { thread: thread.clone(), label, body });
    }
    if !task.prompt.is_empty() {
        app.emit(tx, InsertText { thread: thread.clone(), text: task.prompt });
    }
}

/// Settings and the store each have their own type for the same words on the wire.
fn carry<T: DeserializeOwned>(value: &impl Serialize) -> Option<T> {
    serde_json::from_value(serde_json::to_value(value).ok()?).ok()
}

fn model_for(app: &App, environment: &str, project: &str) -> Option<ModelSelection> {
    let store = app.get::<Store>();
    let own = store.project(environment, project).and_then(|it| it.default_model_selection.clone());
    own.or_else(|| {
        let settings = server::project_settings(app, environment, project);
        settings.default_model_selection.as_ref().and_then(carry)
    })
    .or_else(|| {
        let latest = store.threads_of(environment, project);
        latest.first().map(|thread| thread.model_selection.clone())
    })
    .or_else(|| {
        let ready =
            |it: &&server::ServerProvider| it.enabled && it.installed && !it.models.is_empty();
        let provider = server::providers(app, environment).iter().find(ready)?;
        Some(ModelSelection {
            instance_id: provider.instance_id.as_str().into(),
            model: provider.models[0].slug.as_str().into(),
            ..ModelSelection::default()
        })
    })
}

fn say(app: &mut App, tx: &mut Tx, make: fn(String) -> Toast, title: &str, text: &str) {
    let (title, text) = (t(app, title, &[]), t(app, text, &[]));
    toast(app, tx, make(title).key(TOAST).description(text));
}

/// Checks the pull request out and opens a thread on it, with `task` waiting in its composer.
pub fn check_out(app: &mut App, tx: &mut Tx, key: &Key, mode: Checkout, task: Option<Task>) {
    if app.get::<Panels>().handing_off {
        return;
    }
    let Some(detail) = pr(app, key).and_then(|pr| pr.detail.value.clone()) else { return };
    let Some(model) = model_for(app, &key.environment, &detail.project_id) else {
        return say(
            app,
            tx,
            |title| Toast::error(title),
            "No provider available",
            "Set one up in Settings, Providers.",
        );
    };
    let settings = server::project_settings(app, &key.environment, &detail.project_id);
    let id = new_id();
    let new = NewThread {
        id: Some(id.clone()),
        project: detail.project_id.as_str().into(),
        title: detail.title.clone(),
        model_selection: model,
        runtime_mode: carry(&settings.default_runtime_mode).unwrap_or_default(),
        ..NewThread::default()
    };
    app.get_mut::<Panels>().handing_off = true;
    let preparing = t(app, "Preparing the pull request checkout...", &[]);
    toast(app, tx, Toast::loading(preparing).key(TOAST).persistent());
    let payload = json!({
        "cwd": detail.workspace_root,
        "reference": detail.url,
        "mode": if mode == Checkout::Worktree { "worktree" } else { "local" },
        "threadId": id,
    });
    let prepare = "git.preparePullRequestThread";
    actions::send(app, tx, key, prepare, payload, move |app, tx, key, result| {
        let environment = key.environment.clone();
        app.get_mut::<Panels>().handing_off = false;
        let ready = match result {
            Ok(ready) => ready,
            Err(error) => {
                let said = Failure::from(&error).text;
                let hint = "Check that the branch still exists and is not checked out elsewhere, then try again.";
                let title = "Could not prepare the pull request checkout";
                let said = if said.is_empty() { hint } else { &said };
                return say(app, tx, |title| Toast::error(title), title, said);
            }
        };
        let branch = ready["branch"].as_str().map(str::to_owned);
        let workspace = match ready["worktreePath"].as_str() {
            Some(path) => Workspace::ExistingWorktree { worktree_path: path.to_owned(), branch },
            None => Workspace::Root { branch },
        };
        let on_head = ready["isOnPullRequestHead"].as_bool().unwrap_or(true);
        let thread = ThreadRef { environment: environment.clone(), thread: id };
        create_thread(
            app,
            tx,
            &environment,
            NewThread { workspace, ..new },
            move |app, tx, result| {
                if let Err(error) = result {
                    let said = Failure::from(&error).text;
                    let hint = "Try again from the project, or open a thread first.";
                    let title = "Could not open a thread for the checkout";
                    let said = if said.is_empty() { hint } else { &said };
                    return say(app, tx, |title| Toast::error(title), title, said);
                }
                app.emit(tx, Navigate(Route::Thread(thread.clone())));
                let has_task = task.is_some();
                if let Some(task) = task {
                    compose(app, tx, &thread, task);
                }
                dismiss_toast(app, tx, TOAST);
                finished(app, tx, mode, has_task, on_head);
            },
        );
    });
}

fn finished(app: &mut App, tx: &mut Tx, mode: Checkout, has_task: bool, on_head: bool) {
    if !on_head {
        return say(
            app,
            tx,
            |title| Toast::warning(title),
            "Checked out, but not confirmed on the latest commit",
            "This checkout could not be confirmed at the pull request's latest commit, so its code may differ. Local commits or uncommitted work keep a checkout where it is.",
        );
    }
    let (title, text) = match mode {
        _ if has_task => {
            ("Checkout ready", "The task is in the composer. Read it over, then send.")
        }
        Checkout::Worktree => {
            ("Checked out", "The pull request is in its own worktree, with a thread open on it.")
        }
        Checkout::Here => (
            "Checked out here",
            "This repository is on the pull request's branch, with a thread open on it.",
        ),
    };
    say(app, tx, |title| Toast::success(title), title, text);
}
