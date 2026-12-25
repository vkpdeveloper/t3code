//! Whether an instance is on for the target the settings window shows: a server, or a project with
//! its own choice.

use rune::Tx;
use serde_json::{Map, Value};
use t3_core::App;
use t3_prefs::server::{self, ServerSettings};
use t3_prefs::t;
use t3_settings_general::scope::{self, Kind};

use crate::instances::{self, Row, Target, is_enabled};

pub struct Enablement {
    pub enabled: bool,
    /// The project's checkouts disagree.
    pub mixed: bool,
    pub on_server: bool,
    /// The project has its own choice.
    pub overridden: bool,
    pub denial: Option<String>,
    projects: Option<Vec<String>>,
}

/// The chosen project's checkouts on this server, `None` while no project is chosen.
fn projects(app: &App, env: &str) -> Option<Vec<String>> {
    let scope = scope::scope(app);
    if !matches!(scope.kind, Kind::Project | Kind::Checkout) {
        return None;
    }
    let here = scope.targets.into_iter().filter(|target| *target.environment == *env);
    Some(here.filter_map(|target| target.project.map(|id| id.to_string())).collect())
}

fn choice(settings: &ServerSettings, project: &str, instance: &str) -> Option<bool> {
    let overrides = settings.project_settings_overrides.get(project)?;
    overrides.get("providerInstances")?.get(instance)?.get("enabled")?.as_bool()
}

pub fn enablement(app: &App, target: &Target, row: &Row) -> Enablement {
    let on_server = is_enabled(&row.instance);
    let projects = projects(app, &target.env);
    let plain = Enablement {
        enabled: on_server,
        mixed: false,
        on_server,
        overridden: false,
        denial: None,
        projects,
    };
    let Some(projects) = &plain.projects else { return plain };
    if projects.is_empty()
        || !server::capability(app, &target.env, "projectProviderInstanceOverrides")
    {
        let words = "This environment does not support this setting. Update T3 Code on it.";
        return Enablement { denial: Some(t!(app, words)), ..plain };
    }
    let settings = server::settings(app, &target.env);
    let own: Vec<_> = projects.iter().map(|id| choice(settings, id, &target.id)).collect();
    let on = |choice: &Option<bool>| row.driver() != "grok" && choice.unwrap_or(on_server);
    let enabled = own.iter().all(on);
    Enablement {
        enabled,
        mixed: !enabled && own.iter().any(on),
        overridden: own.iter().any(Option::is_some),
        ..plain
    }
}

/// Turns an instance on or off for what the window shows. `None` drops the project's choice.
pub fn switch(app: &mut App, tx: &mut Tx, target: &Target, on: Option<bool>) {
    let Some(projects) = projects(app, &target.env) else {
        if let Some(on) = on {
            instances::toggle(app, tx, target, on);
        }
        return;
    };
    server::update(app, tx, &target.env, |settings| {
        for project in projects {
            let all = &mut settings.project_settings_overrides;
            let overrides = all.entry(project.clone()).or_default();
            write(overrides, &target.id, on);
            if overrides.is_empty() {
                all.remove(&project);
            }
        }
    });
}

fn write(overrides: &mut Map<String, Value>, instance: &str, on: Option<bool>) {
    let object = || Value::Object(Map::new());
    let own = overrides.entry("providerInstances").or_insert_with(object);
    let Some(instances) = own.as_object_mut() else { return };
    let choice = instances.entry(instance).or_insert_with(object);
    if let Some(choice) = choice.as_object_mut() {
        match on {
            Some(on) => drop(choice.insert("enabled".into(), on.into())),
            None => drop(choice.remove("enabled")),
        }
    }
    instances.retain(|_, choice| choice.as_object().is_none_or(|choice| !choice.is_empty()));
    if instances.is_empty() {
        overrides.remove("providerInstances");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dropping_the_last_choice_leaves_nothing_behind() {
        let mut overrides = json!({ "providerInstances": { "pi": { "enabled": true } } });
        let overrides = overrides.as_object_mut().unwrap();
        write(overrides, "codex", Some(false));
        assert_eq!(overrides["providerInstances"]["codex"], json!({ "enabled": false }));
        write(overrides, "codex", None);
        write(overrides, "pi", None);
        assert!(overrides.is_empty());
    }
}
