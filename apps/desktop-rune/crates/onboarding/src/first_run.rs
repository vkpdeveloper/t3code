//! Decides whether this is a first run, which opens the welcome page in place of the home page.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, StreamEvent, Subscription};
use t3_prefs::{client, server};
use t3_store::{Project, Store, Thread, Timestamp};

use crate::import::same_path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Decision {
    /// The server has not said enough yet.
    #[default]
    Pending,
    App,
    Welcome,
}

#[derive(Default)]
pub struct FirstRun {
    pub decision: Decision,
    /// The server's `welcome`, with what it made by itself when it started.
    started: Option<Value>,
    feed: Option<Subscription>,
}

pub fn connected(app: &mut App, environment: &EnvironmentId) {
    let decided = app.get::<FirstRun>().decision != Decision::Pending;
    if decided || server::primary_environment(app).as_ref() != Some(environment) {
        return;
    }
    let feed =
        app.subscribe(environment, "subscribeServerLifecycle", json!({}), |app, tx, event| {
            let StreamEvent::Values(values) = event else { return };
            let welcome = values.into_iter().rev().find(|event| event["type"] == "welcome");
            let Some(mut welcome) = welcome else { return };
            app.get_mut::<FirstRun>().started = Some(welcome["payload"].take());
            decide(app, tx);
        });
    app.get_mut::<FirstRun>().feed = feed;
}

/// Looks again after anything the decision rests on changed.
pub fn decide(app: &mut App, tx: &mut Tx) {
    if app.get::<FirstRun>().decision != Decision::Pending {
        return;
    }
    let decision = if client::settings(app).onboarding_completed_at.is_some() {
        Decision::App
    } else {
        look(app)
    };
    match decision {
        Decision::Pending => return,
        Decision::App => complete(app, tx),
        Decision::Welcome => {}
    }
    let first_run = app.get_mut::<FirstRun>();
    first_run.decision = decision;
    first_run.feed = None;
    // A page that was opened directly stays: setup never locks anyone out of the app.
    if decision == Decision::Welcome && app.route == Route::Home {
        app.emit(tx, Navigate(Route::Page("welcome")));
    }
}

/// Setup is over, whether it was finished or never needed.
pub fn complete(app: &mut App, tx: &mut Tx) {
    if client::settings(app).onboarding_completed_at.is_none() {
        let now = Timestamp::now().to_iso();
        client::update(app, tx, |settings| settings.onboarding_completed_at = Some(now));
    }
    app.get_mut::<FirstRun>().decision = Decision::App;
}

fn look(app: &App) -> Decision {
    let store = app.get::<Store>();
    // Cached shells can be out of date, and only the servers know.
    let live = |home: &EnvironmentId| {
        store.shell(home).is_some_and(|shell| shell.is_loaded() && !shell.is_stale())
    };
    let Some(home) = server::primary_environment(app) else { return Decision::Pending };
    if !app.environments.keys().all(live) || !live(&home) {
        return Decision::Pending;
    }
    let projects: Vec<_> = store.projects().map(|(_, project)| &**project).collect();
    let threads: Vec<_> = store.threads().map(|(_, thread)| &**thread).collect();
    if projects.len() > 1 || threads.len() > 1 {
        return Decision::App;
    }
    let started = app.get::<FirstRun>().started.as_ref();
    let started = started.filter(|started| started["bootstrapStatus"] != "pending");
    match started {
        None => Decision::Pending,
        Some(started) if is_fresh(started, &projects, &threads) => Decision::Welcome,
        Some(_) => Decision::App,
    }
}

/// `npx t3` opens the folder it runs in as a project with an empty thread. Alone and untouched,
/// those still make a first run.
fn is_fresh(started: &Value, projects: &[&Project], threads: &[&Thread]) -> bool {
    let made = |flag: &str, id: &str, found: &str| started[flag] == true && started[id] == found;
    let project_is_made = projects.iter().all(|project| {
        made("bootstrapProjectCreated", "bootstrapProjectId", &project.id)
            && started["cwd"].as_str().map(same_path) == Some(same_path(&project.workspace_root))
    });
    let thread_is_made = threads.iter().all(|thread| {
        projects.iter().any(|project| project.id == thread.project_id)
            && made("bootstrapThreadCreated", "bootstrapThreadId", &thread.id)
            && thread.latest_run_id.is_none()
            && thread.latest_user_message_at.is_none()
    });
    project_is_made && thread_is_made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_the_server_made_is_fresh() {
        let project =
            Project { id: "p".into(), workspace_root: "/work/app".into(), ..Project::default() };
        let thread = Thread { id: "t".into(), project_id: "p".into(), ..Thread::default() };
        let started = json!({
            "cwd": "/work/app/", "bootstrapProjectId": "p", "bootstrapThreadId": "t",
            "bootstrapProjectCreated": true, "bootstrapThreadCreated": true,
        });
        assert!(is_fresh(&started, &[], &[]));
        assert!(is_fresh(&started, &[&project], &[&thread]));

        let mut reused = started.clone();
        reused["bootstrapProjectCreated"] = false.into();
        assert!(!is_fresh(&reused, &[&project], &[]));
        let used = Thread { latest_run_id: Some("run".into()), ..thread };
        assert!(!is_fresh(&started, &[&project], &[&used]));
    }
}
