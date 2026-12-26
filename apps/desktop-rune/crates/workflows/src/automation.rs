//! Automations as the servers have them, kept current by a stream each, and what can be done to
//! them. The contract calls them scheduled tasks.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::Tx;
use rune_i18n::IanaTimeZone;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::{now_ms, parse_time, t};
use t3_store::{Id, ModelSelection};
use t3_ui::{Confirm, confirm};

use crate::common::{Clock, Visit, failed};
use crate::deliveries::Deliveries;
use crate::editor::Editor;
use crate::schedule::Schedule;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: Id,
    pub title: String,
    pub prompt: String,
    pub enabled: bool,
    pub schedule: Schedule,
    pub project_id: Id,
    pub thread_id: Option<Id>,
    pub thread_mode: Option<ThreadMode>,
    #[serde(default)]
    pub send_mode: SendMode,
    pub workspace_strategy: Workspace,
    pub model_selection: ModelSelection,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub next_run_at: Option<String>,
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_run_status: String,
    pub last_run_error: Option<String>,
    #[serde(default)]
    pub last_run_queued: bool,
    #[serde(default)]
    pub last_run_in_progress: bool,
    pub gate_script: Option<String>,
    pub webhook: Option<WebhookUrl>,
    /// Why an administrator's rules keep it from running.
    pub blocked_by_policy: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadMode {
    NewThread,
    Continue,
    FreshSession,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendMode {
    #[default]
    Queue,
    Auto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Workspace {
    Root {},
    ExistingWorktree {
        worktree_path: String,
    },
    Worktree {
        base_ref: String,
        #[serde(default)]
        start_from_origin: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookUrl {
    pub path: String,
    /// The public one. None until the environment is linked to T3 Connect.
    pub url: Option<String>,
    #[serde(default)]
    pub has_secret: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastRun {
    Never,
    Queued,
    Running,
    Succeeded,
    Failed,
}

impl Automation {
    pub fn thread_mode(&self) -> ThreadMode {
        let default =
            if self.thread_id.is_some() { ThreadMode::Continue } else { ThreadMode::NewThread };
        self.thread_mode.unwrap_or(default)
    }

    pub fn last_run(&self) -> LastRun {
        match &*self.last_run_status {
            "running" => LastRun::Running,
            "succeeded" if self.last_run_queued => LastRun::Queued,
            "succeeded" if self.last_run_in_progress => LastRun::Running,
            "succeeded" => LastRun::Succeeded,
            "failed" => LastRun::Failed,
            _ => LastRun::Never,
        }
    }

    pub fn next_run(&self) -> Option<i64> {
        self.next_run_at.as_deref().and_then(parse_time)
    }

    pub fn schedule_label(&self, app: &App, zone: Option<&str>) -> String {
        self.schedule.label(&t3_prefs::tr(app), zone, self.next_run())
    }
}

/// One server's automations.
#[derive(Default)]
pub struct AutomationList {
    pub tasks: Vec<Arc<Automation>>,
    /// The zone fixed times are in, from servers that say.
    pub zone: Option<String>,
    pub loaded: bool,
    pub error: Option<String>,
    subscription: Option<Subscription>,
    pub(crate) busy: HashSet<Id>,
}

impl AutomationList {
    pub fn get(&self, id: &str) -> Option<&Arc<Automation>> {
        self.tasks.iter().find(|task| &*task.id == id)
    }
}

#[derive(Default)]
pub struct Automations {
    lists: HashMap<EnvironmentId, AutomationList>,
    followed: bool,
    pub(crate) visit: Visit,
    pub(crate) clock: Clock,
    pub(crate) editor: Option<Editor>,
    pub(crate) deliveries: Option<Deliveries>,
}

impl Automations {
    /// None before the server's list was asked for. See [`follow`].
    pub fn list(&self, environment: &str) -> Option<&AutomationList> {
        self.lists.get(environment)
    }

    pub fn get(&self, environment: &str, id: &str) -> Option<&Arc<Automation>> {
        self.list(environment)?.get(id)
    }
}

pub fn register(app: &mut App) {
    app.insert(Automations::default());
    app.on::<Connected>(|app, _, Connected(environment)| {
        if app.get::<Automations>().followed {
            subscribe(app, environment);
        }
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        if let Some(list) = app.get_mut::<Automations>().lists.get_mut(environment) {
            list.subscription = None;
        }
    });
}

/// Follows every server's automations from now on.
pub fn follow(app: &mut App, _: &mut Tx) {
    app.get_mut::<Automations>().followed = true;
    let environments: Vec<_> = app.environments.keys().cloned().collect();
    for environment in environments {
        if app.get::<Automations>().list(&environment).is_none_or(|l| l.subscription.is_none()) {
            subscribe(app, &environment);
        }
    }
}

fn subscribe(app: &mut App, environment: &EnvironmentId) {
    let id = environment.clone();
    let subscription =
        app.subscribe(environment, "scheduledTasks.subscribe", json!({}), move |app, tx, event| {
            match event {
                StreamEvent::Values(values) => {
                    if let Some(value) = values.into_iter().last() {
                        show(app, &id, value);
                        tx.animated();
                    }
                }
                StreamEvent::End(Err(error)) if !matches!(error, RpcError::Disconnected(_)) => {
                    let list = app.get_mut::<Automations>().lists.entry(id.clone()).or_default();
                    list.error = Some(error.to_string());
                }
                StreamEvent::End(_) => {}
            }
        });
    app.get_mut::<Automations>().lists.entry(environment.clone()).or_default().subscription =
        subscription;
}

/// Takes in `{ tasks, timeZone }` as the server sends it.
pub fn show(app: &mut App, environment: &EnvironmentId, value: Value) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Snapshot {
        tasks: Vec<Value>,
        time_zone: Option<String>,
    }
    let list = app.get_mut::<Automations>().lists.entry(environment.clone()).or_default();
    match serde_json::from_value::<Snapshot>(value) {
        Ok(snapshot) => {
            // One a newer server describes in a way this build cannot read does not hide the rest.
            let read = |task| serde_json::from_value(task).map(Arc::new).ok();
            list.tasks = snapshot.tasks.into_iter().filter_map(read).collect();
            list.zone = snapshot.time_zone;
            (list.loaded, list.error) = (true, None);
        }
        Err(error) => list.error = Some(error.to_string()),
    }
}

/// Changes one automation here before the server has answered.
fn change(app: &mut App, environment: &str, id: &str, edit: impl FnOnce(&mut Automation)) {
    let list = app.get_mut::<Automations>().lists.get_mut(environment);
    let task = list.and_then(|list| list.tasks.iter_mut().find(|task| &*task.id == id));
    if let Some(task) = task {
        edit(Arc::make_mut(task));
    }
}

pub fn can_operate(app: &App, environment: &str) -> bool {
    crate::common::is_connected(app, environment)
        && t3_settings_connections::permission(app, environment, "orchestration:operate")
            == Some(true)
}

fn begin(app: &mut App, environment: &str, id: &Id) -> bool {
    can_operate(app, environment)
        && app
            .get_mut::<Automations>()
            .lists
            .get_mut(environment)
            .is_some_and(|list| list.get(id).is_some() && list.busy.insert(id.clone()))
}

fn finish(app: &mut App, environment: &str, id: &Id) {
    if let Some(list) = app.get_mut::<Automations>().lists.get_mut(environment) {
        list.busy.remove(id);
    }
}

/// Turns one on or off, at once here.
pub fn set_enabled(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &Id, on: bool) {
    let Some(before) = app.get::<Automations>().get(environment, id).cloned() else {
        return;
    };
    if !begin(app, environment, id) {
        return;
    }
    let zone = app.get::<Automations>().list(environment).and_then(|list| list.zone.clone());
    let zone = zone.and_then(|zone| IanaTimeZone::parse(&zone).ok()).unwrap_or(IanaTimeZone::UTC);
    let next = on.then(|| before.schedule.next_run(now_ms(), &zone, before.next_run())).flatten();
    change(app, environment, id, |task| {
        task.enabled = on;
        task.next_run_at = next.map(|at| t3_store::Timestamp(at).to_iso());
    });
    tx.animated();
    let (target, task) = (environment.clone(), id.clone());
    let payload = json!({ "id": id, "enabled": on });
    app.call(environment, "scheduledTasks.setEnabled", payload, move |app, tx, result| {
        finish(app, &target, &task);
        if let Err(error) = result {
            change(app, &target, &task, |task| {
                task.enabled = before.enabled;
                task.next_run_at.clone_from(&before.next_run_at);
            });
            failed(app, tx, t(app, "Could not update scheduled task", &[]), &error);
        }
    });
}

pub fn run_now(app: &mut App, _: &mut Tx, environment: &EnvironmentId, id: &Id) {
    act(app, environment, id, "scheduledTasks.runNow");
}

fn act(app: &mut App, environment: &EnvironmentId, id: &Id, method: &str) {
    if !begin(app, environment, id) {
        return;
    }
    let (target, task) = (environment.clone(), id.clone());
    app.call(environment, method, json!({ "id": id }), move |app, tx, result| {
        finish(app, &target, &task);
        report(app, tx, result);
    });
}

/// Asks first.
pub fn delete(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &Id) {
    let Some(task) = app.get::<Automations>().get(environment, id) else {
        return;
    };
    let title = t(app, "Delete \"{title}\"?", &[("title", (&task.title).into())]);
    let (environment, id) = (environment.clone(), id.clone());
    let question = Confirm::new(title)
        .body(t(app, "This cannot be undone.", &[]))
        .action(t(app, "Delete", &[]))
        .danger()
        .on_confirm(move |app, _| {
            act(app, &environment, &id, "scheduledTasks.delete");
        });
    confirm(app, tx, question);
}

pub fn rotate_url(app: &App, environment: &EnvironmentId, id: &Id) {
    if !can_operate(app, environment) {
        return;
    }
    let payload = json!({ "id": id });
    app.call(environment, "scheduledTasks.rotateWebhookToken", payload, |app, tx, result| {
        if let Err(error) = result {
            failed(app, tx, t(app, "Could not rotate webhook URL", &[]), &error);
        }
    });
}

/// Creates or changes one. The list follows by itself.
pub fn save(
    app: &App,
    environment: &EnvironmentId,
    mut payload: Value,
    done: impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) + Send + 'static,
) {
    payload["creationSource"] = "web".into();
    app.call(environment, "scheduledTasks.upsert", payload, done);
}

fn report(app: &mut App, tx: &mut Tx, result: Result<Value, RpcError>) {
    if let Err(error) = result {
        failed(app, tx, t(app, "Could not update scheduled task", &[]), &error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_accepted_run_is_not_a_finished_one() {
        let mut task: Automation = serde_json::from_value(json!({
            "id": "a", "title": "Triage", "prompt": "Go", "enabled": true,
            "schedule": { "type": "fixed_time", "timeOfDay": "09:30", "weekdays": [1] },
            "projectId": "p", "threadId": null, "sendMode": "queue",
            "workspaceStrategy": { "type": "root" },
            "modelSelection": { "instanceId": "codex", "model": "gpt" },
            "runtimeMode": "full-access", "interactionMode": "default",
            "nextRunAt": null, "lastRunAt": null, "lastRunStatus": "succeeded",
            "lastRunError": null, "lastRunQueued": true, "runCount": 1,
        }))
        .unwrap();
        assert_eq!((task.last_run(), task.thread_mode()), (LastRun::Queued, ThreadMode::NewThread));
        (task.last_run_queued, task.last_run_in_progress) = (false, true);
        assert_eq!(task.last_run(), LastRun::Running);
        task.last_run_in_progress = false;
        assert_eq!(task.last_run(), LastRun::Succeeded);
    }
}
