//! The welcome page's state: which computer it sets up, how it was opened and how it ends.

use std::cell::OnceCell;

use rune::{Pixels, Tx};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{server, t};
use t3_store::Id;
use t3_ui::{Toast, toast};

use crate::agents;
use crate::first_run::{self, FirstRun};
use crate::import::{self, Import};
use crate::phone;
use crate::setup::{self, Setup};

#[derive(Default)]
pub struct Welcome {
    /// The computer being set up.
    pub environment: Option<EnvironmentId>,
    /// Where Back goes. A first run has no way back.
    pub back: Option<Route>,
    pub setup: Setup,
    pub import: Import,
    /// The agents to add. `None` until the checks are done, which open it if they find nothing.
    pub more_open: Option<bool>,
    /// Opened by itself, not to do one part of the setup.
    pub is_first_run: bool,
    pub phone_open: bool,
    /// The phone's part looks again every so often.
    pub phone_checks: bool,
    pub phone_code: OnceCell<Option<Pixels>>,
    shown: bool,
    /// An agent to set up as soon as the server lists it.
    asked: Option<String>,
    next: Option<Visit>,
    keep_choices: bool,
}

/// How the page was asked for.
#[derive(Default)]
struct Visit {
    environment: Option<EnvironmentId>,
    back: Option<Route>,
    review: bool,
    agent: Option<String>,
}

/// Opens the welcome page and starts setting up one agent, for a chat's Set up button.
pub fn open_setup(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, instance: &str) {
    let visit = Visit { agent: Some(instance.to_owned()), ..Visit::default() };
    open(app, tx, environment, visit);
}

/// Opens the welcome page to import projects from agent history, for Settings.
pub fn review_projects(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    open(app, tx, environment, Visit { review: true, ..Visit::default() });
}

fn open(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, visit: Visit) {
    let back = Some(app.route.clone());
    let environment = Some(environment.clone());
    app.get_mut::<Welcome>().next = Some(Visit { environment, back, ..visit });
    app.emit(tx, Navigate(Route::Page("welcome")));
}

/// Follows the window's page.
pub fn navigated(app: &mut App, tx: &mut Tx, to: &Route) {
    let welcome = app.get_mut::<Welcome>();
    if *to == Route::Page("welcome") {
        if !welcome.shown || welcome.next.is_some() {
            enter(app, tx);
        }
        return;
    }
    if welcome.shown {
        welcome.shown = false;
        // An import goes on without the page; `finish` clears up after it.
        if !welcome.import.busy {
            *welcome = Welcome::default();
        }
    }
    if *to == Route::Home && app.get::<FirstRun>().decision == first_run::Decision::Welcome {
        app.emit(tx, Navigate(Route::Page("welcome")));
    }
}

fn enter(app: &mut App, tx: &mut Tx) {
    let visit = app.get_mut::<Welcome>().next.take().unwrap_or_default();
    let home = visit.environment.or_else(|| server::primary_environment(app));
    // Coming back while an import runs shows that import.
    let welcome = app.get_mut::<Welcome>();
    welcome.shown = true;
    if welcome.import.busy && welcome.environment == home {
        return;
    }
    let import = home.as_ref().map(|home| Import::open(app, home, visit.review));
    *app.get_mut::<Welcome>() = Welcome {
        environment: home.clone(),
        is_first_run: !visit.review && visit.agent.is_none(),
        back: visit.back,
        import: import.unwrap_or_default(),
        shown: true,
        asked: visit.agent,
        ..Welcome::default()
    };
    if app.get::<Welcome>().is_first_run && t3_cloud::is_configured(app) {
        t3_cloud::load_methods(app);
    }
    if let Some(home) = home {
        setup::refresh(app, &home, None);
        import::scan(app);
        phone::check(app);
        changed(app, tx, &home);
    }
}

pub fn connected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let welcome = app.get::<Welcome>();
    if !welcome.shown {
        return;
    }
    match &welcome.environment {
        None => enter(app, tx),
        Some(home) if home == environment => {
            setup::refresh(app, environment, None);
            import::scan(app);
            phone::check(app);
            changed(app, tx, environment);
        }
        Some(_) => {}
    }
}

/// An agent's status or a setting changed on `environment`.
pub fn changed(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let welcome = app.get::<Welcome>();
    if !welcome.shown || welcome.environment.as_ref() != Some(environment) {
        return;
    }
    let settings = agents::loaded_settings(app, environment);
    let groups = agents::group(agents::allowed(app, environment), settings);
    // A later check never closes it again.
    let nothing = !groups.checking && groups.found.is_empty() && groups.first_class.is_empty();
    let lists = |id: &String| groups.first_class.iter().any(|it| it.instance_id == *id);
    let start = settings.is_some() && welcome.asked.as_ref().is_some_and(lists);
    let welcome = app.get_mut::<Welcome>();
    if nothing && welcome.more_open.is_none() {
        welcome.more_open = Some(true);
    }
    match welcome.asked.take_if(|_| start) {
        Some(agent) => setup::start(app, tx, &[agent]),
        None => setup::advance(app, tx),
    }
}

/// Projects wait for an agent, unless Settings opened the page to import them.
pub fn projects_open(app: &App) -> bool {
    let welcome = app.get::<Welcome>();
    welcome.import.review || welcome.environment.as_ref().is_some_and(|home| ready(app, home) > 0)
}

pub fn ready(app: &App, environment: &str) -> usize {
    let settings = agents::loaded_settings(app, environment);
    agents::group(agents::allowed(app, environment), settings).ready
}

/// The page's Start button.
pub fn start(app: &mut App, tx: &mut Tx) {
    let open = projects_open(app);
    let import = &app.get::<Welcome>().import;
    let unread = import.asked && import.scan.is_none();
    let hidden = !open && !import::picks(app).selected.is_empty();
    // Picks nobody saw, or that could not be read yet, stay for the next visit.
    app.get_mut::<Welcome>().keep_choices = unread || hidden;
    import::start(app, tx, open);
}

/// Ends setup in the project the import landed in, or on the home page.
pub fn finish(
    app: &mut App,
    tx: &mut Tx,
    landing: Option<Id>,
    warning: Option<String>,
    imported: u64,
) {
    first_run::complete(app, tx);
    let welcome = app.get_mut::<Welcome>();
    let Some(home) = welcome.environment.clone() else { return };
    let (shown, keep) = (welcome.shown, welcome.keep_choices);
    if !keep {
        import::forget_selection(app, &home);
    }
    *app.get_mut::<Welcome>() = Welcome::default();
    if shown {
        match landing {
            Some(project) => {
                t3_composer::new_thread(app, tx, &home, &project);
            }
            None => app.emit(tx, Navigate(Route::Home)),
        }
    }
    if let Some(warning) = warning {
        let title = t(app, "Some history was not imported", &[]);
        toast(app, tx, Toast::warning(title).description(warning).persistent());
    } else if imported > 0 {
        let title = t3_prefs::t!(
            app,
            "{count, plural, one {Imported {count} thread} other {Imported {count} threads}}",
            count = i64::try_from(imported).unwrap_or(i64::MAX)
        );
        toast(app, tx, Toast::success(title));
    }
}

/// Leaves without importing or finishing setup.
pub fn back(app: &mut App, tx: &mut Tx) {
    let welcome = app.get::<Welcome>();
    if let Some(back) = welcome.back.clone().filter(|_| !welcome.import.busy) {
        app.emit(tx, Navigate(back));
    }
}
