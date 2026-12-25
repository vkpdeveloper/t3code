//! The task form's state, and what it sends.

use std::sync::Arc;

use rune::{LocalTime, TextEdit};
use serde_json::{Value, json};
use t3_core::EnvironmentId;
use t3_prefs::parse_time;
use t3_prefs::types::ModelSelection;

use super::logic::{SHORTEST_INTERVAL, Schedule, Task, ThreadMode, Wall, Workspace, iso};
use super::webhook::{self, Problem, problem};

const DEFAULT_WEBHOOK_PROMPT: &str = "Handle this webhook:\n{{body}}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Fixed,
    Once,
    Interval,
    Webhook,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Worktree,
    Root,
    Checkout,
}

/// What the kit's own time fields hold, read when the form is saved.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clocks {
    pub time: Option<(u8, u8)>,
    pub run_on: Option<Wall>,
}

/// What the server can do and has now, as far as saving depends on it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Offers {
    pub once: bool,
    pub thread_modes: bool,
    pub gate_scripts: bool,
}

pub struct Form {
    pub environment: EnvironmentId,
    /// The task being edited, as it was when the form opened.
    pub task: Option<Arc<Task>>,
    pub title: TextEdit,
    pub prompt: TextEdit,
    pub enabled: bool,
    pub when: When,
    pub minutes: TextEdit,
    /// The stored run time, which is sent back as it is unless someone changed it.
    pub saved_run_at: Option<String>,
    /// From Sunday.
    pub weekdays: [bool; 7],
    pub project: String,
    pub thread: Option<String>,
    pub thread_mode: ThreadMode,
    pub steers: bool,
    pub place: Place,
    /// Empty for the project's default branch.
    pub base_ref: String,
    pub from_origin: bool,
    pub checkout: TextEdit,
    /// `None` until someone picks one, for the project's default.
    pub model: Option<ModelSelection>,
    pub gate_script: TextEdit,
    pub webhook: webhook::Form,
    runtime_mode: String,
    interaction_mode: String,
    pub saving: bool,
}

impl Form {
    pub fn new(environment: EnvironmentId, project: String) -> Self {
        Self {
            environment,
            task: None,
            title: TextEdit::new(""),
            prompt: TextEdit::new(""),
            enabled: true,
            when: When::Fixed,
            minutes: TextEdit::new("15"),
            saved_run_at: None,
            weekdays: [false, true, true, true, true, true, false],
            project,
            thread: None,
            thread_mode: ThreadMode::NewThread,
            steers: false,
            place: Place::Worktree,
            base_ref: String::new(),
            from_origin: true,
            checkout: TextEdit::new(""),
            model: None,
            gate_script: TextEdit::new(""),
            webhook: webhook::Form::new(&webhook::Settings::default()),
            runtime_mode: "full-access".into(),
            interaction_mode: "default".into(),
            saving: false,
        }
    }

    pub fn edit(environment: EnvironmentId, task: Arc<Task>) -> Self {
        let mut form = Self::new(environment, task.project_id.clone());
        form.title = TextEdit::new(task.title.clone());
        form.prompt = TextEdit::new(task.prompt.clone());
        form.enabled = task.enabled;
        form.weekdays = [true; 7];
        match &task.schedule {
            Schedule::Interval { every_ms } => {
                form.when = When::Interval;
                let minutes = (*every_ms as f64 / SHORTEST_INTERVAL as f64).max(1.0);
                form.minutes = TextEdit::new(minutes.to_string());
            }
            Schedule::FixedTime { weekdays, .. } => {
                if let Some(days) = weekdays.as_ref().filter(|days| !days.is_empty()) {
                    form.weekdays = std::array::from_fn(|day| days.contains(&(day as u8)));
                }
            }
            Schedule::Once { run_at } => {
                form.when = When::Once;
                form.saved_run_at = Some(run_at.clone());
            }
            Schedule::Webhook(settings) => {
                form.when = When::Webhook;
                form.webhook = webhook::Form::new(settings);
            }
        }
        form.thread.clone_from(&task.thread_id);
        form.thread_mode = task.thread_mode();
        form.steers = task.send_mode() == "auto";
        form.model = Some(task.model_selection.clone());
        form.runtime_mode.clone_from(&task.runtime_mode);
        form.interaction_mode.clone_from(&task.interaction_mode);
        form.gate_script = TextEdit::new(task.gate_script.clone().unwrap_or_default());
        form.set_workspace(&task.workspace_strategy);
        form.task = Some(task);
        form
    }

    fn set_workspace(&mut self, workspace: &Workspace) {
        self.base_ref.clear();
        self.checkout = TextEdit::new("");
        self.from_origin = true;
        match workspace {
            Workspace::Root => self.place = Place::Root,
            Workspace::ExistingWorktree { worktree_path } => {
                self.place = Place::Checkout;
                self.checkout = TextEdit::new(worktree_path.clone());
            }
            Workspace::Worktree { base_ref, start_from_origin } => {
                self.place = Place::Worktree;
                self.base_ref.clone_from(base_ref);
                self.from_origin = start_from_origin.unwrap_or(false);
            }
        }
    }

    /// Leaves the thread but keeps the mode. New threads stay out of the shared checkout.
    pub fn unbind(&mut self) {
        if self.thread.take().is_some() && self.place == Place::Root {
            self.place = Place::Worktree;
            self.from_origin = true;
        }
    }

    pub fn set_thread_mode(&mut self, mode: ThreadMode) {
        if mode == ThreadMode::NewThread {
            self.unbind();
        }
        self.thread_mode = mode;
    }

    /// Back in the task's own project, its saved thread and workspace return.
    pub fn set_project(&mut self, project: &str) {
        if self.project == project {
            return;
        }
        self.project = project.to_owned();
        let Some(task) = self.task.clone().filter(|task| task.project_id == project) else {
            self.unbind();
            self.base_ref.clear();
            self.checkout = TextEdit::new("");
            return;
        };
        self.set_workspace(&task.workspace_strategy);
        self.thread.clone_from(&task.thread_id);
        if self.thread_mode == ThreadMode::NewThread {
            self.unbind();
        }
    }

    pub fn set_environment(&mut self, environment: EnvironmentId, project: String) {
        self.unbind();
        self.environment = environment;
        self.project = project;
        self.model = None;
        self.base_ref.clear();
        self.from_origin = true;
        self.checkout = TextEdit::new("");
    }

    pub fn set_when(&mut self, when: When) {
        self.when = when;
        if when == When::Webhook && self.prompt.text.trim().is_empty() {
            self.prompt = TextEdit::new(DEFAULT_WEBHOOK_PROMPT);
        }
    }

    /// Turns a day on or off, keeping at least one.
    pub fn toggle_day(&mut self, day: usize) {
        self.weekdays[day] = !self.weekdays[day];
        if self.weekdays == [false; 7] {
            self.weekdays[day] = true;
        }
    }

    /// The task to save, or why it cannot be. `live` is the task as the server has it now, `base`
    /// the branch an empty choice stands for.
    pub fn input(
        &self,
        clocks: Clocks,
        offers: Offers,
        live: Option<&Task>,
        model: Option<&ModelSelection>,
        base: &str,
        runtime_ceiling: Option<&str>,
    ) -> Result<Value, Problem> {
        let (title, prompt) = (self.title.text.trim(), self.prompt.text.trim());
        let model =
            model.filter(|_| !title.is_empty() && !prompt.is_empty() && !self.project.is_empty());
        let model = model.ok_or(problem(
            "Scheduled task is incomplete",
            "Add a title, prompt, project, and model.",
        ))?;
        let schedule = self.schedule(clocks, offers, live)?;
        let workspace = match self.place {
            Place::Root => json!({"type": "root"}),
            Place::Checkout => {
                let path = self.checkout.text.trim();
                if path.is_empty() {
                    let why = "Enter the path of the checkout to run in.";
                    return Err(problem("Checkout path is required", why));
                }
                json!({"type": "existing_worktree", "worktreePath": path})
            }
            Place::Worktree => {
                let base = if self.base_ref.is_empty() { base } else { &self.base_ref };
                json!({"type": "worktree", "baseRef": base, "startFromOrigin": self.from_origin})
            }
        };
        let mut input = json!({
            "title": title,
            "prompt": prompt,
            "enabled": self.enabled,
            "schedule": schedule,
            "projectId": self.project,
            "threadId": self.thread,
            "workspaceStrategy": workspace,
            "modelSelection": model,
            "runtimeMode": within(&self.runtime_mode, runtime_ceiling),
            "interactionMode": self.interaction_mode,
            "creationSource": "web",
        });
        if let Some(task) = &self.task {
            input["id"] = task.id.clone().into();
            input["requireExisting"] = true.into();
            if task.thread_id.is_some() && self.thread.is_none() {
                input["unbindThread"] = true.into();
            }
        }
        if offers.thread_modes {
            input["threadMode"] = self.thread_mode.id().into();
        }
        // Only a changed mode is sent, so an old form keeps one that was changed elsewhere.
        let send_mode = if self.steers { "auto" } else { "queue" };
        if send_mode != self.task.as_ref().map_or("queue", |task| task.send_mode()) {
            input["sendMode"] = send_mode.into();
        }
        if offers.gate_scripts {
            let script = self.gate_script.text.trim();
            input["gateScript"] = Some(script).filter(|script| !script.is_empty()).into();
        }
        Ok(input)
    }

    fn schedule(
        &self,
        clocks: Clocks,
        offers: Offers,
        live: Option<&Task>,
    ) -> Result<Value, Problem> {
        const TIME: &str = "Invalid run time";
        match self.when {
            When::Fixed => {
                let (hour, minute) = clocks.time.ok_or(problem(TIME, "Pick a time."))?;
                let mut schedule =
                    json!({"type": "fixed_time", "timeOfDay": format!("{hour:02}:{minute:02}")});
                if self.weekdays.contains(&false) {
                    let days = (0..7).filter(|day| self.weekdays[*day]);
                    schedule["weekdays"] = days.collect::<Vec<_>>().into();
                }
                Ok(schedule)
            }
            When::Once if !offers.once => Err(problem(
                "Once is not available here",
                "This environment runs an older T3 Code. Update it to schedule a one-time task, or \
                 pick another schedule.",
            )),
            When::Once => {
                let wall = clocks.run_on.ok_or(problem(TIME, "Pick a date and time."))?;
                let saved = self.saved_run_at.as_deref().and_then(parse_time);
                let kept = saved.is_some_and(|at| Wall::of(LocalTime::at(at)) == wall);
                if let Some(run_at) = self.saved_run_at.as_ref().filter(|_| kept) {
                    return Ok(json!({"type": "once", "runAt": run_at}));
                }
                let why = "That time does not exist in your time zone.";
                let at = wall.instant(saved, &LocalTime::at).ok_or(problem(TIME, why))?;
                Ok(json!({"type": "once", "runAt": iso(at)}))
            }
            When::Interval => {
                let minutes = self.minutes.text.trim().parse::<f64>().unwrap_or(0.0);
                let every = (minutes * SHORTEST_INTERVAL as f64).round();
                // The most a JavaScript number holds exactly, which is what the server takes.
                if !(SHORTEST_INTERVAL as f64..=9_007_199_254_740_991.0).contains(&every) {
                    let why = "Enter an interval of at least one minute.";
                    return Err(problem("Invalid interval", why));
                }
                Ok(json!({"type": "interval", "everyMs": every as i64}))
            }
            When::Webhook => {
                let is_webhook = |task: &Task| task.is_webhook();
                let opened = self.task.as_deref().is_some_and(is_webhook);
                let now = live.is_some_and(is_webhook);
                let secret = live.and_then(|task| task.webhook.as_ref());
                let has_secret = now && secret.is_some_and(|endpoint| endpoint.has_secret);
                self.webhook.schedule(live.is_some() && !(opened && now), has_secret)
            }
        }
    }
}

/// The mode, or the most an organization's policy allows.
fn within<'a>(mode: &'a str, ceiling: Option<&'a str>) -> &'a str {
    const MODES: [&str; 4] = ["approval-required", "auto-accept-edits", "auto", "full-access"];
    let rank = |mode: &str| MODES.iter().position(|known| *known == mode);
    match ceiling {
        Some(ceiling) if rank(mode) > rank(ceiling) && rank(ceiling).is_some() => ceiling,
        _ => mode,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ModelSelection {
        ModelSelection { instance_id: "codex".into(), model: "m".into(), options: None }
    }

    fn typed() -> Form {
        let mut form = Form::new("local".into(), "p".into());
        form.title = TextEdit::new(" T ");
        form.prompt = TextEdit::new("P");
        form
    }

    fn save(form: &Form, live: Option<&Task>) -> Result<Value, Problem> {
        let clocks = Clocks { time: Some((9, 5)), run_on: None };
        let offers = Offers { once: true, thread_modes: true, gate_scripts: true };
        form.input(clocks, offers, live, Some(&model()), "main", None)
    }

    fn task(schedule: Value, thread: Option<&str>) -> Arc<Task> {
        let task = json!({
            "id": "t", "title": "T", "prompt": "P", "enabled": true, "schedule": schedule,
            "projectId": "p", "threadId": thread, "workspaceStrategy": {"type": "root"},
            "modelSelection": model(), "runtimeMode": "full-access", "interactionMode": "default",
            "nextRunAt": null, "lastRunAt": null, "lastRunStatus": "never", "lastRunError": null,
            "runCount": 0,
        });
        Arc::new(serde_json::from_value(task).unwrap())
    }

    #[test]
    fn a_new_task_runs_on_weekdays_in_a_worktree() {
        let input = save(&typed(), None).unwrap();
        assert_eq!(input["title"], "T");
        let schedule =
            json!({"type": "fixed_time", "timeOfDay": "09:05", "weekdays": [1, 2, 3, 4, 5]});
        assert_eq!(input["schedule"], schedule);
        assert_eq!(input["workspaceStrategy"]["baseRef"], "main");
        assert_eq!(input["gateScript"], Value::Null);
        assert_eq!(input.get("sendMode"), None);
        assert_eq!(input.get("id"), None);
    }

    #[test]
    fn leaving_a_thread_says_so_and_leaves_its_checkout() {
        let task = task(json!({"type": "interval", "everyMs": 90_000}), Some("a"));
        let mut form = Form::edit("local".into(), task.clone());
        assert_eq!(save(&form, Some(&task)).unwrap()["schedule"]["everyMs"], 90_000);
        form.set_thread_mode(ThreadMode::NewThread);
        let input = save(&form, Some(&task)).unwrap();
        assert_eq!(input["unbindThread"], true);
        assert_eq!(input["workspaceStrategy"]["type"], "worktree");
        form.set_thread_mode(ThreadMode::Continue);
        form.set_project("other");
        form.set_project("p");
        assert_eq!(form.thread.as_deref(), Some("a"));
        assert_eq!(form.place, Place::Root);
    }

    #[test]
    fn a_schedule_turned_into_a_webhook_sends_everything() {
        let task = task(json!({"type": "interval", "everyMs": 90_000}), None);
        let mut form = Form::edit("local".into(), task.clone());
        form.set_when(When::Webhook);
        let schedule = &save(&form, Some(&task)).unwrap()["schedule"];
        assert_eq!((&schedule["filters"], &schedule["dedupe"]), (&json!([]), &json!({})));
    }

    #[test]
    fn a_policy_lowers_the_mode_a_task_runs_in() {
        assert_eq!(within("full-access", Some("auto")), "auto");
        assert_eq!(within("approval-required", Some("auto")), "approval-required");
        assert_eq!(within("full-access", None), "full-access");
    }
}
