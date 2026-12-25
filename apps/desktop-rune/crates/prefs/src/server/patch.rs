//! What `server.updateSettings` takes, and what it will do to the settings, so a change can show
//! before the server answers. Follows `applyServerSettingsPatch` in
//! `packages/shared/src/serverSettings.ts`; the server's answer replaces the guess.

use serde_json::{Map, Value, json};

use super::settings::ServerSettings;
use crate::decode::to_map;

type Json = Map<String, Value>;

/// Patched one entry at a time, `null` removing one.
const BY_ENTRY: [&str; 7] = [
    "usageLimitSources",
    "textGenerators",
    "secretProviders",
    "usagePriceOverrides",
    "usageModelAliases",
    "mcpServers",
    "projectSettingsOverrides",
];

/// Merged by the server, so only what changed is sent and two clients do not undo each other.
const BY_FIELD: [&str; 5] = [
    "storageCleanup",
    "agentFeedback",
    "cloudSpeechCredentials",
    "observability",
    "sourceControlWritingStyle",
];

const REPLACED: [&str; 4] =
    ["providerInstances", "defaultSidebarRowLayout", "favorites", "providerModelPreferences"];

/// The server refuses these in a client's patch.
const READ_ONLY: [&str; 8] = [
    "telemetryTier",
    "telemetryTierUpdatedAt",
    "defaultTheme",
    "defaultThemeSetAt",
    "defaultAppearance",
    "defaultAppearanceSetAt",
    "defaultSidebarRowLayout",
    "defaultSidebarRowLayoutSetAt",
];

pub fn between(before: &ServerSettings, after: &ServerSettings) -> Json {
    let (before, after) = (to_map(before), to_map(after));
    let mut patch = Json::new();
    for (key, new) in after {
        let old = before.get(&key).unwrap_or(&Value::Null);
        if *old == new || READ_ONLY.contains(&key.as_str()) {
            continue;
        }
        let value = match (old, new) {
            (Value::Object(old), Value::Object(new)) if BY_ENTRY.contains(&key.as_str()) => {
                let removed = old.keys().filter(|entry| !new.contains_key(*entry));
                let mut entries: Json = removed.map(|id| (id.clone(), Value::Null)).collect();
                entries.extend(changed(old, &new));
                entries.into()
            }
            (Value::Object(old), Value::Object(new)) if BY_FIELD.contains(&key.as_str()) => {
                changed(old, &new).into()
            }
            (_, new) => new,
        };
        patch.insert(key, value);
    }
    patch
}

pub fn changed(old: &Json, new: &Json) -> Json {
    let changed = new.iter().filter(|(key, value)| old.get(*key) != Some(value));
    changed.map(|(key, value)| (key.clone(), value.clone())).collect()
}

pub fn apply(settings: &mut Json, patch: &Json) {
    // First, because the model actions below add to it.
    if let Some(Value::Object(first)) = patch.get("migrateModelPreferences") {
        for (key, value) in first {
            if settings.get(key).is_none_or(Value::is_null) {
                settings.insert(key.clone(), value.clone());
            }
        }
    }
    for (key, value) in patch {
        match (key.as_str(), value) {
            ("setModelFavorites", Value::Array(changes)) => {
                for change in changes {
                    let favorite =
                        json!({"provider": change["provider"], "model": change["model"]});
                    set_member(settings, "favorites", favorite, change["favorite"] == true);
                }
            }
            ("setModelsHidden", Value::Array(changes)) => {
                for change in changes {
                    let preferences = model_preferences(settings, &change["provider"]);
                    let hidden = change["hidden"] == true;
                    set_member(preferences, "hiddenModels", change["model"].clone(), hidden);
                }
            }
            ("setProviderModelOrder", order) => {
                model_preferences(settings, &order["provider"])
                    .insert("modelOrder".into(), order["modelOrder"].clone());
            }
            ("setMcpServerEager", change) => {
                let eager = change["eager"] == true;
                set_member(settings, "eagerMcpServers", change["name"].clone(), eager);
            }
            ("setAgentMcpServerOff", change) => {
                let off = change["off"] == true;
                set_member(settings, "disabledAgentMcpServers", change["name"].clone(), off);
            }
            // Other actions, such as `setProjectMcpServer`, show once the server has answered.
            (key, _) if !settings.contains_key(key) && is_action(key) => {}
            (key, Value::Object(entries)) if BY_ENTRY.contains(&key) => {
                let current = object(settings, key);
                for (id, entry) in entries {
                    match entry {
                        Value::Null => drop(current.remove(id)),
                        entry => drop(current.insert(id.clone(), entry.clone())),
                    }
                }
            }
            ("backgroundActivity", Value::Object(activity)) => {
                let current = object(settings, key);
                merge(current, activity);
                if let Some(overrides) = activity.get("overrides") {
                    current.insert("overrides".into(), overrides.clone());
                }
            }
            (key, Value::Object(fields)) if !REPLACED.contains(&key) => {
                merge(object(settings, key), fields);
            }
            (key, value) => drop(settings.insert(key.into(), value.clone())),
        }
    }
}

fn is_action(key: &str) -> bool {
    ["set", "remove", "revoke", "remember", "migrate"].iter().any(|verb| {
        key.strip_prefix(verb).is_some_and(|rest| rest.starts_with(|c: char| c.is_uppercase()))
    })
}

fn merge(current: &mut Json, patch: &Json) {
    for (key, value) in patch {
        match (current.get_mut(key), value) {
            (Some(Value::Object(current)), Value::Object(patch)) => merge(current, patch),
            _ => drop(current.insert(key.clone(), value.clone())),
        }
    }
}

fn object<'a>(settings: &'a mut Json, key: &str) -> &'a mut Json {
    let value = settings.entry(key).or_insert(Value::Null);
    if !value.is_object() {
        *value = Json::new().into();
    }
    value.as_object_mut().expect("made an object above")
}

fn model_preferences<'a>(settings: &'a mut Json, provider: &Value) -> &'a mut Json {
    let all = object(settings, "providerModelPreferences");
    let preferences = object(all, provider.as_str().unwrap_or_default());
    for list in ["hiddenModels", "modelOrder"] {
        preferences.entry(list).or_insert_with(|| json!([]));
    }
    preferences
}

fn set_member(settings: &mut Json, key: &str, member: Value, include: bool) {
    let list = settings.entry(key).or_insert(Value::Null);
    if !list.is_array() {
        *list = json!([]);
    }
    if let Value::Array(list) = list {
        match (list.contains(&member), include) {
            (false, true) => list.push(member),
            (true, false) => list.retain(|item| *item != member),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::lenient;

    #[test]
    fn a_patch_holds_only_the_change_and_applies_to_the_same_settings() {
        let before = ServerSettings {
            usage_model_aliases: [("a".into(), "x".into()), ("b".into(), "y".into())].into(),
            ..ServerSettings::default()
        };
        let mut after = before.clone();
        after.storage_cleanup.worktrees.worktree_on_merge = true;
        after.usage_model_aliases.remove("a");
        after.sidebar_auto_settle_after_days = None;
        after.default_theme = "refused".into();
        let patch = between(&before, &after);
        assert_eq!(
            Value::Object(patch.clone()),
            json!({
                "storageCleanup": {"worktreeOnMerge": true},
                "usageModelAliases": {"a": null},
                "sidebarAutoSettleAfterDays": null,
            })
        );
        let mut settings = to_map(&before);
        apply(&mut settings, &patch);
        after.default_theme.clear();
        assert_eq!(lenient::<ServerSettings>(&settings), after);
    }

    #[test]
    fn model_actions_edit_one_model() {
        let mut settings = to_map(&ServerSettings::default());
        let patch = |value: Value| value.as_object().unwrap().clone();
        let favorite = json!({"provider": "codex", "model": "m", "favorite": true});
        let hidden = json!({"provider": "codex", "model": "m", "hidden": true});
        apply(&mut settings, &patch(json!({"setModelFavorites": [favorite]})));
        apply(&mut settings, &patch(json!({"setModelsHidden": [hidden]})));
        apply(&mut settings, &patch(json!({"setProjectMcpServer": {"name": "x"}})));
        let settings: ServerSettings = lenient(&settings);
        assert_eq!(settings.favorites.unwrap()[0].model, "m");
        assert_eq!(settings.provider_model_preferences.unwrap()["codex"].hidden_models, ["m"]);
    }
}
