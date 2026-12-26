//! The pill above the footer while an agent's own program updates, and how that went.

use std::cmp::Reverse;
use std::collections::HashSet;
use std::time::Duration;

use rune::{El, LiveRegion, Side, Tx, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::server::{self, ProvidersChanged, ServerProvider};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Icon, after, font, icon};

const SUCCESS_SHOWN_FOR: Duration = Duration::from_secs(3);

#[derive(Default)]
struct State {
    /// The newest check when this app first looked. Updates that ended before it are old news.
    since: Option<String>,
    dismissed: HashSet<String>,
    providers: Vec<ServerProvider>,
    shown: Option<Notice>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Tone {
    Active,
    Failed,
    Unchanged,
    Succeeded,
}

/// One tone, and every provider it is about.
#[derive(Clone, Debug, PartialEq)]
struct Notice {
    tone: Tone,
    updates: Vec<Update>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Update {
    key: String,
    driver: String,
    finished_at: String,
    message: Option<String>,
    latest: Option<String>,
    installed: Option<String>,
    /// A server that is still running the old version.
    needs_restart: bool,
}

pub fn register(app: &mut App) {
    app.insert(State::default());
    app.on::<ProvidersChanged>(|app, tx, changed| {
        if server::primary_environment(app).as_ref() == Some(&changed.environment) {
            let providers = server::providers(app, &changed.environment).to_vec();
            set_provider_updates(app, tx, &providers);
        }
    });
}

/// Takes the providers of the main server. Its own events already feed this.
pub fn set_provider_updates(app: &mut App, tx: &mut Tx, providers: &[ServerProvider]) {
    let state = app.get_mut::<State>();
    if state.since.is_none() {
        state.since = providers.iter().map(|provider| provider.checked_at.clone()).max();
    }
    state.providers = providers.to_vec();
    refresh(app, tx);
}

fn refresh(app: &mut App, tx: &mut Tx) {
    let state = app.get_mut::<State>();
    let since = state.since.as_deref().unwrap_or_default();
    let next = notice(&state.providers, since, &state.dismissed);
    if next == state.shown {
        return;
    }
    let succeeded = next.clone().filter(|notice| notice.tone == Tone::Succeeded);
    state.shown = next;
    tx.animated();
    if let Some(succeeded) = succeeded {
        after(app, SUCCESS_SHOWN_FOR, move |app, tx| {
            if app.get::<State>().shown.as_ref() == Some(&succeeded) {
                dismiss(app, tx);
            }
        });
    }
}

fn dismiss(app: &mut App, tx: &mut Tx) {
    let state = app.get_mut::<State>();
    let updates = state.shown.iter().flat_map(|notice| &notice.updates);
    state.dismissed.extend(updates.map(|update| update.key.clone()));
    refresh(app, tx);
}

fn update(provider: &ServerProvider) -> Option<(Tone, Update)> {
    let state = provider.rest.get("updateState")?;
    let status = state["status"].as_str()?;
    let tone = match status {
        "queued" | "running" => Tone::Active,
        "failed" => Tone::Failed,
        "unchanged" => Tone::Unchanged,
        "succeeded" => Tone::Succeeded,
        _ => return None,
    };
    let own = |value: &serde_json::Value| value.as_str().map(str::to_owned);
    let finished_at = own(&state["finishedAt"]).unwrap_or_default();
    let message = own(&state["message"]);
    let installed = provider.rest.get("installedVersion").and_then(own);
    let (driver, words) = (&provider.driver, message.as_deref().unwrap_or_default());
    let update = Update {
        key: format!("{status}:{driver}:{finished_at}:{words}"),
        driver: driver.clone(),
        needs_restart: installed.is_some()
            && provider.version.is_some()
            && installed != provider.version,
        latest: provider.rest.get("versionAdvisory").and_then(|known| own(&known["latestVersion"])),
        installed: installed.or_else(|| provider.version.clone()),
        finished_at,
        message,
    };
    Some((tone, update))
}

/// Updates under way come first, then whichever outcome is the latest.
fn notice(
    providers: &[ServerProvider],
    since: &str,
    dismissed: &HashSet<String>,
) -> Option<Notice> {
    // Several accounts of one provider share its program. The latest to finish speaks for it.
    let mut active: Vec<Update> = Vec::new();
    let mut ended: Vec<(Tone, Update)> = Vec::new();
    for (tone, update) in providers.iter().filter_map(update) {
        if tone == Tone::Active {
            if !active.iter().any(|known| known.driver == update.driver) {
                active.push(update);
            }
        } else if !update.finished_at.is_empty() && update.finished_at.as_str() >= since {
            match ended.iter_mut().find(|(_, known)| known.driver == update.driver) {
                Some(known) if known.1.finished_at <= update.finished_at => *known = (tone, update),
                Some(_) => {}
                None => ended.push((tone, update)),
            }
        }
    }
    if !active.is_empty() {
        return Some(Notice { tone: Tone::Active, updates: active });
    }
    ended.retain(|(_, update)| !dismissed.contains(&update.key));
    let of = |tone| {
        let updates = ended.iter().filter(|(own, _)| *own == tone).map(|(_, u)| u.clone());
        Notice { tone, updates: updates.collect() }
    };
    [Tone::Failed, Tone::Unchanged, Tone::Succeeded]
        .map(of)
        .into_iter()
        .filter(|notice| !notice.updates.is_empty())
        .min_by_key(|notice| Reverse(notice.updates.iter().map(|u| u.finished_at.clone()).max()))
}

/// `PROVIDER_DISPLAY_NAMES` from `packages/contracts/src/model.ts`.
fn name(driver: &str) -> &str {
    match driver {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "cursor" => "Grok Build",
        "grok" => "Grok Build (legacy ACP)",
        "fx" => "fx",
        "githubCopilot" => "GitHub Copilot",
        "kiro" => "Kiro",
        "muse" => "Muse Code",
        "acpRegistry" => "ACP Registry",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        other => other,
    }
}

fn title(app: &App, notice: &Notice) -> String {
    let version = |version: &str| match version.starts_with('v') {
        true => version.to_owned(),
        false => format!("v{version}"),
    };
    let count = notice.updates.len() as i64;
    let many = |source| t(app, source, &[("count", count.into())]);
    let first = &notice.updates[0];
    let provider = || ("provider", name(&first.driver).into());
    match (notice.tone, count) {
        (Tone::Active, 1) => t(app, "Updating {provider}", &[provider()]),
        (Tone::Active, _) => many(
            "{count, plural, one {Updating {count} providers} other {Updating {count} providers}}",
        ),
        (Tone::Failed, 1) => match &first.latest {
            Some(latest) => {
                let args = [provider(), ("version", version(latest).into())];
                t(app, "{provider} {version} update failed", &args)
            }
            None => t(app, "{provider} update failed", &[provider()]),
        },
        (Tone::Failed, _) => many(
            "{count, plural, one {{count} provider updates failed} other {{count} provider updates failed}}",
        ),
        (Tone::Unchanged, 1) => t(app, "{provider} still needs an update", &[provider()]),
        (Tone::Unchanged, _) => many(
            "{count, plural, one {{count} providers still need updates} other {{count} providers still need updates}}",
        ),
        (Tone::Succeeded, 1) => match &first.installed {
            Some(installed) => {
                let args = [provider(), ("version", version(installed).into())];
                t(app, "{provider} updated: {version}", &args)
            }
            None => t(app, "{provider} updated", &[provider()]),
        },
        (Tone::Succeeded, _) => many(
            "{count, plural, one {{count} providers updated} other {{count} providers updated}}",
        ),
    }
}

fn description(app: &App, notice: &Notice) -> String {
    let updates = &notice.updates;
    let one = updates.len() == 1;
    let names: Vec<&str> = updates.iter().map(|update| name(&update.driver)).collect();
    let about = |source| t(app, source, &[("providers", names.join(", ").into())]);
    match notice.tone {
        Tone::Active if one => about("{providers} update in progress."),
        Tone::Active => about("{providers} updates are in progress."),
        Tone::Failed => match &updates[0].message {
            Some(message) if one => message.clone(),
            _ => about("{providers} failed to update. Check provider settings for details."),
        },
        Tone::Unchanged if one => {
            about("{providers} still appears outdated. Review provider settings for details.")
        }
        Tone::Unchanged => {
            about("{providers} still appear outdated. Review provider settings for details.")
        }
        Tone::Succeeded => {
            let restarts = updates.iter().filter(|update| update.needs_restart);
            let mut words: Vec<&str> = restarts.filter_map(|u| u.message.as_deref()).collect();
            words.dedup();
            match words.is_empty() {
                false => words.join("\n"),
                true if one => t(app, "New sessions will use the updated provider.", &[]),
                true => t(app, "New sessions will use the updated providers.", &[]),
            }
        }
    }
}

pub fn pill(app: &App) -> Option<El> {
    let c = &app.colors;
    let notice = app.get::<State>().shown.as_ref()?;
    let (mark, tint, fill) = match notice.tone {
        Tone::Active => (Icon::Download, c.text_muted, c.raised),
        Tone::Succeeded => (Icon::CircleCheck, c.success, c.raised),
        Tone::Unchanged => (Icon::TriangleAlert, c.attention, c.attention.alpha(0.12)),
        Tone::Failed => (Icon::TriangleAlert, c.error, c.error.alpha(0.12)),
    };
    let title = title(app, notice);
    let words = row()
        .key("sidebar-provider-update-open")
        .grow(1.0)
        .w(0.0)
        .min_h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .role("button")
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .help(description(app, notice))
        .help_side(Side::Top)
        .on_press(|app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Settings("providers")));
        })
        .child(icon(mark, 14.0).color(tint))
        .child(text(title).font(font::TINY_MEDIUM).color(c.text).truncate().shrink());
    let mut pill = row()
        .key("sidebar-provider-update")
        .w_full()
        .center_y()
        .radius(8.0)
        .fill(fill)
        .live_region(LiveRegion::Polite)
        .transition(t3_ui::motion::swap())
        .child(words);
    if matches!(notice.tone, Tone::Failed | Tone::Unchanged) {
        let close = Button::icon(Icon::X, t(app, "Dismiss provider update notice", &[]))
            .key("sidebar-provider-update-dismiss")
            .size(ButtonSize::Micro)
            .tooltip(t(app, "Dismiss until provider status changes", &[]))
            .tooltip_side(Side::Top)
            .on_press(dismiss);
        pill = pill.pr(4.0).child(close.build(app));
    }
    Some(pill)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn provider(driver: &str, status: &str, finished: Option<&str>) -> ServerProvider {
        let state = json!({ "status": status, "finishedAt": finished, "message": null });
        serde_json::from_value(json!({ "driver": driver, "updateState": state })).unwrap()
    }

    fn drivers(notice: &Notice) -> Vec<&str> {
        notice.updates.iter().map(|update| update.driver.as_str()).collect()
    }

    #[test]
    fn a_running_update_hides_how_others_ended() {
        let all = [
            provider("codex", "failed", Some("5")),
            provider("pi", "running", None),
            provider("pi", "queued", None),
        ];
        let shown = notice(&all, "1", &HashSet::new()).unwrap();
        assert_eq!((shown.tone, drivers(&shown)), (Tone::Active, vec!["pi"]));
    }

    #[test]
    fn the_latest_outcome_shows_until_dismissed_and_old_ones_never() {
        let mut all = vec![
            provider("codex", "failed", Some("5")),
            provider("codex", "succeeded", Some("4")),
            provider("pi", "unchanged", Some("6")),
            provider("kiro", "failed", Some("1")),
        ];
        let shown = notice(&all, "2", &HashSet::new()).unwrap();
        assert_eq!((shown.tone, drivers(&shown)), (Tone::Unchanged, vec!["pi"]));

        let mut dismissed: HashSet<String> = shown.updates.into_iter().map(|u| u.key).collect();
        let next = notice(&all, "2", &dismissed).unwrap();
        // Codex failed after its other account succeeded, so the failure stands.
        assert_eq!((next.tone, drivers(&next)), (Tone::Failed, vec!["codex"]));

        dismissed.extend(next.updates.into_iter().map(|update| update.key));
        assert_eq!(notice(&all, "2", &dismissed), None);
        all.push(provider("pi", "failed", Some("7")));
        assert!(notice(&all, "2", &dismissed).is_some());
    }
}
