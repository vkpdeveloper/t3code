//! Whether a plan's allowance is used up for a model, so a new thread starts on the fallback.

use serde::Deserialize;
use t3_prefs::parse_time;
use t3_prefs::server::{AuthStatus, ServerProvider};
use t3_prefs::types::ModelSelection;

use crate::catalog::Catalog;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: String,
    used_percent: Option<f64>,
    resets_at: Option<String>,
    model_ids: Option<Vec<String>>,
    provider_ids: Option<Vec<String>>,
}

/// The project's default model, or the fallback while the default's allowance is used up.
pub fn within_limits(
    catalog: &Catalog,
    default: ModelSelection,
    fallback: Option<&ModelSelection>,
    now: i64,
) -> ModelSelection {
    let is_out = |it: &ModelSelection| {
        catalog.entry(&it.instance_id).is_some_and(|entry| is_used_up(entry.it, &it.model, now))
    };
    let usable = |it: &&ModelSelection| {
        catalog.entry(&it.instance_id).is_some_and(|entry| {
            entry.is_usable()
                && entry.it.enabled
                && entry.it.installed
                && entry.it.auth.status != AuthStatus::Unauthenticated
        })
    };
    match fallback.filter(usable) {
        Some(fallback) if is_out(&default) && !is_out(fallback) => fallback.clone(),
        _ => default,
    }
}

fn is_used_up(provider: &ServerProvider, model: &str, now: i64) -> bool {
    let windows = provider.rest.get("usageLimits").and_then(|it| it.get("windows")?.as_array());
    let windows: Vec<Window> = windows
        .into_iter()
        .flatten()
        .filter_map(|window| Window::deserialize(window).ok())
        .collect();
    let has = |id: &str| windows.iter().any(|it| it.id == id);
    let driver = provider.driver.as_str();
    // Credits and extra spending only count on plans without allowances of their own.
    let ignored = match driver {
        "codex" if has("primary") || has("secondary") => "individual",
        "claudeAgent" if has("five_hour") || has("seven_day") => "monthly_spend",
        _ => "",
    };
    let maker = model.split('/').next().unwrap_or_default();
    let used_up: Vec<&str> = windows
        .iter()
        .filter(|it| it.id != ignored && it.used_percent.unwrap_or(0.0) >= 100.0)
        .filter(|it| it.model_ids.as_ref().is_none_or(|ids| ids.iter().any(|id| id == model)))
        .filter(|it| it.provider_ids.as_ref().is_none_or(|ids| ids.iter().any(|id| id == maker)))
        .filter(|it| it.resets_at.as_deref().and_then(parse_time).is_none_or(|at| at > now))
        .map(|it| it.id.as_str())
        .collect();
    let out = |id: &str| used_up.contains(&id);
    match driver {
        "claudeAgent" => used_up.iter().any(|id| match id.strip_prefix("seven_day_") {
            Some(scope) => token(model).contains(scope),
            None => true,
        }),
        "cursor" => {
            let split = has("apiPercentUsed") && has("autoPercentUsed");
            let own =
                ["auto", "default", "grok", "composer"].iter().any(|it| model.starts_with(it));
            !split && out("totalPercentUsed")
                || out("apiPercentUsed") && (!own || out("autoPercentUsed"))
        }
        "antigravity" => {
            let listed = provider.models.iter().find(|it| it.aliases.iter().any(|it| it == model));
            let slug = listed.map_or(model, |it| it.slug.as_str());
            let family = slug.split_once('-').map(|(family, _)| family);
            used_up.iter().any(|id| match (id.split_once('-').map(|(pool, _)| pool), family) {
                (Some("gemini"), Some("claude" | "gpt")) => false,
                (Some("3p"), Some("gemini")) => false,
                _ => true,
            })
        }
        "opencode" => {
            used_up.iter().any(|id| !id.starts_with("go_") || model.starts_with("opencode-go/"))
        }
        _ => !used_up.is_empty(),
    }
}

fn token(name: &str) -> String {
    let mut token = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            token.push(letter);
        } else if !token.ends_with('_') {
            token.push('_');
        }
    }
    token
}
