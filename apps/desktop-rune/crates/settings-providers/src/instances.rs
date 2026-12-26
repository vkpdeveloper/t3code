//! Which provider instances the page lists, and the changes a person can make to one.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use rune::Tx;
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ProviderInstance, ServerProvider};

use crate::catalog::{ACP_REGISTRY, COPILOT, DRIVERS, find};

/// One provider instance on one environment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Target {
    pub env: EnvironmentId,
    pub id: Arc<str>,
}

impl Target {
    pub fn new(env: &EnvironmentId, id: &str) -> Self {
        Self { env: env.clone(), id: id.into() }
    }

    /// A stable name for keyed elements and saved drafts.
    pub fn key(&self, part: &str) -> String {
        format!("{}/{}/{part}", self.env, self.id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: String,
    pub instance: ProviderInstance,
    /// Named after its driver: it can be reset but not deleted.
    pub is_default: bool,
}

impl Row {
    pub fn driver(&self) -> &str {
        &self.instance.driver
    }

    pub fn label(&self, reported: Option<&ServerProvider>) -> String {
        let own = self.instance.display_name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let reported = reported.and_then(|provider| provider.display_name.as_deref());
        own.or(reported).map_or_else(|| driver_label(self.driver()).into(), str::to_owned)
    }
}

pub fn driver_label(driver: &str) -> &str {
    find(driver).map_or(driver, |driver| driver.label)
}

pub fn rows(app: &App, env: &str) -> Vec<Row> {
    let reported = server::providers(app, env).iter().map(|p| p.instance_id.as_str()).collect();
    let mut rows = derive(&server::settings(app, env).provider_instances, &reported);
    if !server::providers(app, env).iter().any(|provider| provider.driver == COPILOT) {
        rows.retain(|row| row.driver() != COPILOT);
    }
    rows
}

pub fn row(app: &App, target: &Target) -> Option<Row> {
    rows(app, &target.env).into_iter().find(|row| *row.id == *target.id)
}

fn derive(configured: &BTreeMap<String, ProviderInstance>, reported: &HashSet<&str>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut taken = HashSet::new();
    let explicit = |id: &str| configured.get(id).cloned();
    for driver in DRIVERS {
        if driver.id == "cursor" && !reported.contains("cursor") {
            continue;
        }
        let own = explicit(driver.id);
        let another_driver = own.as_ref().is_some_and(|own| own.driver != driver.id);
        let always = ["codex", "claudeAgent"].contains(&driver.id);
        if !another_driver && (own.is_some() || always) {
            let instance = own.unwrap_or_else(|| unconfigured(driver.id));
            taken.insert(driver.id);
            rows.push(Row { id: driver.id.into(), instance, is_default: true });
        }
        for (id, instance) in configured {
            if instance.driver == driver.id && taken.insert(id) {
                rows.push(Row { id: id.clone(), instance: instance.clone(), is_default: false });
            }
        }
    }
    for (id, instance) in configured {
        if taken.insert(id) {
            rows.push(Row { id: id.clone(), instance: instance.clone(), is_default: false });
        }
    }
    rows
}

fn unconfigured(driver: &str) -> ProviderInstance {
    ProviderInstance { driver: driver.into(), ..ProviderInstance::default() }
}

pub fn config(instance: &ProviderInstance) -> Option<&Map<String, Value>> {
    instance.config.as_ref()?.as_object()
}

pub fn config_text<'a>(instance: &'a ProviderInstance, key: &str) -> &'a str {
    config(instance).and_then(|config| config.get(key)).and_then(Value::as_str).unwrap_or_default()
}

pub fn config_mut(instance: &mut ProviderInstance) -> &mut Map<String, Value> {
    let config = instance.config.get_or_insert_with(|| json!({}));
    if !config.is_object() {
        *config = json!({});
    }
    config.as_object_mut().expect("just made an object")
}

pub fn is_enabled(instance: &ProviderInstance) -> bool {
    let own = config(instance).and_then(|config| config.get("enabled")).and_then(Value::as_bool);
    if instance.driver == "grok" || instance.enabled == Some(false) || own == Some(false) {
        return false;
    }
    let by_default = ["codex", "claudeAgent", ACP_REGISTRY].contains(&instance.driver.as_str())
        || find(&instance.driver).is_none();
    instance.enabled.or(own).unwrap_or(by_default)
}

pub fn set_enabled(instance: &mut ProviderInstance, on: bool) {
    instance.enabled = Some(on);
    if on && let Some(own) = config_mut_if_set(instance, "enabled") {
        *own = true.into();
    }
}

fn config_mut_if_set<'a>(instance: &'a mut ProviderInstance, key: &str) -> Option<&'a mut Value> {
    instance.config.as_mut()?.as_object_mut()?.get_mut(key)
}

/// `managed` lets the server download Codex and sign in; `existing` uses the CLI on the machine.
pub fn set_codex_mode(instance: &mut ProviderInstance, mode: &str) {
    instance.enabled = Some(true);
    let config = config_mut(instance);
    config.insert("enabled".into(), true.into());
    config.insert("setupMode".into(), mode.into());
}

pub fn is_managed_codex(instance: &ProviderInstance) -> bool {
    instance.driver == "codex" && config_text(instance, "setupMode") == "managed"
}

/// The registry agent whose files T3 Code downloads for this instance.
pub fn registry_agent(instance: &ProviderInstance) -> Option<&str> {
    let from_registry =
        instance.driver == ACP_REGISTRY && config_text(instance, "source") != "local";
    Some(config_text(instance, "agentId")).filter(|id| from_registry && !id.is_empty())
}

/// Changes an instance on the server; the page shows it at once.
pub fn edit(
    app: &mut App,
    tx: &mut Tx,
    target: &Target,
    change: impl FnOnce(&mut ProviderInstance),
) {
    let Some(mut row) = row(app, target) else { return };
    let before = row.instance.clone();
    change(&mut row.instance);
    if row.instance != before {
        crate::page::saving(app, target);
        server::set_provider_instance(app, tx, &target.env, &target.id, Some(&row.instance));
    }
}

pub fn toggle(app: &mut App, tx: &mut Tx, target: &Target, on: bool) {
    if !on && text_provider(app, &target.env).is_some_and(|id| id == *target.id) {
        let fallback = server::ServerSettings::default().text_generation_model_selection;
        server::update(app, tx, &target.env, |settings| {
            settings.text_generation_model_selection = fallback;
        });
    }
    edit(app, tx, target, |instance| set_enabled(instance, on));
}

/// The provider that writes titles now: the chosen one, or the first that can.
fn text_provider(app: &App, env: &str) -> Option<String> {
    let chosen = &server::settings(app, env).text_generation_model_selection.instance_id;
    let able: Vec<&ServerProvider> =
        server::providers(app, env).iter().filter(|provider| writes_text(provider)).collect();
    let provider = able.iter().find(|p| p.instance_id == *chosen).or(able.first())?;
    Some(provider.instance_id.clone())
}

pub fn writes_text(provider: &ServerProvider) -> bool {
    provider.enabled
        && provider.availability.as_deref() != Some("unavailable")
        && provider.rest.get("supportsTextGeneration") != Some(&Value::Bool(false))
}

const MAX_ID: usize = 64;

/// The id for a new instance: the driver's own name while that is free and unnamed.
pub fn new_id(driver: &str, label: &str, taken: &HashSet<String>) -> String {
    let slug = slug(label);
    let base = if label.trim().is_empty() || label.trim() == driver_label(driver) {
        if driver == ACP_REGISTRY { format!("{driver}_custom") } else { driver.to_owned() }
    } else if slug.is_empty() {
        driver.to_owned()
    } else {
        format!("{driver}_{slug}")
    };
    unused(&base, "_", taken)
}

pub fn unused(base: &str, separator: &str, taken: &HashSet<String>) -> String {
    let numbered = |number: usize| {
        let suffix = if number < 2 { String::new() } else { format!("{separator}{number}") };
        let room = MAX_ID.saturating_sub(suffix.len());
        format!("{}{suffix}", &base[..base.floor_char_boundary(room)])
    };
    (1..).map(numbered).find(|id| !taken.contains(id)).expect("numbers do not run out")
}

fn slug(label: &str) -> String {
    let lower = label.to_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let slug: String = words.collect::<Vec<_>>().join("_").chars().take(48).collect();
    slug.trim_end_matches('_').to_owned()
}

/// Ids a new instance cannot take.
pub fn taken_ids(app: &App, env: &str) -> HashSet<String> {
    let built_in = ["codex", "claudeAgent"].map(String::from);
    server::settings(app, env).provider_instances.keys().cloned().chain(built_in).collect()
}

#[derive(Debug, PartialEq)]
pub enum IdProblem {
    Missing,
    TooLong,
    Characters,
    Taken,
}

pub fn id_problem(id: &str, taken: &HashSet<String>) -> Option<IdProblem> {
    let starts = id.starts_with(|c: char| c.is_ascii_alphabetic());
    let allowed = id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if id.is_empty() {
        Some(IdProblem::Missing)
    } else if id.len() > MAX_ID {
        Some(IdProblem::TooLong)
    } else if !starts || !allowed {
        Some(IdProblem::Characters)
    } else {
        taken.contains(id).then_some(IdProblem::Taken)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn configured(entries: &[(&str, &str)]) -> BTreeMap<String, ProviderInstance> {
        entries.iter().map(|(id, driver)| (id.to_string(), unconfigured(driver))).collect()
    }

    fn ids(entries: &[(&str, &str)], reported: &[&str]) -> Vec<String> {
        let rows = derive(&configured(entries), &reported.iter().copied().collect());
        rows.into_iter().map(|row| row.id).collect()
    }

    #[test]
    fn accounts_follow_their_driver() {
        let entries = [
            ("claude_work", "claudeAgent"),
            ("mystery", "elsewhere"),
            ("pi", "pi"),
            ("codex_b", "codex"),
        ];
        assert_eq!(
            ids(&entries, &[]),
            ["codex", "codex_b", "claudeAgent", "claude_work", "pi", "mystery"]
        );
    }

    #[test]
    fn a_driver_the_server_lacks_goes_last() {
        let entries = [("cursor", "cursor"), ("pi", "pi")];
        assert_eq!(ids(&entries, &[]), ["codex", "claudeAgent", "pi", "cursor"]);
        assert_eq!(ids(&entries, &["cursor"]), ["codex", "claudeAgent", "cursor", "pi"]);
    }

    #[test]
    fn a_slot_used_by_another_driver_is_not_a_default() {
        let rows = derive(&configured(&[("codex", "claudeAgent")]), &HashSet::new());
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            ["claudeAgent", "codex"]
        );
        assert!(!rows[1].is_default);
    }

    #[test]
    fn enabling_also_clears_the_older_switch() {
        let mut instance = unconfigured("codex");
        assert!(is_enabled(&instance));
        config_mut(&mut instance).insert("enabled".into(), false.into());
        assert!(!is_enabled(&instance));
        set_enabled(&mut instance, true);
        assert!(is_enabled(&instance));
        assert!(!is_enabled(&unconfigured("opencode")));
    }

    #[test]
    fn new_ids_come_from_the_name() {
        let taken = HashSet::from(["codex".into(), "codex_work".into()]);
        assert_eq!(new_id("codex", "Codex", &taken), "codex_2");
        assert_eq!(new_id("codex", "Work", &taken), "codex_work_2");
        assert_eq!(new_id("codex", " My Team! ", &taken), "codex_my_team");
        assert_eq!(new_id("pi", "Pi", &taken), "pi");
        assert_eq!(id_problem("2nd", &taken), Some(IdProblem::Characters));
        assert_eq!(id_problem("codex", &taken), Some(IdProblem::Taken));
        assert_eq!(id_problem("ok-1_a", &taken), None);
    }
}
