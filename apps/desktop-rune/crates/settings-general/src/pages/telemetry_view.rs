//! The telemetry level of this device and of the servers it reaches.

use std::collections::HashMap;

use rune::{El, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::types::TelemetryTier as Tier;
use t3_prefs::{client, server, t, t_in};
use t3_sidebar_chrome as chrome;
use t3_store::Timestamp;
use t3_ui::{Button, ButtonKind, ButtonSize, Dialog, Toggle, close, font, link, open};

use super::about::PRIVACY_POLICY;
use super::telemetry::{Host, Plan, Reach, Step, plan, preselected, step};
use crate::rows::{choice, named};

const DIALOG: &str = "telemetry-change";

#[derive(Default)]
struct Telemetry {
    /// What servers answered to a change, until their configuration arrives again.
    statuses: HashMap<EnvironmentId, Value>,
    asking: Option<Tier>,
    /// Servers ticked to send more.
    selected: Vec<EnvironmentId>,
    /// Servers that have not answered yet.
    pending: usize,
    /// The names the last change did not reach.
    failed: Vec<String>,
}

pub fn register(app: &mut App) {
    app.insert(Telemetry::default());
    app.on::<server::ServerConfigChanged>(|app, _, _| {
        app.get_mut::<Telemetry>().statuses.clear();
    });
}

fn label(app: &App, tier: Tier) -> String {
    let source = match tier {
        Tier::Off => "Off",
        Tier::Minimal => "Minimal",
        Tier::Full => "Full",
    };
    t_in(app, "telemetry level", source, &[])
}

fn about(app: &App, tier: Tier) -> String {
    let source = match tier {
        Tier::Off => "Sends no usage data, error reports or diagnostics.",
        Tier::Minimal => "Sends basic usage data, such as the providers and models you use.",
        Tier::Full => "Also sends error reports, performance data and custom model names.",
    };
    t(app, source, &[])
}

fn status<'a>(app: &'a App, environment: &EnvironmentId) -> Option<&'a Value> {
    let answered = app.get::<Telemetry>().statuses.get(environment);
    answered.or_else(|| server::config(app, environment)?.get("observability")?.get("telemetry"))
}

fn tier_of(status: &Value, field: &str) -> Option<Tier> {
    serde_json::from_value(status.get(field)?.clone()).ok()
}

struct Listed {
    label: String,
    /// Why this server keeps its level.
    note: Option<String>,
    host: Host,
}

fn look(app: &App, environment: &EnvironmentId) -> (Host, Option<String>) {
    let say = |source: &str| Some(t(app, source, &[]));
    let status = status(app, environment);
    let paused = status.is_some_and(|status| status["paused"] == true);
    let (reach, note) = if !server::is_loaded(app, environment) {
        (Reach::Offline, say("Offline"))
    } else if status.is_none() || !server::capability(app, environment, "telemetryTiers") {
        (Reach::Unsupported, say("Older version"))
    } else if status.is_some_and(|status| !status["lockedBy"].is_null()) {
        let source = status.and_then(|status| status["lockDetail"].as_str());
        let note = match source {
            Some(source) => Some(t(app, "Locked by {source}", &[("source", source.into())])),
            None => say("Locked"),
        };
        (Reach::Locked, note)
    } else if paused {
        (Reach::Editable, say("Paused until its login shell answers"))
    } else {
        (Reach::Editable, None)
    };
    let choice = server::settings(app, environment).telemetry_tier;
    let sends = status.and_then(|status| tier_of(status, "effectiveTier")).unwrap_or(choice);
    (Host { environment: environment.clone(), reach, choice, sends, paused }, note)
}

fn hosts(app: &App) -> Vec<Listed> {
    let known = chrome::environments(app).into_iter();
    known
        .map(|environment| {
            let (host, note) = look(app, &environment.id);
            Listed { label: environment.label, note, host }
        })
        .collect()
}

fn only_hosts(listed: &[Listed]) -> Vec<Host> {
    listed.iter().map(|listed| listed.host.clone()).collect()
}

/// This computer's own server, when an environment variable or a policy decides its level.
fn local_lock(app: &App) -> Option<(Host, String)> {
    let (host, note) = look(app, &server::primary_environment(app)?);
    (host.reach == Reach::Locked).then(|| (host, note.unwrap_or_default()))
}

/// "Telemetry is off on this computer. Locked by DO_NOT_TRACK."
pub fn locked_off(app: &App) -> Option<String> {
    let (host, note) = local_lock(app)?;
    let off = t(app, "Telemetry is off on this computer.", &[]);
    (host.sends == Tier::Off).then(|| format!("{off} {note}."))
}

fn choose(app: &mut App, tier: Tier, tx: &mut Tx) {
    app.get_mut::<Telemetry>().failed.clear();
    let hosts = only_hosts(&hosts(app));
    let local = client::settings(app).telemetry_tier;
    match step(tier, local, &hosts) {
        Step::Nothing => {}
        Step::Apply => {
            let reviewed = hosts.iter().filter(|host| host.is_reviewed(tier));
            let selected = reviewed.map(|host| host.environment.clone()).collect();
            apply(app, tx, tier, selected);
        }
        Step::ConfirmOff | Step::Review => {
            let state = app.get_mut::<Telemetry>();
            state.selected = preselected(tier, local, &hosts);
            state.asking = Some(tier);
            open(app, tx, DIALOG);
        }
    }
    tx.animated();
}

fn apply(app: &mut App, tx: &mut Tx, tier: Tier, selected: Vec<EnvironmentId>) {
    let at = Timestamp::now().to_iso();
    if client::settings(app).telemetry_tier != tier {
        client::update(app, tx, |settings| {
            settings.telemetry_tier = tier;
            settings.telemetry_tier_updated_at = Some(at.clone());
        });
    }
    for Listed { label, host, .. } in hosts(app) {
        let Plan::Write { raise } = plan(tier, &host, &selected) else { continue };
        let mut payload = json!({ "tier": tier, "updatedAt": at });
        if raise {
            payload["raise"] = true.into();
        }
        app.get_mut::<Telemetry>().pending += 1;
        let environment = host.environment.clone();
        app.call(&host.environment, "server.setTelemetryTier", payload, move |app, tx, reply| {
            let state = app.get_mut::<Telemetry>();
            state.pending = state.pending.saturating_sub(1);
            match reply {
                Ok(status) => {
                    if tier_of(&status, "configuredTier") != Some(tier) {
                        state.failed.push(label);
                    }
                    state.statuses.insert(environment, status);
                }
                Err(_) => state.failed.push(label),
            }
            finish(app, tx);
        });
    }
    finish(app, tx);
}

fn finish(app: &mut App, tx: &mut Tx) {
    let state = app.get_mut::<Telemetry>();
    if state.pending == 0 && state.asking.take().is_some() {
        close(app, tx, DIALOG);
    }
    tx.animated();
}

pub fn rows(app: &App) -> [El; 1] {
    let state = app.get::<Telemetry>();
    let lock = local_lock(app);
    let tier = lock.as_ref().map_or(client::settings(app).telemetry_tier, |(host, _)| host.sends);
    let listed = hosts(app);
    let levels = Tier::ALL.iter().map(|tier| (*tier, label(app, *tier))).collect();
    let control =
        choice(app, "telemetry", levels, Some(tier), 160.0, lock.is_some(), |app, tier, tx| {
            choose(app, tier, tx);
        });
    let description = match &lock {
        Some((_, note)) => format!("{note}."),
        None => about(app, tier),
    };
    let row = named(app, "telemetry")
        .description(description)
        .status(link(app, &t(app, "Learn more", &[]), PRIVACY_POLICY))
        .control(control);
    question(app, &listed);

    let differs = |listed: &&Listed| {
        let known = matches!(listed.host.reach, Reach::Locked | Reach::Editable);
        known && (listed.host.sends != tier || listed.host.paused)
    };
    let differing: Vec<_> = listed.iter().filter(differs).collect();
    // The menu cannot pick the level it already shows, so this applies it again.
    let again = lock.is_none() && step(tier, tier, &only_hosts(&listed)) != Step::Nothing;
    if state.failed.is_empty() && differing.is_empty() && !again {
        return [row.build(app)];
    }
    let c = &app.colors;
    let mut below = col().w_full().gap(4.0);
    if !state.failed.is_empty() {
        let names = [("names", state.failed.join(", ").into())];
        let words = t(app, "Not changed: {names}.", &names);
        below = below.child(text(words).font(font::SMALL).color(c.error).wrap().shrink());
    }
    for listed in differing {
        below = below.child(host_line(app, listed));
    }
    if again {
        let again = Button::new(t(app, "Apply everywhere", &[]))
            .key("telemetry-apply")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .on_press(move |app, tx| choose(app, tier, tx));
        below = below.child(row_start(again.build(app)));
    }
    [row.below(below).build(app)]
}

fn row_start(content: El) -> El {
    row().w_full().pt(4.0).child(content)
}

fn host_line(app: &App, listed: &Listed) -> El {
    let c = &app.colors;
    let line = row().w_full().gap(12.0).center_y().py(2.0);
    let name = text(&listed.label).font(font::SMALL).color(c.text).truncate();
    let line = line.child(name.grow(1.0));
    let line = match &listed.note {
        Some(note) => line.child(text(note).font(font::SMALL).color(c.text_muted)),
        None => line,
    };
    let level = text(label(app, listed.host.sends)).font(font::SMALL).color(c.text);
    line.child(row().w(56.0).justify_end().child(level))
}

fn question(app: &App, listed: &[Listed]) {
    let state = app.get::<Telemetry>();
    let Some(tier) = state.asking else { return };
    let level = || [("level", label(app, tier).into())];
    let (title, body, act) = if tier == Tier::Off {
        let body = "T3 Code is open source. Telemetry tells us how many people use it and which providers and models they use.";
        (t(app, "Turn telemetry off?", &[]), t(app, body, &[]), t(app, "Turn off", &[]))
    } else {
        let title = t(app, "Use {level} telemetry?", &level());
        (title, about(app, tier), t(app, "Use {level}", &level()))
    };
    let saving = state.pending > 0;
    Dialog::new(DIALOG, title)
        .description(body)
        .alert()
        .locked(saving)
        .on_close(|app, _| app.get_mut::<Telemetry>().asking = None)
        .build(app, |dialog| {
            let dialog = match raises(app, tier, listed, saving) {
                Some(raises) => dialog.child(raises),
                None => dialog,
            };
            dialog.child(reach(app, tier, listed)).cancel(t(app, "Cancel", &[])).action(
                Button::new(act).key("telemetry-confirm").primary().busy(saving).on_press(
                    move |app, tx| {
                        let selected = app.get::<Telemetry>().selected.clone();
                        apply(app, tx, tier, selected);
                    },
                ),
            )
        });
}

fn raises(app: &App, tier: Tier, listed: &[Listed], saving: bool) -> Option<El> {
    let c = &app.colors;
    let mut lines = listed.iter().filter(|listed| listed.host.is_reviewed(tier)).peekable();
    lines.peek()?;
    let title = text(t(app, "Also send more from", &[])).font(font::SMALL).color(c.text_muted);
    let lines = lines.map(|listed| {
        let id = listed.host.environment.clone();
        let ticked = app.get::<Telemetry>().selected.contains(&id);
        let tick = Toggle::new(format!("telemetry-raise-{id}"), &listed.label, ticked)
            .disabled(saving)
            .on_change(move |app, on, tx| {
                let selected = &mut app.get_mut::<Telemetry>().selected;
                selected.retain(|known| *known != id);
                if on {
                    selected.push(id.clone());
                }
                tx.animated();
            })
            .checkbox(app);
        let line = row().w_full().gap(10.0).center_y().py(4.0).child(tick.grow(1.0));
        match &listed.note {
            Some(note) => line.child(text(note).font(font::SMALL).color(c.text_muted)),
            None => line,
        }
    });
    Some(col().w_full().child(title).children(lines))
}

/// Who the change reaches, and who keeps their level and why.
fn reach(app: &App, tier: Tier, listed: &[Listed]) -> El {
    let selected = &app.get::<Telemetry>().selected;
    let mut applied = Vec::new();
    let mut unchanged = Vec::new();
    if client::settings(app).telemetry_tier != tier {
        applied.push(t(app, "this device", &[]));
    }
    for listed in listed {
        match plan(tier, &listed.host, selected) {
            Plan::Write { .. } => applied.push(listed.label.clone()),
            Plan::Same => {}
            Plan::NotSelected if listed.host.is_reviewed(tier) => {}
            Plan::NotSelected | Plan::OutOfReach => unchanged.push(match &listed.note {
                Some(note) => format!("{} ({note})", listed.label),
                None => listed.label.clone(),
            }),
        }
    }
    let say = |source: &str, names: Vec<String>| {
        (!names.is_empty()).then(|| t(app, source, &[("names", names.join(", ").into())]))
    };
    let said = [say("Applies to: {names}.", applied), say("Not changed: {names}.", unchanged)];
    let said = said.into_iter().flatten().collect::<Vec<_>>().join(" ");
    text(said).font(font::SMALL).color(app.colors.text_muted).wrap().shrink()
}
