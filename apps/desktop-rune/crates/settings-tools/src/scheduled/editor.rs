//! The form that makes and changes a task, over whatever page is open.

use rune::{LocalTime, Tx};
use rune_kit::{DateTimeFieldState, DateTimeValue, DateValue, TimeFieldState, TimeValue};
use t3_core::App;
use t3_prefs::types::ModelSelection;
use t3_prefs::{parse_time, server};
use t3_store::Store;
use t3_ui::{Button, Dialog, close, is_open, open};

use super::form::{Clocks, Form, Offers, Place, When};
use super::logic::{Schedule, Wall};
use super::webhook::MOST_FILTERS;
use super::{Scheduled, feed, fields, follow, refs, rest, state, task, webhook_denial};
use crate::common::{failed, t, without};
use crate::model_select::{first_model, runnable};
use crate::scope;

const DIALOG: &str = "scheduled-task";

pub fn form(app: &mut App) -> Option<&mut Form> {
    state(app).form.as_mut()
}

/// Opens the form. `time` is when a new task runs, 09:00 unless given.
pub fn begin(app: &mut App, tx: &mut Tx, form: Form, time: Option<(u8, u8)>) {
    let saved = form.task.as_ref().and_then(|task| match &task.schedule {
        Schedule::FixedTime { time_of_day, .. } => {
            let (hour, minute) = time_of_day.split_once(':')?;
            Some((hour.parse().ok()?, minute.parse().ok()?))
        }
        _ => None,
    });
    let (hour, minute) = time.or(saved).unwrap_or((9, 0));
    let run_on = form.saved_run_at.as_deref().and_then(parse_time);
    follow(app, &form.environment);
    let state = state(app);
    state.time = TimeFieldState::new(TimeValue::hm(hour, minute));
    state.run_on = DateTimeFieldState::new(run_on.and_then(on_the_clock));
    state.refs = None;
    state.form = Some(form);
    refs::ask(app);
    open(app, tx, DIALOG);
}

fn end(app: &mut App, tx: &mut Tx) {
    close(app, tx, DIALOG);
    forget(app, tx);
}

/// Drops what was typed, the signing secret with it.
fn forget(app: &mut App, _: &mut Tx) {
    state(app).form = None;
    state(app).refs = None;
    let route = app.route.clone();
    rest(app, &route);
}

pub fn on_the_clock(at: i64) -> Option<DateTimeValue> {
    let wall = Wall::of(LocalTime::at(at));
    let date = DateValue::new(wall.year, wall.month as u8, wall.day as u8)?;
    Some(DateTimeValue::new(date, TimeValue::hm(wall.hour as u8, wall.minute as u8)?))
}

fn clocks(app: &App) -> Clocks {
    let state = app.get::<Scheduled>();
    let run_on = state.run_on.value().map(|value| {
        let (date, time) = (value.date(), value.time());
        Wall {
            year: date.year(),
            month: date.month().into(),
            day: date.day().into(),
            hour: time.hour().into(),
            minute: time.minute().into(),
        }
    });
    Clocks { time: state.time.value().map(|time| (time.hour(), time.minute())), run_on }
}

/// The projects a task can run in, pinned ones first.
pub fn projects<'a>(app: &'a App, environment: &str) -> Vec<&'a t3_store::Project> {
    let open = app.get::<Store>().projects();
    let mut open: Vec<_> =
        open.filter(|(id, _)| &***id == environment).map(|(_, project)| &**project).collect();
    open.sort_by_key(|project| (project.pinned_at.is_none(), project.title.to_lowercase()));
    open
}

/// The project a new task starts with: the one the page shows, else the first.
pub fn first_project(app: &App, environment: &str) -> String {
    let shown = scope::project(app)
        .filter(|_| scope::environment(app).as_deref() == Some(environment))
        .map(|id| id.to_string());
    let first = || projects(app, environment).first().map(|project| project.id.to_string());
    shown.or_else(first).unwrap_or_default()
}

/// The picked model while its provider is there, else what new threads in the project use.
pub fn model(app: &App, form: &Form) -> Option<ModelSelection> {
    let environment = &*form.environment;
    let provider = |model: &ModelSelection| server::provider(app, environment, &model.instance_id);
    let picked = form.model.clone().filter(|model| provider(model).is_some_and(|p| p.enabled));
    let works = |model: &ModelSelection| {
        provider(model).filter(|provider| runnable(provider)).is_some_and(|provider| {
            let hidden = server::model_preferences(app, environment).get(&model.instance_id);
            let hidden = hidden.is_some_and(|p| p.hidden_models.contains(&model.model));
            let found = provider.models.iter().find(|found| found.slug == model.model);
            !hidden && found.is_some_and(|found| !found.is_legacy)
        })
    };
    let project = || server::project_settings(app, environment, &form.project);
    let of_project = || project().default_model_selection.filter(works);
    let of_server =
        || server::settings(app, environment).default_model_selection.clone().filter(works);
    picked
        .or_else(of_project)
        .or_else(of_server)
        .or_else(|| first_model(app, environment, |_| true))
}

/// Whether the server can take a save now.
fn can_save(app: &App, form: &Form) -> bool {
    let environment = &*form.environment;
    let loaded = feed(app, environment).is_some_and(|feed| feed.ready().is_some());
    let gone = form.task.as_ref().is_some_and(|saved| task(app, environment, &saved.id).is_none());
    let finding =
        form.place == Place::Worktree && form.base_ref.is_empty() && refs::default(app).is_none();
    let has_project = app.get::<Store>().project(environment, &form.project).is_some();
    let denied =
        form.enabled && form.when == When::Webhook && webhook_denial(app, environment).is_some();
    let connected = app.environments.contains_key(environment);
    connected && loaded && !form.saving && !gone && !denied && !(finding && has_project)
}

pub fn offers(app: &App, environment: &str) -> Offers {
    let can = |name: &str| server::capability(app, environment, name);
    Offers {
        once: can("oneTimeSchedules"),
        thread_modes: can("scheduledTaskThreadModes"),
        gate_scripts: can("scheduledTaskGateScripts"),
    }
}

pub fn save(app: &mut App, tx: &mut Tx) {
    let Some(form) = app.get::<Scheduled>().form.as_ref().filter(|form| can_save(app, form)) else {
        return;
    };
    let environment = form.environment.clone();
    let live = form.task.as_ref().and_then(|saved| task(app, &environment, &saved.id));
    let policy = server::config(app, &environment).and_then(|config| config.get("managedPolicy"));
    let ceiling = policy.and_then(|policy| policy["limits"]["maxRuntimeMode"].as_str());
    let base = refs::default(app).unwrap_or_else(|| "main".into());
    let (offers, model) = (offers(app, &environment), model(app, form));
    let live = live.map(|task| &**task);
    let input = match form.input(clocks(app), offers, live, model.as_ref(), &base, ceiling) {
        Ok(input) => input,
        Err(wrong) => {
            let most = if wrong.title == "Invalid filter" { MOST_FILTERS } else { 24 * 60 };
            let names = [("number", &*wrong.number.to_string()), ("max", &*most.to_string())];
            let (title, why) = (t(app, wrong.title, &[]), t(app, wrong.why, &names));
            return failed(app, tx, title, why);
        }
    };
    let secrets = vec![form.webhook.secret.text.trim().to_owned()];
    state(app).form.as_mut().expect("the form just read").saving = true;
    tx.animated();
    app.call(&environment, "scheduledTasks.upsert", input, move |app, tx, done| {
        tx.animated();
        match done {
            Ok(_) => end(app, tx),
            Err(why) => {
                if let Some(form) = self::form(app) {
                    form.saving = false;
                }
                let title = t(app, "Could not save scheduled task", &[]);
                failed(app, tx, title, without(&why.to_string(), &secrets));
            }
        }
    });
}

/// Changes the form from a control's handler.
pub fn change(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut Form)) {
    if let Some(form) = form(app) {
        change(form);
        tx.animated();
    }
}

pub fn dialog(app: &App) {
    let shown = app.get::<Scheduled>().form.as_ref().filter(|_| is_open(app, DIALOG));
    let Some(form) = shown else { return };
    let title = if form.task.is_some() { "Edit task" } else { "New task" };
    let about = "Run a prompt automatically on an interval, at a fixed time, once at a set date, \
                 or when a webhook is called.";
    let save_label = if form.task.is_some() { "Save task" } else { "Create task" };
    let mut calendar = Vec::new();
    // Escape and Cancel close it. A press outside must not throw away what was typed.
    Dialog::new(DIALOG, t(app, title, &[]))
        .description(t(app, about, &[]))
        .width(576.0)
        .alert()
        .locked(form.saving)
        .on_close(forget)
        .build(app, |dialog| {
            let cancel = Button::new(t(app, "Cancel", &[]))
                .key("scheduled-task-cancel")
                .disabled(form.saving)
                .on_press(end);
            let save = Button::new(t(app, save_label, &[]))
                .key("scheduled-task-save")
                .primary()
                .disabled(!can_save(app, form))
                .on_press(save);
            dialog.child(fields::view(app, form, &mut calendar)).action(cancel).action(save)
        });
    // After the dialog, so the calendar opens over it.
    app.popups(|popups| popups.append(&mut calendar));
}
