//! Whose settings the pages show and change, as chosen above every page.

use std::borrow::Cow;

use rune::Tx;
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerSettings};
use t3_settings_general::scope;
pub use t3_settings_general::scope::{ScopeChanged, environment_label};
use t3_store::Id;

/// The server the pages read from, `None` while it is away.
pub fn environment(app: &App) -> Option<EnvironmentId> {
    scope::environment(app).filter(|id| app.environments.contains_key(id))
}

/// The chosen project, `None` for all of them.
pub fn project(app: &App) -> Option<Id> {
    scope::project(app)
}

/// The settings in effect for the chosen project, or the server's own.
pub fn settings(app: &App) -> Cow<'_, ServerSettings> {
    let environment = environment(app).unwrap_or_else(|| "".into());
    match project(app) {
        Some(project) => Cow::Owned(server::project_settings(app, &environment, &project)),
        None => Cow::Borrowed(server::settings(app, &environment)),
    }
}

/// Changes the settings of everything that was chosen and is connected.
pub fn update(app: &mut App, tx: &mut Tx, change: impl Fn(&mut ServerSettings)) {
    for target in connected(app) {
        match target.project {
            Some(project) => {
                server::update_project(app, tx, &target.environment, &project, &change)
            }
            None => server::update(app, tx, &target.environment, &change),
        }
    }
}

/// Whether a reset would change `key`: the project overrides it, or the server left its default.
pub fn is_changed(app: &App, key: &str, differs: bool) -> bool {
    let (Some(environment), Some(project)) = (environment(app), project(app)) else {
        return differs;
    };
    let overrides = &server::settings(app, &environment).project_settings_overrides;
    overrides.get(&*project).is_some_and(|project| project.contains_key(key))
}

/// Follows the server again in a project, or puts the server's default back.
pub fn reset(app: &mut App, tx: &mut Tx, key: &str, default: impl Fn(&mut ServerSettings)) {
    for target in connected(app) {
        match target.project {
            Some(project) => {
                server::clear_project_override(app, tx, &target.environment, &project, key);
            }
            None => server::update(app, tx, &target.environment, &default),
        }
    }
}

fn connected(app: &App) -> Vec<scope::Target> {
    let mut targets = scope::scope(app).targets;
    targets.retain(|target| app.environments.contains_key(&target.environment));
    targets
}
