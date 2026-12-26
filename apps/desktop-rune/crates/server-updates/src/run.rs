//! One update of one server, from the request until it is back on the new version. The server
//! restarts on the way, so most of it is knowing which of its answers counts.

use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_backend::Phase;
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::{now_ms, server, t};
use t3_ui::{Confirm, Toast, after, confirm, toast};

use crate::offer::{Offer, offer};
use crate::{Servers, label, servers, version_of};

/// Past the 30 minutes the service launcher gives a new version, and going back after that.
const RESUME_LIMIT_MS: i64 = 32 * 60 * 1000;
/// A server says when it started as soon as it is asked. Without that the update goes on anyway.
const READY_LIMIT: Duration = Duration::from_secs(5);
const RECONNECT_EVERY: Duration = Duration::from_secs(1);
const MOST_COMMITS: u32 = 3;
const NOT_INSTALLED: &str = "The desktop app resumed without installing the prepared update.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Downloading,
    /// The new version is in place and the server is on its way back.
    Restarting,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Progress<'a> {
    Running(Stage),
    Failed(&'a str),
}

/// What the server agreed to.
#[derive(Clone, Debug, PartialEq)]
struct Accepted {
    target: String,
    method: String,
    /// Names the update in the server's own report about it, on servers that write one.
    update_id: Option<String>,
    /// A desktop app installs only after this is sent back.
    token: Option<String>,
}

impl Accepted {
    fn read(result: &Value) -> Option<Self> {
        let text = |key: &str| result[key].as_str().map(str::to_owned);
        Some(Self {
            target: text("targetVersion")?,
            method: text("method")?,
            update_id: text("updateId"),
            token: text("desktopUpdateToken"),
        })
    }
}

pub(crate) struct Run {
    id: u64,
    pub(crate) label: String,
    from: String,
    target: String,
    method: String,
    has_progress: bool,
    stage: Stage,
    failure: Option<String>,
    is_asked: bool,
    /// It got as far as reporting progress, so a dropped connection is the restart.
    is_heard: bool,
    accepted: Option<Accepted>,
    /// When the process that took the update had started.
    started_before: Option<String>,
    commits: u32,
    is_back: bool,
    waiting_since: Option<i64>,
    request: Option<Subscription>,
    lifecycle: Option<Subscription>,
}

pub fn progress<'a>(app: &'a App, environment: &str) -> Option<Progress<'a>> {
    let run = servers(app)?.runs.get(environment)?;
    Some(match &run.failure {
        Some(message) => Progress::Failed(message),
        None => Progress::Running(run.stage),
    })
}

/// Whether it is on its way, which includes a restart that drops the connection.
pub fn is_running(app: &App, environment: &str) -> bool {
    matches!(progress(app, environment), Some(Progress::Running(_)))
}

/// Asks first when that closes an app on somebody's desk.
pub fn update(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let Some(Offer::Update { closes_app }) = offer(app, environment) else { return };
    if !closes_app {
        return start(app, tx, environment);
    }
    let words = "Update the T3 Code desktop app that runs the {serverLabel}? It will close and relaunch on that machine.";
    let words = t(app, words, &[("serverLabel", label(app, environment).into())]);
    let environment = environment.clone();
    ask(app, tx, words, move |app, tx| start(app, tx, &environment));
}

pub(crate) fn update_many(app: &mut App, tx: &mut Tx, all: Vec<EnvironmentId>) {
    let closes = |id: &&EnvironmentId| offer(app, id) == Some(Offer::Update { closes_app: true });
    let closing: Vec<String> = all.iter().filter(closes).map(|id| label(app, id)).collect();
    if closing.is_empty() {
        return all.iter().for_each(|id| start(app, tx, id));
    }
    let words = "Update the T3 Code desktop apps on {servers}? They will close and relaunch on those machines.";
    let words = t(app, words, &[("servers", closing.join(", ").into())]);
    ask(app, tx, words, move |app, tx| all.iter().for_each(|id| start(app, tx, id)));
}

fn ask(app: &mut App, tx: &mut Tx, words: String, then: impl Fn(&mut App, &mut Tx) + 'static) {
    let question = Confirm::new(words)
        .action(t(app, "Update", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .on_confirm(then);
    confirm(app, tx, question);
}

fn run<'a>(app: &'a mut App, environment: &str, id: u64) -> Option<&'a mut Run> {
    let run = app.get_mut::<Servers>().runs.get_mut(environment)?;
    (run.id == id && run.failure.is_none()).then_some(run)
}

fn start(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    if is_running(app, environment)
        || !matches!(offer(app, environment), Some(Offer::Update { .. }))
    {
        return;
    }
    let Some(from) = version_of(app, environment) else { return };
    let config = server::config(app, environment).and_then(|config| config.get("environment"));
    let method = config.and_then(|it| it["capabilities"]["serverSelfUpdate"].as_str());
    let method = method.unwrap_or_default().to_owned();
    let has_progress = server::capability(app, environment, "serverSelfUpdateProgress");
    let label = label(app, environment);
    let known = app.get_mut::<Servers>();
    known.next_run += 1;
    let id = known.next_run;
    let is_service = method == "boot-service";
    let run = Run {
        id,
        label,
        from,
        target: known.target.clone(),
        method,
        has_progress,
        stage: Stage::Downloading,
        failure: None,
        is_asked: false,
        is_heard: false,
        accepted: None,
        started_before: None,
        commits: 0,
        is_back: false,
        waiting_since: None,
        request: None,
        lifecycle: None,
    };
    known.runs.insert(environment.clone(), run);
    tx.animated();
    if is_service { learn_start(app, environment, id) } else { request(app, tx, environment, id) }
}

/// Only a service reports on its updates afterwards. When it started tells the process that takes
/// the update from the one that comes back.
fn learn_start(app: &mut App, environment: &EnvironmentId, id: u64) {
    let env = environment.clone();
    let method = "subscribeServerLifecycle";
    let lifecycle = app.subscribe(environment, method, json!({}), move |app, tx, event| {
        let Some(run) = run(app, &env, id).filter(|run| !run.is_asked) else { return };
        if let StreamEvent::Values(events) = &event {
            let Some(ready) = events.iter().find(|event| event["type"] == "ready") else { return };
            run.started_before = ready["payload"]["at"].as_str().map(str::to_owned);
        }
        request(app, tx, &env, id);
    });
    if let Some(run) = run(app, environment, id) {
        run.lifecycle = lifecycle;
    }
    let environment = environment.clone();
    after(app, READY_LIMIT, move |app, tx| request(app, tx, &environment, id));
}

fn request(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: u64) {
    let Some(run) = run(app, environment, id).filter(|run| !run.is_asked) else { return };
    run.is_asked = true;
    run.lifecycle = None;
    let (has_progress, input) = (run.has_progress, json!({ "targetVersion": run.target }));
    if !app.environments.contains_key(environment) {
        let words = t(app, "Server update failed.", &[]);
        return fail(app, tx, environment, id, words);
    }
    let env = environment.clone();
    if !has_progress {
        return app.call(environment, "server.updateServer", input, move |app, tx, reply| {
            let Some(run) = self::run(app, &env, id) else { return };
            // Older servers can be gone before their answer is out.
            let reply = reply.map(|result| run.accepted = Accepted::read(&result));
            run.is_heard = true;
            answered(app, tx, &env, id, reply);
        });
    }
    let method = "server.updateServerWithProgress";
    let stream = app.subscribe(environment, method, input, move |app, tx, event| {
        let Some(run) = self::run(app, &env, id) else { return };
        match event {
            StreamEvent::Values(events) => {
                for event in events {
                    run.is_heard |= event["type"] == "progress";
                    if event["type"] == "complete" {
                        run.accepted = Accepted::read(&event["result"]);
                    }
                }
                tx.animated();
            }
            StreamEvent::End(result) => answered(app, tx, &env, id, result),
        }
    });
    if let Some(run) = self::run(app, environment, id) {
        run.request = stream;
    }
}

fn is_lost(error: &RpcError) -> bool {
    matches!(error, RpcError::Disconnected(_) | RpcError::Interrupted)
}

/// The request is over, one way or another.
fn answered(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    id: u64,
    result: Result<(), RpcError>,
) {
    let Some(run) = run(app, environment, id) else { return };
    run.request = None;
    let restarts_itself = matches!(run.method.as_str(), "boot-service" | "respawn");
    let accepted = match (&run.accepted, &result) {
        (Some(accepted), Ok(())) => Some(accepted.clone()),
        (Some(accepted), Err(error)) if is_lost(error) => Some(accepted.clone()),
        (None, Err(error)) if is_lost(error) && run.is_heard && restarts_itself => Some(Accepted {
            target: run.target.clone(),
            method: run.method.clone(),
            update_id: None,
            token: None,
        }),
        _ => None,
    };
    let Some(accepted) = accepted else {
        let words = match result {
            Err(error) => reason(app, &error),
            Ok(()) => {
                let version = [("version", run.target.clone().into())];
                let words = "The t3@{version} update ended before the server accepted the restart.";
                t(app, words, &version)
            }
        };
        return fail(app, tx, environment, id, words);
    };
    run.target.clone_from(&accepted.target);
    let has_token = accepted.token.is_some();
    // The desktop app there already runs its newest build.
    let is_settled = accepted.method == "desktop-app" && !has_token && accepted.target == run.from;
    run.accepted = Some(accepted);
    if is_settled {
        app.get_mut::<Servers>().runs.remove(environment);
        tx.animated();
    } else if has_token {
        commit(app, tx, environment, id);
    } else {
        wait(app, tx, environment, id);
    }
}

/// Lets the desktop app over there close and install what it has downloaded.
fn commit(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: u64) {
    let Some(run) = run(app, environment, id) else { return };
    let Some(token) = run.accepted.as_ref().and_then(|it| it.token.clone()) else { return };
    run.commits += 1;
    run.is_back = false;
    let is_again = run.commits > 1;
    let env = environment.clone();
    let input = json!({ "requestId": token });
    app.call(environment, "server.commitDesktopUpdate", input, move |app, tx, reply| match reply {
        Err(error) if !is_lost(&error) => {
            let words = reason(app, &error);
            fail(app, tx, &env, id, words);
        }
        Ok(_) if is_again => {
            let words = t(app, NOT_INSTALLED, &[]);
            fail(app, tx, &env, id, words);
        }
        _ => {}
    });
    wait(app, tx, environment, id);
}

fn wait(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: u64) {
    let Some(run) = run(app, environment, id) else { return };
    run.stage = Stage::Restarting;
    tx.animated();
    if run.waiting_since.is_none() {
        run.waiting_since = Some(now_ms());
        keep_trying(app, environment.clone(), id);
    }
    listen(app, environment, id);
}

/// A server that restarts is back within seconds, long before the usual next try.
fn keep_trying(app: &App, environment: EnvironmentId, id: u64) {
    after(app, RECONNECT_EVERY, move |app, tx| {
        let Some(run) = run(app, &environment, id) else { return };
        if now_ms() - run.waiting_since.unwrap_or_default() > RESUME_LIMIT_MS {
            let version = [("version", run.target.clone().into())];
            let words = "Could not confirm that the server resumed on t3@{version}. Reconnect to check the update outcome.";
            let words = t(app, words, &version);
            return fail(app, tx, &environment, id, words);
        }
        let info = t3_backend::connections(app)
            .find(|info| info.environment.as_ref() == Some(&environment))
            .map(|info| (info.id.clone(), info.status.clone()));
        match info {
            Some((connection, status)) => {
                let signed_out = status.failure.is_some_and(|failure| failure.is_sign_in());
                if status.phase == Phase::Reconnecting
                    || (status.phase == Phase::Blocked && signed_out)
                {
                    t3_backend::retry(app, tx, &connection);
                }
            }
            // The person removed the server.
            None if !app.environments.contains_key(&environment)
                && t3_cloud::phase(app, &environment).is_none() =>
            {
                app.get_mut::<Servers>().runs.remove(&environment);
                return tx.animated();
            }
            None => {}
        }
        keep_trying(app, environment, id);
    });
}

pub(crate) fn connected(app: &mut App, _: &mut Tx, environment: &EnvironmentId) {
    let run = app.get_mut::<Servers>().runs.get_mut(environment);
    if let Some(run) = run.filter(|run| run.stage == Stage::Restarting) {
        run.is_back = true;
        let id = run.id;
        listen(app, environment, id);
    }
}

pub(crate) fn disconnected(app: &mut App, _: &mut Tx, environment: &EnvironmentId) {
    let run = app.get_mut::<Servers>().runs.get_mut(environment);
    if let Some(run) = run.filter(|run| run.stage == Stage::Restarting) {
        run.lifecycle = None;
    }
}

/// A failure is about the version it started from.
pub(crate) fn version_changed(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let version = version_of(app, environment);
    let runs = &mut app.get_mut::<Servers>().runs;
    let is_over = |run: &Run| run.failure.is_some() && version.as_ref() != Some(&run.from);
    if runs.get(environment).is_some_and(is_over) {
        runs.remove(environment);
    }
    tx.animated();
}

pub(crate) fn dismiss(app: &mut App, tx: &mut Tx, environment: &str) {
    let runs = &mut app.get_mut::<Servers>().runs;
    if runs.get(environment).is_some_and(|run| run.failure.is_some()) {
        runs.remove(environment);
        tx.animated();
    }
}

fn listen(app: &mut App, environment: &EnvironmentId, id: u64) {
    let env = environment.clone();
    let method = "subscribeServerLifecycle";
    let lifecycle = app.subscribe(environment, method, json!({}), move |app, tx, event| {
        let StreamEvent::Values(events) = event else { return };
        for event in events.iter().filter(|event| event["type"] == "ready") {
            let Some(run) = run(app, &env, id) else { return };
            match run.judge(&event["payload"]) {
                Verdict::NotYet => {}
                Verdict::Done => return finish(app, tx, &env),
                Verdict::Again => return commit(app, tx, &env, id),
                Verdict::Failed(words) => {
                    let words = t(app, &words, &[]);
                    return fail(app, tx, &env, id, words);
                }
            }
        }
    });
    if let Some(run) = run(app, environment, id) {
        run.lifecycle = lifecycle;
    }
}

#[derive(Debug, PartialEq)]
enum Verdict {
    NotYet,
    Done,
    /// The desktop app came back on the old version. It gets another go.
    Again,
    Failed(String),
}

impl Run {
    /// What a server that says it is ready means for this update.
    fn judge(&self, ready: &Value) -> Verdict {
        let Some(accepted) = &self.accepted else { return Verdict::NotYet };
        let is_new = ready["environment"]["serverVersion"] == accepted.target.as_str();
        if accepted.token.is_some() {
            return match self.commits {
                _ if is_new => Verdict::Done,
                _ if !self.is_back => Verdict::NotYet,
                0..MOST_COMMITS => Verdict::Again,
                _ => Verdict::Failed(NOT_INSTALLED.into()),
            };
        }
        let Some(update) = &accepted.update_id else {
            return if is_new { Verdict::Done } else { Verdict::NotYet };
        };
        let outcome = Some(&ready["updateOutcome"]).filter(|it| it["id"] == update.as_str());
        let is_other_process =
            self.started_before.is_some() && ready["at"].as_str() != self.started_before.as_deref();
        let Some(outcome) = outcome else {
            return if is_other_process {
                Verdict::Failed(NOT_COMMITTED.into())
            } else {
                Verdict::NotYet
            };
        };
        let is_committed = outcome["status"] == "committed"
            && outcome["targetVersion"] == accepted.target.as_str();
        if is_committed && is_new {
            return Verdict::Done;
        }
        Verdict::Failed(outcome["reason"].as_str().unwrap_or(NOT_COMMITTED).into())
    }
}

const NOT_COMMITTED: &str =
    "The service launcher resumed without committing the requested server version.";

fn finish(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let known = app.get_mut::<Servers>();
    let Some(run) = known.runs.remove(environment) else { return };
    known.updated.insert(environment.clone(), run.target.clone());
    tx.animated();
    let words = if run.method == "desktop-managed" {
        "Desktop app relaunched on {version}."
    } else {
        "Reconnected on t3@{version}."
    };
    let words = t(app, words, &[("version", run.target.into())]);
    let title = t(app, "{serverLabel} updated", &[("serverLabel", run.label.into())]);
    toast(app, tx, Toast::success(title).description(words));
}

fn fail(app: &mut App, tx: &mut Tx, environment: &str, id: u64, message: String) {
    let Some(run) = run(app, environment, id) else { return };
    run.failure = Some(message.clone());
    (run.request, run.lifecycle) = (None, None);
    let label = run.label.clone();
    tx.animated();
    let title = t(app, "{serverLabel} update failed", &[("serverLabel", label.into())]);
    let (words, link) = split_link(&message);
    let mut notice = Toast::error(title).description(words);
    if let Some(link) = link.map(str::to_owned) {
        notice = notice.action(t(app, "More info", &[]), move |_, tx| {
            let _ = tx.open_url(&link);
        });
    }
    toast(app, tx, notice);
}

fn reason(app: &App, error: &RpcError) -> String {
    match error {
        RpcError::Failed(value) if value["_tag"] == "ServerSelfUpdateError" => {
            let reason = value["reason"].as_str().unwrap_or_default();
            format!("{} {reason}", t(app, "Server update failed:", &[]))
        }
        error => error.to_string(),
    }
}

/// Takes the link to our own docs off the end of a server's message.
pub(crate) fn split_link(message: &str) -> (&str, Option<&str>) {
    const DOCS: &str = "https://github.com/pingdotgg/t3code/blob/main/docs/";
    let found = message.rsplit_once("More info:").and_then(|(words, link)| {
        let link = link.trim().trim_end_matches(['.', ')', ',', ';', ':', '!', '?']);
        let is_ours = link.starts_with(DOCS) && !link.contains(char::is_whitespace);
        is_ours.then(|| (words.trim_end(), link))
    });
    found.map_or((message, None), |(words, link)| (words, Some(link)))
}

/// Shows a run as if a server had got this far, for examples.
#[doc(hidden)]
pub fn pretend(app: &mut App, environment: &str, label: &str, progress: Progress) {
    let (stage, failure) = match progress {
        Progress::Running(stage) => (stage, None),
        Progress::Failed(message) => (Stage::Downloading, Some(message.to_owned())),
    };
    let mut run = example();
    (run.label, run.stage, run.failure) = (label.to_owned(), stage, failure);
    app.get_mut::<Servers>().runs.insert(environment.into(), run);
}

fn example() -> Run {
    Run {
        id: 0,
        label: String::new(),
        from: "0.1.9".into(),
        target: "0.2.0".into(),
        method: "boot-service".into(),
        has_progress: true,
        stage: Stage::Restarting,
        failure: None,
        is_asked: true,
        is_heard: true,
        accepted: None,
        started_before: None,
        commits: 0,
        is_back: false,
        waiting_since: None,
        request: None,
        lifecycle: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepted(update_id: Option<&str>, token: Option<&str>) -> Run {
        let own = |text: Option<&str>| text.map(str::to_owned);
        let method = if token.is_some() { "desktop-app" } else { "boot-service" };
        let accepted = Accepted {
            target: "0.2.0".into(),
            method: method.into(),
            update_id: own(update_id),
            token: own(token),
        };
        let started_before = Some("10:00".to_owned());
        Run { accepted: Some(accepted), started_before, ..example() }
    }

    fn ready(version: &str, at: &str, outcome: Value) -> Value {
        json!({ "at": at, "environment": { "serverVersion": version }, "updateOutcome": outcome })
    }

    #[test]
    fn a_service_is_done_when_it_reports_this_update_as_kept() {
        let run = accepted(Some("a"), None);
        let kept = json!({ "id": "a", "status": "committed", "targetVersion": "0.2.0" });
        assert_eq!(run.judge(&ready("0.1.9", "10:00", Value::Null)), Verdict::NotYet);
        assert_eq!(run.judge(&ready("0.2.0", "10:05", kept)), Verdict::Done);
        let undone = json!({ "id": "a", "status": "rolled-back", "reason": "It did not start." });
        let failed = Verdict::Failed("It did not start.".into());
        assert_eq!(run.judge(&ready("0.1.9", "10:05", undone)), failed);
        // Back as another process that knows nothing of the update.
        let other = json!({ "id": "b", "status": "committed", "targetVersion": "0.2.0" });
        assert_eq!(
            run.judge(&ready("0.1.9", "10:05", other)),
            Verdict::Failed(NOT_COMMITTED.into())
        );
    }

    #[test]
    fn without_a_report_the_version_decides() {
        let run = accepted(None, None);
        assert_eq!(run.judge(&ready("0.1.9", "10:05", Value::Null)), Verdict::NotYet);
        assert_eq!(run.judge(&ready("0.2.0", "10:05", Value::Null)), Verdict::Done);
    }

    #[test]
    fn a_desktop_app_back_on_the_old_version_is_asked_again_a_few_times() {
        let mut run = accepted(None, Some("token"));
        let old = ready("0.1.9", "10:05", Value::Null);
        run.commits = 1;
        assert_eq!(run.judge(&old), Verdict::NotYet);
        run.is_back = true;
        assert_eq!(run.judge(&old), Verdict::Again);
        run.commits = MOST_COMMITS;
        assert_eq!(run.judge(&old), Verdict::Failed(NOT_INSTALLED.into()));
        assert_eq!(run.judge(&ready("0.2.0", "10:05", Value::Null)), Verdict::Done);
    }

    #[test]
    fn only_a_link_to_our_docs_becomes_a_button() {
        let docs = "https://github.com/pingdotgg/t3code/blob/main/docs/user/updates.md";
        let message = format!("No room left. More info: {docs}");
        assert_eq!(split_link(&message), ("No room left.", Some(docs)));
        let other = "No room left. More info: https://example.com/docs/";
        assert_eq!(split_link(other), (other, None));
    }
}
