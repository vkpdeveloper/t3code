//! Servers that are older than this app, and updating them from here. Every place that shows one
//! reads the same state: the sidebar, the composer, the connection settings and the machines page.

mod offer;
mod run;
mod version;
mod view;

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rune::Tx;
use serde_json::Value;
use t3_backend::ConnectionKind;
use t3_core::{App, EnvironmentId, intent};
use t3_prefs::server::{self, ServerConfigChanged};
use t3_prefs::ui_state;

pub use offer::{Offer, offer};
#[doc(hidden)]
pub use run::pretend;
pub use run::{Progress, Stage, is_running, progress, update};
pub use version::app_version;
pub use view::{action, banner, line, pill, update_all};

const DISMISSED: &str = "serverUpdates.dismissed";
const TIMEOUT: Duration = Duration::from_secs(12);

struct Servers {
    /// What servers are updated to.
    target: String,
    /// Whether this app may update a server, for the ones that are behind and have said.
    may_update: HashMap<EnvironmentId, bool>,
    asking: HashSet<EnvironmentId>,
    runs: HashMap<EnvironmentId, run::Run>,
    /// What a finished update left a server on, until its own config says so.
    updated: HashMap<EnvironmentId, String>,
    /// Notices that were put away, by server and the two versions.
    dismissed: HashSet<String>,
    next_run: u64,
}

pub fn register(app: &mut App) {
    register_as(app, app_version());
}

/// [`register`] for an app of another version, for tests and examples.
#[doc(hidden)]
pub fn register_as(app: &mut App, version: &str) {
    app.insert(Servers {
        target: version.to_owned(),
        may_update: HashMap::new(),
        asking: HashSet::new(),
        runs: HashMap::new(),
        updated: HashMap::new(),
        dismissed: ui_state::get(app, DISMISSED).unwrap_or_default(),
        next_run: 0,
    });
    app.on::<ServerConfigChanged>(|app, tx, changed| {
        let environment = &changed.environment;
        app.get_mut::<Servers>().updated.remove(environment);
        run::version_changed(app, tx, environment);
        ask_permission(app, environment);
    });
    app.on::<intent::Connected>(|app, tx, intent::Connected(environment)| {
        ask_permission(app, environment);
        run::connected(app, tx, environment);
    });
    app.on::<intent::Disconnected>(|app, tx, intent::Disconnected(environment)| {
        app.get_mut::<Servers>().may_update.remove(environment);
        run::disconnected(app, tx, environment);
    });
}

fn servers(app: &App) -> Option<&Servers> {
    app.try_get()
}

/// A server's version, when it is older than this app.
#[derive(Clone, Debug, PartialEq)]
pub struct Behind {
    pub server: String,
    pub app: String,
}

/// `None` for a server that is up to date, has not said, or that this app brings along and
/// updates together with itself.
pub fn behind(app: &App, environment: &str) -> Option<Behind> {
    let known = servers(app)?;
    let version = known.updated.get(environment).cloned().or_else(|| version_of(app, environment));
    let version = version.filter(|version| version::is_behind(version, &known.target))?;
    (!is_own(app, environment)).then(|| Behind { server: version, app: known.target.clone() })
}

fn version_of(app: &App, environment: &str) -> Option<String> {
    let version = server::config(app, environment)?.get("environment")?["serverVersion"].as_str();
    version.map(str::trim).filter(|version| !version.is_empty()).map(str::to_owned)
}

fn is_own(app: &App, environment: &str) -> bool {
    t3_backend::connections(app).any(|info| {
        matches!(info.kind, ConnectionKind::Local | ConnectionKind::Wsl)
            && info.environment.as_deref() == Some(environment)
    })
}

/// Connected servers that are older than this app, by name.
fn all_behind(app: &App) -> Vec<(EnvironmentId, Behind)> {
    let ids = app.environments.keys();
    let mut all: Vec<_> = ids.filter_map(|id| Some((id.clone(), behind(app, id)?))).collect();
    all.sort_by_cached_key(|(id, _)| (label(app, id).to_lowercase(), id.clone()));
    all
}

fn label(app: &App, environment: &str) -> String {
    // An update keeps the name it began with, also while its server is away.
    if let Some(run) = servers(app).and_then(|known| known.runs.get(environment)) {
        return run.label.clone();
    }
    let named = server::settings(app, environment).environment_name.trim();
    if !named.is_empty() {
        return named.to_owned();
    }
    let known = app.environments.get(environment).map(|known| known.label.clone());
    let saved = || {
        let mut all = t3_backend::connections(app);
        let info = all.find(|info| info.environment.as_deref() == Some(environment));
        info.map(|info| info.label.clone())
    };
    known.or_else(saved).unwrap_or_default()
}

/// Asks what this app may do on a server that is behind. The others never need to be asked.
fn ask_permission(app: &mut App, environment: &EnvironmentId) {
    let known = app.get::<Servers>();
    if known.may_update.contains_key(environment)
        || known.asking.contains(environment)
        || behind(app, environment).is_none()
    {
        return;
    }
    let Some(handle) = app.handle.clone() else { return };
    let url = app
        .environments
        .get(environment)
        .map(|known| format!("{}/api/auth/session", known.http_base.trim_end_matches('/')));
    let Some((url, signer)) = url.zip(t3_cloud::signer(app, environment)) else { return };
    app.get_mut::<Servers>().asking.insert(environment.clone());
    let environment = environment.clone();
    std::thread::spawn(move || {
        let ask = || -> Result<Value, ureq::Error> {
            let agent: ureq::Agent =
                ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).build().into();
            signer.sign(agent.get(&url)).call()?.body_mut().read_json()
        };
        let session = ask().ok();
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let known = app.get_mut::<Servers>();
            known.asking.remove(&environment);
            if let Some(session) = session {
                known.may_update.insert(environment, may_update(&session));
                tx.animated();
            }
        });
    });
}

/// Servers from before the permission had a name of its own gave it with the right to run tasks.
fn may_update(session: &Value) -> bool {
    let has = |list: &Value, scope: &str| {
        list.as_array().is_some_and(|list| list.iter().any(|held| held == scope))
    };
    const OWN: &str = "environment:maintain";
    if session["authenticated"] != true {
        return false;
    }
    if session["permissions"].is_array() {
        return has(&session["permissions"], OWN);
    }
    let scopes = &session["scopes"];
    let is_old = session["auth"]["serverUpdateScope"].is_null();
    has(scopes, OWN) || (is_old && has(scopes, "orchestration:operate"))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn permission_comes_from_the_scope_or_what_stood_for_it() {
        let old = json!({ "authenticated": true, "scopes": ["orchestration:operate"], "auth": {} });
        assert!(may_update(&old));
        let newer = json!({
            "authenticated": true,
            "scopes": ["orchestration:operate"],
            "auth": { "serverUpdateScope": "environment:maintain" },
        });
        assert!(!may_update(&newer));
        let refused = json!({
            "authenticated": true, "scopes": ["environment:maintain"], "permissions": [],
        });
        assert!(!may_update(&refused));
    }
}
