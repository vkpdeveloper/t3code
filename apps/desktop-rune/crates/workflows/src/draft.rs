//! What the automation form holds while it is open, and the request it turns into.

use std::collections::BTreeSet;
use std::sync::Arc;

use rune::TextEdit;
use rune_kit::{DateTimeFieldState, DateTimeValue, DateValue, TimeFieldState, TimeValue};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Translator, now_ms, parse_time, server};
use t3_store::{Id, ModelSelection, Store, Timestamp};

use crate::automation::{Automation, SendMode, ThreadMode, Workspace};
use crate::schedule::{Schedule, WallTime, next_hour, parse_time_of_day};
use crate::webhook::WebhookDraft;

const MIN_INTERVAL_MS: f64 = 60_000.0;

/// Why a form cannot be saved, as a notice's title and text.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub title: String,
    pub why: String,
}

impl Problem {
    pub fn new(title: String, why: String) -> Self {
        Self { title, why }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fixed,
    Once,
    Interval,
    Webhook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceKind {
    Worktree,
    Root,
    Checkout,
}

#[derive(Clone)]
pub struct Draft {
    pub environment: EnvironmentId,
    /// The automation being changed, as it was when the form opened.
    pub saved: Option<Arc<Automation>>,
    pub title: TextEdit,
    pub prompt: TextEdit,
    pub enabled: bool,
    pub mode: Mode,
    pub interval: TextEdit,
    pub time: TimeFieldState,
    pub run_at: DateTimeFieldState,
    pub weekdays: BTreeSet<u8>,
    pub project: Option<Id>,
    pub thread: Option<Id>,
    pub thread_mode: ThreadMode,
    pub send_mode: SendMode,
    pub workspace: WorkspaceKind,
    /// Empty means the project's own default branch.
    pub base_branch: TextEdit,
    pub from_origin: bool,
    pub checkout: TextEdit,
    /// None until picked: the project's default model runs.
    pub model: Option<ModelSelection>,
    pub gate: TextEdit,
    pub webhook: WebhookDraft,
}

/// What a server's version can take.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offers {
    pub once: bool,
    pub thread_modes: bool,
    pub send_mode: bool,
    pub gate: bool,
}

impl Offers {
    pub fn of(app: &App, environment: &str) -> Self {
        let can = |name| server::capability(app, environment, name);
        Self {
            once: can("oneTimeSchedules"),
            thread_modes: can("scheduledTaskThreadModes"),
            send_mode: can("scheduledTaskSendMode"),
            gate: can("scheduledTaskGateScripts"),
        }
    }
}

impl Draft {
    pub fn new(environment: EnvironmentId, project: Option<Id>) -> Self {
        Self {
            environment,
            saved: None,
            title: TextEdit::new(""),
            prompt: TextEdit::new(""),
            enabled: true,
            mode: Mode::Fixed,
            interval: TextEdit::new("15"),
            time: TimeFieldState::new(TimeValue::hm(9, 0)),
            run_at: DateTimeFieldState::empty(),
            weekdays: (1..=5).collect(),
            project,
            thread: None,
            thread_mode: ThreadMode::NewThread,
            send_mode: SendMode::Queue,
            workspace: WorkspaceKind::Worktree,
            base_branch: TextEdit::new(""),
            from_origin: true,
            checkout: TextEdit::new(""),
            model: None,
            gate: TextEdit::new(""),
            webhook: WebhookDraft::new(None),
        }
    }

    pub fn edit(environment: EnvironmentId, task: Arc<Automation>) -> Self {
        let mut draft = Self::new(environment, Some(task.project_id.clone()));
        draft.title = TextEdit::new(task.title.as_str());
        draft.prompt = TextEdit::new(task.prompt.as_str());
        draft.enabled = task.enabled;
        draft.weekdays = (0..=6).collect();
        match &task.schedule {
            Schedule::FixedTime { time_of_day, weekdays } => {
                let time = parse_time_of_day(time_of_day);
                draft.time = TimeFieldState::new(time.and_then(|(h, m)| TimeValue::hm(h, m)));
                if let Some(days) = weekdays.as_ref().filter(|days| !days.is_empty()) {
                    draft.weekdays = days.iter().copied().collect();
                }
            }
            Schedule::Interval { every_ms } => {
                draft.mode = Mode::Interval;
                let minutes = (*every_ms as f64 / 60_000.0).max(1.0);
                draft.interval = TextEdit::new(minutes.to_string());
            }
            Schedule::Once { run_at } => {
                draft.mode = Mode::Once;
                draft.run_at = DateTimeFieldState::new(parse_time(run_at).and_then(date_time));
            }
            Schedule::Webhook(webhook) => {
                draft.mode = Mode::Webhook;
                draft.webhook = WebhookDraft::new(Some(webhook));
            }
        }
        draft.thread = task.thread_id.clone();
        draft.thread_mode = task.thread_mode();
        draft.send_mode = task.send_mode;
        draft.take_workspace(&task.workspace_strategy);
        draft.model = Some(task.model_selection.clone());
        draft.gate = TextEdit::new(task.gate_script.as_deref().unwrap_or_default());
        draft.saved = Some(task);
        draft
    }

    fn take_workspace(&mut self, workspace: &Workspace) {
        (self.base_branch, self.checkout) = (TextEdit::new(""), TextEdit::new(""));
        self.from_origin = true;
        self.workspace = match workspace {
            Workspace::Root {} => WorkspaceKind::Root,
            Workspace::ExistingWorktree { worktree_path } => {
                self.checkout = TextEdit::new(worktree_path.as_str());
                WorkspaceKind::Checkout
            }
            Workspace::Worktree { base_ref, start_from_origin } => {
                self.base_branch = TextEdit::new(base_ref.as_str());
                self.from_origin = *start_from_origin;
                WorkspaceKind::Worktree
            }
        };
    }

    /// Shows the next full hour the first time a one-time run is chosen.
    pub fn choose_mode(&mut self, mode: Mode) {
        self.mode = mode;
        if mode == Mode::Once && self.run_at.is_empty() {
            self.run_at = DateTimeFieldState::new(date_time(next_hour(now_ms())));
        }
        if mode == Mode::Webhook && self.prompt.text.trim().is_empty() {
            self.prompt = TextEdit::new(crate::webhook::DEFAULT_PROMPT);
        }
    }

    /// Leaves the thread but keeps the mode. A new thread stays out of the shared checkout.
    pub fn leave_thread(&mut self) {
        if self.thread.take().is_some() && self.workspace == WorkspaceKind::Root {
            self.workspace = WorkspaceKind::Worktree;
            self.from_origin = true;
        }
    }

    pub fn choose_destination(&mut self, mode: ThreadMode) {
        self.thread_mode = mode;
        if mode == ThreadMode::NewThread {
            self.leave_thread();
        }
    }

    /// Back in the automation's own project, its thread and workspace return.
    pub fn choose_project(&mut self, project: Id) {
        if self.project.as_ref() == Some(&project) {
            return;
        }
        match self.saved.clone().filter(|saved| saved.project_id == project) {
            Some(saved) => {
                self.take_workspace(&saved.workspace_strategy);
                self.thread = saved.thread_id.clone();
                if self.thread_mode == ThreadMode::NewThread {
                    self.leave_thread();
                }
            }
            None => {
                self.leave_thread();
                (self.base_branch, self.checkout) = (TextEdit::new(""), TextEdit::new(""));
            }
        }
        self.project = Some(project);
    }

    pub fn choose_environment(&mut self, environment: EnvironmentId, project: Option<Id>) {
        self.leave_thread();
        self.environment = environment;
        self.project = project;
        self.model = None;
        self.from_origin = true;
        (self.base_branch, self.checkout) = (TextEdit::new(""), TextEdit::new(""));
    }

    /// At least one day stays picked.
    pub fn toggle_weekday(&mut self, day: u8) {
        if !self.weekdays.remove(&day) {
            self.weekdays.insert(day);
        } else if self.weekdays.is_empty() {
            self.weekdays.insert(day);
        }
    }

    fn schedule(&self, tr: &Translator, live: Option<&Automation>) -> Result<Value, Vec<Problem>> {
        let run_time = |why| vec![Problem::new(tr.t("Invalid run time", &[]), tr.t(why, &[]))];
        match self.mode {
            Mode::Fixed => {
                let time = self.time.value().ok_or_else(|| run_time("Pick a time."))?;
                let mut schedule = json!({
                    "type": "fixed_time",
                    "timeOfDay": format!("{:02}:{:02}", time.hour(), time.minute()),
                });
                if (1..7).contains(&self.weekdays.len()) {
                    schedule["weekdays"] = json!(self.weekdays);
                }
                Ok(schedule)
            }
            Mode::Once => {
                let picked = self.run_at.value().map(wall_time);
                let picked = picked.ok_or_else(|| run_time("Pick a date and time."))?;
                let saved = self.saved.as_ref().and_then(|saved| match &saved.schedule {
                    Schedule::Once { run_at } => Some((run_at, parse_time(run_at)?)),
                    _ => None,
                });
                // Seconds and the offset it was saved with survive an edit of something else.
                if let Some((run_at, at)) = saved
                    && WallTime::at(at) == picked
                {
                    return Ok(json!({ "type": "once", "runAt": run_at }));
                }
                let at = picked
                    .moment(saved.map(|(_, at)| at))
                    .ok_or_else(|| run_time("That time does not exist in your time zone."))?;
                Ok(json!({ "type": "once", "runAt": Timestamp(at).to_iso() }))
            }
            Mode::Interval => {
                let every = self.interval.text.trim().parse::<f64>().unwrap_or(0.0) * 60_000.0;
                if !(MIN_INTERVAL_MS..=9e15).contains(&every.round()) {
                    return Err(vec![Problem::new(
                        tr.t("Invalid interval", &[]),
                        tr.t("Enter an interval of at least one minute.", &[]),
                    )]);
                }
                Ok(json!({ "type": "interval", "everyMs": every.round() as i64 }))
            }
            Mode::Webhook => {
                let opened = self.saved.as_ref().is_some_and(|saved| saved.schedule.is_webhook());
                let is_webhook = live.is_some_and(|live| live.schedule.is_webhook());
                let schedule =
                    self.webhook.schedule(tr, live.is_some() && !(opened && is_webhook))?;
                let has_secret = is_webhook
                    && live.and_then(|live| live.webhook.as_ref()).is_some_and(|w| w.has_secret);
                let signature = &schedule["signature"];
                let unsigned = signature.is_null();
                let incomplete =
                    signature["header"] == "" || (signature.get("secret").is_none() && !has_secret);
                if !unsigned && incomplete {
                    return Err(vec![Problem::new(
                        tr.t("Signing secret is required", &[]),
                        tr.t("Enter the signature header and secret.", &[]),
                    )]);
                }
                Ok(schedule)
            }
        }
    }

    /// The `scheduledTasks.upsert` request, or what is missing. `live` is the automation as the
    /// server has it now, `model` and `base` what stands in where nothing was picked.
    pub fn request(
        &self,
        tr: &Translator,
        offers: Offers,
        live: Option<&Automation>,
        model: Option<&ModelSelection>,
        base: &str,
    ) -> Result<Value, Vec<Problem>> {
        let problem = |title, why| vec![Problem::new(tr.t(title, &[]), tr.t(why, &[]))];
        let (title, prompt) = (self.title.text.trim(), self.prompt.text.trim());
        let (Some(project), Some(model), false) =
            (&self.project, model, title.is_empty() || prompt.is_empty())
        else {
            return Err(problem(
                "Scheduled task is incomplete",
                "Add a title, prompt, project, and model.",
            ));
        };
        let schedule = self.schedule(tr, live)?;
        if self.mode == Mode::Once && !offers.once {
            return Err(problem(
                "Once is not available here",
                "This environment runs an older T3 Code. Update it to schedule a one-time task, or pick another schedule.",
            ));
        }
        let workspace = match self.workspace {
            WorkspaceKind::Root => Workspace::Root {},
            WorkspaceKind::Checkout => match self.checkout.text.trim() {
                "" => {
                    return Err(problem(
                        "Checkout path is required",
                        "Enter the path of the checkout to run in.",
                    ));
                }
                path => Workspace::ExistingWorktree { worktree_path: path.into() },
            },
            WorkspaceKind::Worktree => {
                let picked = self.base_branch.text.trim();
                let base_ref = if picked.is_empty() { base } else { picked }.to_owned();
                Workspace::Worktree { base_ref, start_from_origin: self.from_origin }
            }
        };
        let saved = self.saved.as_deref();
        let mut request = json!({
            "title": title,
            "prompt": prompt,
            "enabled": self.enabled,
            "schedule": schedule,
            "projectId": project,
            "threadId": self.thread,
            "workspaceStrategy": workspace,
            "modelSelection": model,
            "runtimeMode": saved.map_or("full-access", |saved| &saved.runtime_mode),
            "interactionMode": saved.map_or("default", |saved| &saved.interaction_mode),
        });
        if let Some(saved) = saved {
            request["id"] = json!(saved.id);
            request["requireExisting"] = true.into();
            if self.thread.is_none() && saved.thread_id.is_some() {
                request["unbindThread"] = true.into();
            }
        }
        if offers.thread_modes {
            request["threadMode"] = json!(self.thread_mode);
        }
        // Only when it was edited, so that a stale form keeps a mode changed elsewhere.
        if self.send_mode != saved.map_or(SendMode::Queue, |saved| saved.send_mode) {
            request["sendMode"] = json!(self.send_mode);
        }
        if offers.gate {
            let gate = self.gate.text.trim();
            request["gateScript"] = json!((!gate.is_empty()).then_some(gate));
        }
        Ok(request)
    }
}

fn date_time(at: i64) -> Option<DateTimeValue> {
    let time = WallTime::at(at);
    let date = DateValue::new(time.year, time.month, time.day)?;
    Some(DateTimeValue::new(date, TimeValue::hm(time.hour, time.minute)?))
}

fn wall_time(value: DateTimeValue) -> WallTime {
    let (date, time) = (value.date(), value.time());
    WallTime {
        year: date.year(),
        month: date.month(),
        day: date.day(),
        hour: time.hour(),
        minute: time.minute(),
    }
}

/// The project a new automation starts on: a pinned one, else the first.
pub fn default_project(app: &App, environment: &str) -> Option<Id> {
    let projects = app.get::<Store>().projects();
    let mut here: Vec<_> = projects.filter(|(id, _)| &***id == environment).collect();
    here.sort_by_key(|(_, project)| project.pinned_at.is_none());
    here.first().map(|(_, project)| project.id.clone())
}

/// The model an automation without one of its own runs: the project's, then the server's default,
/// then the first that can run.
pub fn default_model(
    app: &App,
    environment: &str,
    project: Option<&str>,
) -> Option<ModelSelection> {
    let configured = project.and_then(|project| {
        let own = app.get::<Store>().project(environment, project)?;
        own.default_model_selection.clone()
    });
    let settings = match project {
        Some(project) => server::project_settings(app, environment, project),
        None => server::settings(app, environment).clone(),
    };
    let settled = settings
        .default_model_selection
        .and_then(|selection| serde_json::from_value(serde_json::to_value(selection).ok()?).ok());
    let runnable = |provider: &&server::ServerProvider| can_run(provider);
    let listed = |selection: &ModelSelection| {
        let provider = server::provider(app, environment, &selection.instance_id);
        provider.filter(runnable).is_some()
    };
    [configured, settled].into_iter().flatten().find(listed).or_else(|| {
        let providers = server::providers(app, environment).iter().filter(runnable);
        let mut models = providers.flat_map(|provider| {
            let models = provider.models.iter().filter(|model| !model.is_legacy);
            models.map(move |model| (provider, model))
        });
        let first = models.clone().next();
        let (provider, model) = models.find(|(_, model)| model.is_default).or(first)?;
        Some(ModelSelection {
            instance_id: provider.instance_id.as_str().into(),
            model: model.slug.as_str().into(),
            options: Value::Null,
        })
    })
}

pub fn can_run(provider: &server::ServerProvider) -> bool {
    provider.enabled
        && provider.installed
        && provider.auth.status != server::AuthStatus::Unauthenticated
        && provider.availability.as_deref() != Some("unavailable")
}

/// The branch a new worktree starts from when none was typed, out of `vcs.listRefs`.
pub fn default_branch(refs: &[Value]) -> String {
    let name = |found: &Value| found["name"].as_str().unwrap_or_default().to_owned();
    let marked = refs.iter().find(|found| found["isDefault"] == true).map(name);
    let usual = || {
        ["main", "master"].into_iter().find_map(|usual| {
            let mut names = refs.iter().map(name);
            names.find(|name| name == usual || name.strip_prefix("origin/") == Some(usual))
        })
    };
    marked.or_else(usual).unwrap_or_else(|| "main".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Offers = Offers { once: true, thread_modes: true, send_mode: true, gate: true };

    fn english() -> Translator {
        Translator::load("en", Default::default())
    }

    fn task(schedule: Value) -> Automation {
        serde_json::from_value(json!({
            "id": "t", "title": "Triage", "prompt": "Go", "enabled": true, "schedule": schedule,
            "projectId": "atlas", "threadId": "bound", "threadMode": "continue",
            "workspaceStrategy": { "type": "existing_worktree", "worktreePath": "/repos/checkout" },
            "modelSelection": { "instanceId": "codex", "model": "gpt" },
            "runtimeMode": "auto", "interactionMode": "plan",
        }))
        .unwrap()
    }

    fn opened(schedule: Value) -> (Automation, Draft) {
        let task = task(schedule);
        (task.clone(), Draft::edit("env".into(), Arc::new(task)))
    }

    fn sent(draft: &Draft, live: &Automation) -> Result<Value, Vec<Problem>> {
        let model = draft.model.as_ref();
        draft.request(&english(), ALL, Some(live), model, "main")
    }

    #[test]
    fn a_saved_automation_comes_back_the_same() {
        for schedule in [
            json!({ "type": "fixed_time", "timeOfDay": "09:05", "weekdays": [1, 3] }),
            json!({ "type": "interval", "everyMs": 90_000 }),
            json!({ "type": "once", "runAt": "2026-11-04T09:30:12.000Z" }),
        ] {
            let (live, draft) = opened(schedule.clone());
            let request = sent(&draft, &live).unwrap();
            assert_eq!(request["schedule"], schedule);
            assert_eq!(
                request["workspaceStrategy"],
                json!({
                    "type": "existing_worktree", "worktreePath": "/repos/checkout"
                })
            );
            assert_eq!(
                (&request["runtimeMode"], &request["threadId"]),
                (&json!("auto"), &json!("bound"))
            );
            assert!(request.get("sendMode").is_none() && request.get("unbindThread").is_none());
        }
    }

    #[test]
    fn moving_away_and_back_restores_the_thread_and_checkout() {
        let (live, mut draft) = opened(json!({ "type": "interval", "everyMs": 60_000 }));
        draft.choose_project("harbor".into());
        assert_eq!((draft.thread.clone(), draft.checkout.text.as_str()), (None, ""));
        assert!(sent(&draft, &live).is_err(), "a checkout path is needed again");
        draft.choose_project("atlas".into());
        assert_eq!(draft.thread.as_deref(), Some("bound"));
        assert_eq!(draft.checkout.text, "/repos/checkout");
        draft.choose_destination(ThreadMode::NewThread);
        assert_eq!(sent(&draft, &live).unwrap()["unbindThread"], true);
    }

    #[test]
    fn every_day_is_no_list_of_days() {
        let (live, mut draft) = opened(json!({ "type": "fixed_time", "timeOfDay": "9:05" }));
        assert_eq!(
            sent(&draft, &live).unwrap()["schedule"],
            json!({
                "type": "fixed_time", "timeOfDay": "09:05"
            })
        );
        for day in 0..=6 {
            draft.toggle_weekday(day);
        }
        assert_eq!(draft.weekdays, BTreeSet::from([6]), "one day always stays");
    }

    #[test]
    fn a_signed_webhook_needs_a_secret_once() {
        let signed = json!({
            "type": "webhook", "signature": { "header": "x-sig", "encoding": "hex", "prefix": "" }
        });
        let (mut live, draft) = opened(signed);
        assert_eq!(sent(&draft, &live).unwrap_err()[0].title, "Signing secret is required");
        live.webhook =
            serde_json::from_value(json!({ "path": "/hook", "url": null, "hasSecret": true })).ok();
        assert!(sent(&draft, &live).is_ok());
    }

    #[test]
    fn new_worktrees_start_from_the_usual_branch() {
        let refs = |list: Value| default_branch(list.as_array().unwrap());
        assert_eq!(
            refs(json!([{ "name": "main" }, { "name": "trunk", "isDefault": true }])),
            "trunk"
        );
        assert_eq!(refs(json!([{ "name": "x" }, { "name": "origin/master" }])), "origin/master");
        assert_eq!(refs(json!([])), "main");
    }
}
