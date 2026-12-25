//! Where a new thread goes.

use rune::Tx;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, RpcError, ThreadRef};
use t3_prefs::server;
use t3_prefs::t;
use t3_store::{ModelSelection, Project, Store, Thread};
use t3_ui::{Toast, toast};

/// Settings and the store each have their own type for the same words on the wire.
fn carry<T: DeserializeOwned>(value: &impl Serialize) -> Option<T> {
    serde_json::from_value(serde_json::to_value(value).ok()?).ok()
}

pub fn failed(app: &mut App, tx: &mut Tx, title: &str, error: &RpcError) {
    let title = t(app, title, &[]);
    toast(app, tx, Toast::error(title).description(error.to_string()));
}

pub fn default_model(app: &App, environment: &str, project: &str) -> Option<ModelSelection> {
    let store = app.get::<Store>();
    let own = store.project(environment, project);
    if let Some(chosen) = own.and_then(|project| project.default_model_selection.clone()) {
        return Some(chosen);
    }
    let settings = server::project_settings(app, environment, project);
    if let Some(chosen) = settings.default_model_selection.as_ref().and_then(carry) {
        return Some(chosen);
    }
    let latest =
        store.threads_of(environment, project).first().map(|it| it.model_selection.clone());
    latest.or_else(|| {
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

/// Opens the new thread page for a project. The thread itself is made with the first message.
pub fn new_thread(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, project: &str) {
    t3_composer::new_thread(app, tx, environment, &project.into());
}

/// The folder for threads without a project, on machines that have one.
pub fn scratch_environment(app: &App) -> Option<EnvironmentId> {
    let has = |id: &EnvironmentId| {
        let root = server::config(app, id).and_then(|config| config.get("scratchWorkspaceRoot"));
        app.environments.contains_key(id) && root.is_some_and(|root| root.is_string())
    };
    let here = match &app.route {
        Route::Thread(thread) => Some(thread.environment.clone()),
        _ => None,
    };
    let first = here.or_else(|| server::primary_environment(app)).filter(has);
    first.or_else(|| {
        let mut others: Vec<_> = app.environments.keys().filter(|id| has(id)).cloned().collect();
        others.sort();
        others.into_iter().next()
    })
}

/// Opens an empty thread that belongs to no project.
pub fn new_thread_without_project(app: &mut App, _: &mut Tx, environment: &EnvironmentId) {
    let home = environment.clone();
    app.call(
        environment,
        "projects.ensureScratch",
        json!({}),
        move |app, tx, answer| match answer {
            Ok(value) => {
                let project = value["projectId"].as_str().unwrap_or_default().to_owned();
                new_thread(app, tx, &home, &project);
            }
            Err(error) => failed(app, tx, "Could not start the thread", &error),
        },
    );
}

/// The project a new thread goes to when none is named: the open thread's, or the last used one.
pub fn current_project(app: &App) -> Option<(EnvironmentId, std::sync::Arc<Project>)> {
    let store = app.get::<Store>();
    let open = |environment: &EnvironmentId, id: &str| {
        let project = store.project(environment, id)?;
        project.archived_at.is_none().then(|| (environment.clone(), project.clone()))
    };
    if let Some(thread) = t3_composer::current(app)
        && let Some((project, _)) = t3_branch::project_folder(app, &thread)
        && let Some(found) = open(&thread.environment, &project.id)
    {
        return Some(found);
    }
    projects_by_use(app).into_iter().next()
}

/// Pinned projects first, then by their latest thread.
pub fn projects_by_use(app: &App) -> Vec<(EnvironmentId, std::sync::Arc<Project>)> {
    let store = app.get::<Store>();
    let mut latest = std::collections::HashMap::new();
    for (environment, thread) in store.threads() {
        let at = latest.entry((environment, &thread.project_id)).or_insert(thread.active_at());
        *at = (*at).max(thread.active_at());
    }
    let mut projects: Vec<_> = store.projects().collect();
    projects.sort_by_cached_key(|(environment, project)| {
        let used = latest.get(&(*environment, &project.id)).copied().unwrap_or(project.created_at);
        std::cmp::Reverse((project.pinned_at.is_some(), used))
    });
    projects.into_iter().map(|(id, project)| (id.clone(), project.clone())).collect()
}

/// Opens a project: its latest thread that is not put away, or a new one.
pub fn open_project(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, project: &str) {
    let store = app.get::<Store>();
    let now = t3_store::Timestamp::now();
    let active = |thread: &&std::sync::Arc<Thread>| {
        let snoozed = store.shell(environment).is_some_and(|shell| shell.is_snoozed(thread, now));
        !thread.is_settled() && !snoozed
    };
    let latest = store.threads_of(environment, project).into_iter().find(active);
    match latest.map(|thread| thread.id.clone()) {
        Some(thread) => {
            let thread = ThreadRef { environment: environment.clone(), thread };
            app.emit(tx, Navigate(Route::Thread(thread)));
        }
        None => new_thread(app, tx, environment, project),
    }
}
