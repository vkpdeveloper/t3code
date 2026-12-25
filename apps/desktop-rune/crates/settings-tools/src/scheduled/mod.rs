//! Settings, Scheduled tasks: prompts that run on their own, and the form that makes them.

mod deliveries;
mod editor;
mod fields;
mod form;
mod list;
mod logic;
mod refs;
mod schedule_fields;
mod webhook;
mod webhook_fields;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rune::{Tx, el};
use rune_kit::{DateTimeFieldState, TimeFieldState};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, Slot, StreamEvent, Subscription, intent};

use crate::common::{Load, failed, t};
use crate::scope;
use form::Form;
use logic::{Feed, Task};

const PAGE: &str = "scheduled-tasks";

struct Tasks {
    tasks: Vec<Arc<Task>>,
    time_zone: Option<String>,
}

impl Tasks {
    fn find(&self, id: &str) -> Option<&Arc<Task>> {
        self.tasks.iter().find(|task| task.id == id)
    }
}

#[derive(Default)]
struct Followed {
    feed: Load<Tasks>,
    live: Option<Subscription>,
}

#[derive(Default)]
struct Scheduled {
    feeds: HashMap<EnvironmentId, Followed>,
    /// Tasks with a change on its way.
    busy: HashSet<(String, String)>,
    ticking: bool,
    form: Option<Form>,
    /// Beside the form, since the kit's fields need state that is always there.
    time: TimeFieldState,
    run_on: DateTimeFieldState,
    refs: Option<refs::Refs>,
    /// A task to edit once its server has sent it.
    wanted: Option<(EnvironmentId, String)>,
    deliveries: Option<deliveries::Deliveries>,
}

fn state(app: &mut App) -> &mut Scheduled {
    app.get_mut::<Scheduled>()
}

fn feed<'a>(app: &'a App, environment: &str) -> Option<&'a Load<Tasks>> {
    app.get::<Scheduled>().feeds.get(environment).map(|followed| &followed.feed)
}

fn task<'a>(app: &'a App, environment: &str, id: &str) -> Option<&'a Arc<Task>> {
    feed(app, environment)?.ready()?.find(id)
}

pub fn register(app: &mut App) {
    app.insert(Scheduled::default());
    app.fill(Slot::Settings(PAGE), list::view);
    // The page draws the form itself, which keeps toasts and questions above it.
    app.fill(Slot::Overlay("scheduled-task"), |app, _| {
        if !app.shows(&Route::Settings(PAGE)) {
            editor::dialog(app);
        }
        el()
    });
    app.on::<scope::ScopeChanged>(|app, tx, _| {
        if app.shows(&Route::Settings(PAGE)) {
            load(app, tx);
        }
    });
    app.on::<intent::Connected>(|app, _, intent::Connected(environment)| {
        if let Some(followed) = state(app).feeds.get_mut(environment) {
            followed.live = None;
            follow(app, environment);
        }
    });
    app.on::<intent::ModalChanged>(|app, tx, to| {
        if to.0 != Some(Route::Settings(PAGE)) {
            deliveries::end(app, tx);
            rest(app);
        }
    });
}

/// Opens the form for a task from anywhere, once its server has sent it.
pub fn open_editor(app: &mut App, tx: &mut Tx, environment: &str, task: &str) {
    let environment = EnvironmentId::from(environment);
    if !app.environments.contains_key(&environment) {
        let title = t(app, "Environment disconnected", &[]);
        let why = t(app, "Reconnect this environment and try again.", &[]);
        return failed(app, tx, title, why);
    }
    state(app).wanted = Some((environment.clone(), task.to_owned()));
    follow(app, &environment);
    open_wanted(app, tx);
}

fn open_wanted(app: &mut App, tx: &mut Tx) {
    let Some((environment, id)) = app.get::<Scheduled>().wanted.clone() else { return };
    let (title, why) = match feed(app, &environment) {
        None | Some(Load::Loading) => return,
        Some(Load::Failed(why)) => (t(app, "Could not load scheduled tasks", &[]), why.clone()),
        Some(Load::Ready(tasks)) => match tasks.find(&id).cloned() {
            Some(task) => {
                state(app).wanted = None;
                return editor::begin(app, tx, Form::edit(environment, task), None);
            }
            None => (
                t(app, "Task unavailable", &[]),
                t(app, "This scheduled task no longer exists.", &[]),
            ),
        },
    };
    state(app).wanted = None;
    rest(app);
    failed(app, tx, title, why);
}

fn load(app: &mut App, _: &mut Tx) {
    if let Some(environment) = scope::environment(app) {
        follow(app, &environment);
    }
    tick(app);
}

/// Keeps "in 5m" true while the page shows, once a minute.
fn tick(app: &mut App) {
    if std::mem::replace(&mut state(app).ticking, true) {
        return;
    }
    t3_ui::after(app, Duration::from_secs(60), |app, _| {
        state(app).ticking = false;
        if app.shows(&Route::Settings(PAGE)) {
            tick(app);
        }
    });
}

/// Stops following servers once nothing on screen needs them.
fn rest(app: &mut App) {
    let shown = app.shows(&Route::Settings(PAGE));
    let state = state(app);
    if !shown && state.form.is_none() && state.wanted.is_none() {
        state.feeds.clear();
    }
}

fn follow(app: &mut App, environment: &EnvironmentId) {
    let followed = app.get::<Scheduled>().feeds.get(environment);
    if followed.is_some_and(|followed| followed.live.is_some()) {
        return;
    }
    let id = environment.clone();
    let on = move |app: &mut App, tx: &mut Tx, event| received(app, tx, &id, event);
    let live = app.subscribe(environment, "scheduledTasks.subscribe", json!({}), on);
    if live.is_some() {
        let followed = state(app).feeds.entry(environment.clone()).or_default();
        followed.live = live;
        if matches!(followed.feed, Load::Failed(_)) {
            followed.feed = Load::Loading;
        }
    }
}

fn received(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, event: StreamEvent) {
    let Some(followed) = state(app).feeds.get_mut(environment) else { return };
    match event {
        StreamEvent::Values(values) => {
            // Each value is every task, so only the newest matters.
            let Some(feed) = values.into_iter().last() else { return };
            let Feed { tasks, time_zone } = serde_json::from_value(feed).unwrap_or_default();
            // A task from a newer server that does not read here must not hide the others.
            let tasks = tasks.into_iter().filter_map(|task| serde_json::from_value(task).ok());
            let tasks = tasks.map(Arc::new).collect();
            followed.feed = Load::Ready(Tasks { tasks, time_zone });
        }
        StreamEvent::End(end) => {
            followed.live = None;
            if let Err(why) = end {
                followed.feed.settle(Err(why));
            }
        }
    }
    tx.animated();
    open_wanted(app, tx);
}

fn can_operate(app: &App, environment: &str) -> bool {
    app.environments.contains_key(environment)
        && t3_settings_connections::permission(app, environment, "orchestration:operate")
            == Some(true)
}

fn is_busy(app: &App, environment: &str, id: &str) -> bool {
    app.get::<Scheduled>().busy.contains(&(environment.to_owned(), id.to_owned()))
}

/// Changes one task on the server, whose next snapshot shows it.
fn act(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    id: &str,
    method: &str,
    input: Value,
    failure: String,
) {
    let key = (environment.to_owned(), id.to_owned());
    if !can_operate(app, environment) || !state(app).busy.insert(key.clone()) {
        return;
    }
    tx.animated();
    app.call(environment, method, input, move |app, tx, done| {
        state(app).busy.remove(&key);
        tx.animated();
        if let Err(why) = done {
            failed(app, tx, failure, why.to_string());
        }
    });
}

/// Why an organization's policy refuses webhook tasks here, `None` while it allows them.
fn webhook_denial(app: &App, environment: &str) -> Option<String> {
    let policy = t3_prefs::server::config(app, environment)?.get("managedPolicy")?;
    let organization = policy["organization"].as_str().unwrap_or_default();
    let line = "{organization}'s policy does not allow webhook tasks.";
    (policy["limits"]["webhookTasks"] == false)
        .then(|| t(app, line, &[("organization", organization)]))
}
