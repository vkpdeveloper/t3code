//! Runs actions and says how they went.

use std::time::Duration;

use rune::Tx;
use serde_json::{Map, Value, json};
use t3_core::{App, RpcError, StreamEvent, Subscription, intent};
use t3_prefs::t;
use t3_store::{Store, quiet, set_workspace};
use t3_ui::{Toast, dismiss_toast, toast};

use crate::logic::{self, Action, Step};
use crate::progress::{Failure, Outcome, Progress};
use crate::repos::{Checkout, Git, Repo, Target, is_busy, refresh, status_of, ticket};
use crate::{commit, confirm, words};

/// What is happening in a checkout. One at a time.
pub(crate) struct Run {
    id: String,
    /// What the header button says meanwhile.
    pub step: Step,
    action: Option<Action>,
    progress: Progress,
    /// Dropping it stops the action.
    stream: Option<Subscription>,
}

impl Run {
    pub(crate) fn new(step: Step) -> Self {
        let id = format!("rune-{}-{}", t3_prefs::now_ms(), ticket());
        Self { id, step, action: None, progress: Progress::default(), stream: None }
    }
}

/// An action and everything the person chose about it.
#[derive(Clone, Default)]
pub(crate) struct Request {
    pub message: Option<String>,
    pub new_branch: bool,
    /// The server refuses when another branch has been checked out since.
    pub expected_branch: Option<String>,
    /// None commits everything.
    pub files: Option<Vec<String>>,
    /// Pushing to the default branch was agreed to.
    pub confirmed: bool,
}

fn toast_key(checkout: &Checkout) -> String {
    format!("git-actions:{}:{}", checkout.environment, checkout.cwd)
}

pub(crate) fn say(app: &mut App, tx: &mut Tx, target: &Target, message: Toast) {
    toast(app, tx, message.key(toast_key(&target.checkout)).thread(target.thread.clone()));
}

pub(crate) fn say_failed(
    app: &mut App,
    tx: &mut Tx,
    target: &Target,
    title: String,
    reason: String,
) {
    say(app, tx, target, Toast::error(title).description(reason).persistent());
}

pub(crate) fn say_done(title: String, description: Option<String>) -> Toast {
    let done = Toast::success(title).duration(Duration::from_secs(10));
    match description {
        Some(text) => done.description(text),
        None => done,
    }
}

/// Runs the action, or asks first when it would push to the default branch.
pub(crate) fn request(app: &mut App, tx: &mut Tx, target: Target, step: Step, request: Request) {
    let Some(action) = step.action() else { return };
    if is_busy(app, &target.checkout) {
        return;
    }
    let status = status_of(app, &target.checkout);
    if !request.confirmed && logic::asks_first(status.as_deref(), action, request.new_branch) {
        confirm::ask(app, tx, target, step, action, request);
        return;
    }
    start(app, tx, target, step, action, request);
}

fn payload(app: &App, target: &Target, id: &str, action: Action, request: &Request) -> Value {
    let mut fields = Map::new();
    let mut set = |name: &str, value: Value| fields.insert(name.into(), value);
    set("actionId", json!(id));
    set("cwd", json!(target.checkout.cwd));
    set("action", json!(action.wire()));
    set("threadId", json!(target.thread.thread));
    if let Some(thread) = app.get::<Store>().thread(&target.thread) {
        set("projectId", json!(thread.project_id));
    }
    if let Some(message) = &request.message {
        set("commitMessage", json!(message));
    }
    if request.new_branch {
        set("featureBranch", json!(true));
    }
    if let Some(branch) = &request.expected_branch {
        set("expectedBranch", json!(branch));
    }
    if let Some(files) = &request.files {
        set("filePaths", json!(files));
    }
    Value::Object(fields)
}

fn start(app: &mut App, tx: &mut Tx, target: Target, step: Step, action: Action, request: Request) {
    let mut run = Run::new(step);
    run.action = Some(action);
    let id = run.id.clone();
    let payload = payload(app, &target, &id, action, &request);
    app.get_mut::<Git>().repo(&target.checkout).run = Some(run);
    say_progress(app, tx, &target);

    let (at, run_id) = (target.clone(), id.clone());
    let stream = app.subscribe(
        &target.checkout.environment,
        "git.runStackedAction",
        payload,
        move |app, tx, event| match event {
            StreamEvent::Values(events) => {
                let Some(run) = running(app, &at.checkout, &run_id) else { return };
                for event in events {
                    run.progress.apply(&run_id, event);
                }
                if run.progress.end.is_none() {
                    say_progress(app, tx, &at);
                }
            }
            StreamEvent::End(end) => {
                if running(app, &at.checkout, &run_id).is_some() {
                    finish(app, tx, &at, action, &request, end);
                }
            }
        },
    );
    let connected = stream.is_some();
    if let Some(run) = running(app, &target.checkout, &id) {
        run.stream = stream;
    }
    if !connected {
        app.get_mut::<Git>().repo(&target.checkout).run = None;
        let reason = RpcError::Disconnected("not connected".into()).to_string();
        let title = t!(app, "Action failed");
        say_failed(app, tx, &target, title, reason);
    }
}

fn running<'a>(app: &'a mut App, checkout: &Checkout, id: &str) -> Option<&'a mut Run> {
    app.get_mut::<Git>().repo(checkout).run.as_mut().filter(|run| run.id == id)
}

fn say_progress(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(Repo { run: Some(run), .. }) = crate::repos::repo(app, &target.checkout) else {
        return;
    };
    let mut message = Toast::loading(words::doing(app, &run.progress.doing()));
    if let Some(output) = &run.progress.output {
        message = message.description(output.clone());
    }
    if run.action.is_some_and(Action::cancellable) {
        let (at, id) = (target.clone(), run.id.clone());
        message = message.action(t!(app, "Cancel"), move |app, tx| cancel(app, tx, &at, &id));
    }
    say(app, tx, target, message);
}

fn cancel(app: &mut App, tx: &mut Tx, target: &Target, id: &str) {
    let Some(run) = app.get_mut::<Git>().repo(&target.checkout).run.take_if(|run| run.id == id)
    else {
        return;
    };
    dismiss_toast(app, tx, &toast_key(&target.checkout));
    let Some(branch) = run.progress.created_branch else { return refresh(app, &target.checkout) };
    // It stopped after making a branch. Whether that is still checked out only Git knows.
    let at = target.clone();
    let payload = json!({ "cwd": target.checkout.cwd, "localOnly": true });
    app.call(&target.checkout.environment, "vcs.refreshStatus", payload, move |app, tx, status| {
        if status.is_ok_and(|status| status["refName"] == branch.as_str()) {
            move_thread(app, tx, &at, &branch);
        }
    });
}

/// The thread's branch is what its next message works on, so it follows a branch made for it.
fn move_thread(app: &mut App, tx: &mut Tx, target: &Target, branch: &str) {
    let Some(thread) = app.get::<Store>().thread(&target.thread).cloned() else { return };
    if thread.branch.as_deref() != Some(branch) {
        let worktree = thread.worktree_path.as_deref();
        set_workspace(app, tx, &target.thread, Some(branch), worktree, quiet);
    }
}

fn finish(
    app: &mut App,
    tx: &mut Tx,
    target: &Target,
    action: Action,
    request: &Request,
    end: Result<(), RpcError>,
) {
    let Some(run) = app.get_mut::<Git>().repo(&target.checkout).run.take() else { return };
    let (reason, details) = match (run.progress.end, end) {
        (Some(Ok(outcome)), _) => return succeed(app, tx, target, outcome),
        (Some(Err(failed)), _) => (words::failure(app, action, &failed), detail(failed)),
        (None, Err(error)) => (words::error(app, &error), None),
        (None, Ok(())) => {
            let ended = "Source control action '{action}' ended without a terminal result.";
            (t(app, ended, &[("action", action.wire().into())]), None)
        }
    };
    commit::restore(app, target, request, run.progress.created_branch);
    let failed = Toast::error(t!(app, "Action failed")).description(reason).persistent();
    say(
        app,
        tx,
        target,
        match details {
            Some(details) => failed.details(details),
            None => failed,
        },
    );
}

fn detail(failure: Failure) -> Option<String> {
    Some(failure.message).filter(|it| !it.trim().is_empty())
}

fn succeed(app: &mut App, tx: &mut Tx, target: &Target, outcome: Outcome) {
    if outcome.commit.is_created() {
        commit::committed(app, &target.checkout);
    }
    if let Some(branch) = outcome.branch.name.as_deref().filter(|_| outcome.branch.is_created()) {
        move_thread(app, tx, target, branch);
    }
    let status = status_of(app, &target.checkout);
    let term = words::term_of(status.as_deref());
    let mut message = if outcome.pr.is_created() {
        let created = "Created {term, select, mr {MR} cr {change request} other {PR}}";
        say_done(t(app, created, &[("term", term.into())]), None)
    } else {
        say_done(outcome.toast.title, outcome.toast.description)
    };
    if let Some(url) = outcome.pr.url {
        let (at, label) = (target.clone(), words::step(app, Step::ViewPr, term));
        message = message.action(label, move |app, tx| view_pr(app, tx, &at, &url));
    }
    say(app, tx, target, message);
}

pub(crate) fn view_pr(app: &mut App, tx: &mut Tx, target: &Target, url: &str) {
    let environment = target.checkout.environment.clone();
    let panel = intent::Panel::PullRequest { environment, url: url.into() };
    app.emit(tx, intent::OpenPanel { thread: target.thread.clone(), panel });
}

/// Calls a method that has no progress of its own while the checkout counts as busy.
pub(crate) fn call_busy(
    app: &mut App,
    target: &Target,
    step: Step,
    method: &str,
    payload: Value,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) + Send + 'static,
) {
    let run = Run::new(step);
    let (id, at) = (run.id.clone(), target.checkout.clone());
    if !app.environments.contains_key(&at.environment) {
        return;
    }
    app.get_mut::<Git>().repo(&at).run = Some(run);
    app.call(&target.checkout.environment, method, payload, move |app, tx, result| {
        app.get_mut::<Git>().repo(&at).run.take_if(|run| run.id == id);
        reply(app, tx, result);
    });
}

pub(crate) fn pull(app: &mut App, tx: &mut Tx, target: Target) {
    if is_busy(app, &target.checkout) {
        return;
    }
    let at = target.clone();
    let payload = json!({ "cwd": at.checkout.cwd });
    call_busy(app, &target, Step::Pull, "vcs.pull", payload, move |app, tx, result| {
        let pulled = match result {
            Ok(pulled) => pulled,
            Err(error) => {
                let (title, reason) = (t!(app, "Pull failed"), words::error(app, &error));
                return say_failed(app, tx, &at, title, reason);
            }
        };
        let branch = pulled["refName"].as_str().unwrap_or_default();
        let (title, text) = match (pulled["status"] == "pulled", pulled["upstreamRef"].as_str()) {
            (true, Some(upstream)) => (
                t!(app, "Pulled"),
                t!(app, "Updated {ref} from {upstream}", ref = branch, upstream = upstream),
            ),
            (true, None) => {
                (t!(app, "Pulled"), t!(app, "Updated {ref} from upstream", ref = branch))
            }
            _ => (
                t!(app, "Already up to date"),
                t!(app, "{ref} is already synchronized.", ref = branch),
            ),
        };
        say(app, tx, &at, say_done(title, Some(text)));
    });
    if is_busy(app, &target.checkout) {
        let pulling = Toast::loading(t!(app, "Pulling latest changes..."));
        say(app, tx, &target, pulling);
    }
}

/// `git init` in a folder that is not a repository yet.
pub(crate) fn init(app: &mut App, target: Target) {
    let at = target.clone();
    let payload = json!({ "cwd": at.checkout.cwd });
    call_busy(
        app,
        &target,
        Step::Commit,
        "vcs.init",
        payload,
        move |app, tx, result| match result {
            Ok(_) => refresh(app, &at.checkout),
            Err(error) => {
                let title = t!(app, "Git initialization failed");
                let reason = words::error(app, &error);
                say_failed(app, tx, &at, title, reason);
            }
        },
    );
}
