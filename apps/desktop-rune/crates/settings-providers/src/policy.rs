//! What an organisation's policy fixes on an environment, and the words that say so.

use serde_json::{Map, Value};
use t3_core::App;
use t3_prefs::{server, t};

use crate::instances::{Target, driver_label};

fn policy<'a>(app: &'a App, env: &str) -> Option<&'a Map<String, Value>> {
    server::config(app, env)?.get("managedPolicy")?.as_object()
}

fn organization(policy: &Map<String, Value>) -> &str {
    policy.get("organization").and_then(Value::as_str).unwrap_or_default()
}

fn providers<'a>(app: &'a App, env: &str) -> Option<&'a Value> {
    policy(app, env)?.get("limits")?.get("providers")
}

/// Fields of an instance that only the organisation can change.
#[derive(Default)]
pub struct Locks {
    reason: String,
    paths: Vec<String>,
}

impl Locks {
    pub fn of(app: &App, env: &str, driver: &str) -> Self {
        let paths = providers(app, env)
            .and_then(|limits| limits.get("lockedInstanceFields")?.get(driver)?.as_array());
        let (Some(policy), Some(paths)) = (policy(app, env), paths) else {
            return Self::default();
        };
        let reason = t!(app, "Managed by {organization}.", organization = organization(policy));
        let paths = paths.iter().filter_map(|path| Some(path.as_str()?.to_owned())).collect();
        Self { reason, paths }
    }

    fn reason(&self, is_locked: impl Fn(&str) -> bool) -> Option<String> {
        self.paths.iter().any(|path| is_locked(path)).then(|| self.reason.clone())
    }

    pub fn config(&self, key: &str) -> Option<String> {
        self.reason(|path| path.strip_prefix("config.") == Some(key))
    }

    pub fn variable(&self, name: &str) -> Option<String> {
        self.reason(|path| path == "environment" || path.strip_prefix("environment.") == Some(name))
    }

    pub fn environment(&self) -> Option<String> {
        self.reason(|path| path == "environment")
    }
}

/// The policy names the drivers people may use.
pub fn limits_drivers(app: &App, env: &str) -> bool {
    providers(app, env).is_some_and(|limits| limits.get("allowedDrivers").is_some())
}

/// Why a provider cannot be turned on here.
pub fn enable_denial(app: &App, env: &str, driver: &str) -> Option<String> {
    let allowed = providers(app, env)?.get("allowedDrivers")?.as_array()?;
    if allowed.iter().any(|allowed| allowed == driver) {
        return None;
    }
    let organization = policy(app, env).map(organization).unwrap_or_default();
    let words = "{organization}'s policy does not allow the {provider} provider.";
    Some(t!(app, words, organization = organization, provider = driver_label(driver)))
}

/// Why an instance can be neither deleted nor reset.
pub fn removal_denial(app: &App, target: &Target) -> Option<String> {
    let policy = policy(app, &target.env)?;
    let own = format!("providerInstances.{}", target.id);
    let within = |inner: &str, outer: &str| {
        inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let locked = policy.get("lockedSettings")?.as_array()?;
    let pinned = locked
        .iter()
        .filter_map(Value::as_str)
        .any(|locked| within(locked, &own) || within(&own, locked));
    pinned.then(|| t!(app, "Managed by {organization}.", organization = organization(policy)))
}
