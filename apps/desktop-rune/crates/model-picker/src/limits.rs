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
    #[serde(default)]
    overage_allowed: bool,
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
    let usable = |it: &&ModelSelection| {
        catalog.entry(&it.instance_id).is_some_and(|entry| {
            entry.is_usable()
                && entry.it.enabled
                && entry.it.installed
                && entry.it.auth.status != AuthStatus::Unauthenticated
        })
    };
    match fallback.filter(usable) {
        Some(fallback)
            if used_up(catalog, &default, now).is_some()
                && used_up(catalog, fallback, now).is_none() =>
        {
            fallback.clone()
        }
        _ => default,
    }
}

/// An allowance with nothing left in it.
#[derive(Debug, PartialEq)]
pub struct UsedUp {
    pub resets_at: Option<i64>,
}

/// The allowance that keeps a model from being used now.
pub fn used_up(catalog: &Catalog, it: &ModelSelection, now: i64) -> Option<UsedUp> {
    blocking(catalog.entry(&it.instance_id)?.it, &it.model, now)
}

fn blocking(provider: &ServerProvider, model: &str, now: i64) -> Option<UsedUp> {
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
    let used_up: Vec<&Window> = windows
        .iter()
        .filter(|it| {
            !it.overage_allowed && it.id != ignored && it.used_percent.unwrap_or(0.0) >= 100.0
        })
        .filter(|it| it.model_ids.as_ref().is_none_or(|ids| ids.iter().any(|id| id == model)))
        .filter(|it| it.provider_ids.as_ref().is_none_or(|ids| ids.iter().any(|id| id == maker)))
        .filter(|it| it.resets_at.as_deref().and_then(parse_time).is_none_or(|at| at > now))
        .collect();
    let first = |blocks: &dyn Fn(&str) -> bool| used_up.iter().find(|it| blocks(&it.id));
    let out = |id: &str| used_up.iter().any(|it| it.id == id);
    let found = match driver {
        "claudeAgent" => first(&|id| match id.strip_prefix("seven_day_") {
            Some(scope) => token(model).contains(scope),
            None => true,
        }),
        "cursor" => {
            let split = has("apiPercentUsed") && has("autoPercentUsed");
            let own =
                ["auto", "default", "grok", "composer"].iter().any(|it| model.starts_with(it));
            let blocks_all = !split && out("totalPercentUsed");
            let blocks_api = !own || out("autoPercentUsed");
            first(&|id| match id {
                "totalPercentUsed" => blocks_all,
                "apiPercentUsed" => !blocks_all && blocks_api,
                _ => false,
            })
        }
        "antigravity" => {
            let listed = provider.models.iter().find(|it| it.aliases.iter().any(|it| it == model));
            let slug = listed.map_or(model, |it| it.slug.as_str());
            let family = slug.split_once('-').map(|(family, _)| family);
            first(&|id| {
                !matches!(
                    (id.split_once('-').map(|(pool, _)| pool), family),
                    (Some("gemini"), Some("claude" | "gpt")) | (Some("3p"), Some("gemini"))
                )
            })
        }
        "opencode" => first(&|id| !id.starts_with("go_") || model.starts_with("opencode-go/")),
        _ => used_up.first(),
    };
    found.map(|it| UsedUp { resets_at: it.resets_at.as_deref().and_then(parse_time) })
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
