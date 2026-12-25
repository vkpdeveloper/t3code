//! T3 Connect on an environment: its tunnel, agent activity on phones, and held webhooks.

use std::collections::HashMap;
use std::time::Duration;

use rune::{El, Tx, col, row, text};
use serde_json::Value;
use t3_cloud::{LinkLoaded, LinkSettled, LinkWish, Status};
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Confirm, SettingsRow, Toast, Toggle, font};

use super::live::Env;
use super::{Access, scopes, state};
use crate::machine;

/// How often an environment checks its own tunnel.
const RECHECK: Duration = Duration::from_secs(30);
const HELP: &str =
    "https://github.com/pingdotgg/t3code/blob/main/docs/user/t3-connect-troubleshooting.md";

#[derive(Default)]
pub struct Connect {
    /// What was picked here, until the environment reports it back.
    asked: HashMap<EnvironmentId, Asked>,
    rechecks: bool,
}

#[derive(Clone, Copy)]
struct Asked {
    switch: Switch,
    on: bool,
    /// One environment says that it is done. Several at once would all say so.
    tell: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Tunnel,
    Activity,
    Webhooks,
}

impl Switch {
    fn key(self) -> &'static str {
        match self {
            Self::Tunnel => "t3-connect",
            Self::Activity => "publish-agent-activity",
            Self::Webhooks => "hold-webhooks-while-offline",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Tunnel => "T3 Connect",
            Self::Activity => "Publish agent activity",
            Self::Webhooks => "Hold webhooks while offline",
        }
    }
}

pub fn register(app: &mut App) {
    app.on::<LinkSettled>(|app, tx, settled| {
        let connect = &mut state(app).connect;
        let id = settled.environment.as_str();
        if !settled.ok {
            connect.asked.remove(id);
        } else if let Some(asked) = connect.asked.get(id).copied().filter(|asked| asked.tell) {
            tell(app, tx, id, asked);
        }
    });
    app.on::<LinkLoaded>(|app, tx, LinkLoaded(id)| {
        if !t3_cloud::is_link_busy(app, id) {
            state(app).connect.asked.remove(id.as_str());
        }
        tx.animated();
    });
}

/// Reads the links when the page opens, and again while it stays open.
pub fn follow(app: &mut App, _: &mut Tx) {
    for id in app.environments.keys().cloned().collect::<Vec<_>>() {
        t3_cloud::load_link(app, &id);
    }
    if !std::mem::replace(&mut state(app).connect.rechecks, true) {
        recheck_later(app);
    }
}

fn recheck_later(app: &App) {
    t3_ui::after(app, RECHECK, |app, tx| {
        state(app).connect.rechecks = false;
        if app.route == Route::Settings("access") {
            follow(app, tx);
        }
    });
}

pub fn is_offered(app: &App, env: &Env) -> bool {
    t3_cloud::is_configured(app)
        && env
            .scopes
            .is_some_and(|held| scopes::has(held, "relay:read") || scopes::has(held, "relay:write"))
}

fn wish(app: &App, id: &str) -> Option<LinkWish> {
    let link = t3_cloud::link_state(app, id)?;
    Some(LinkWish {
        tunnel: t3_cloud::has_active_tunnel(app, id),
        publish: link.publish_agent_activity,
        hold_webhooks: None,
    })
}

fn with(wish: LinkWish, switch: Switch, on: bool) -> LinkWish {
    match switch {
        Switch::Tunnel => LinkWish { tunnel: on, ..wish },
        Switch::Activity => LinkWish { publish: on, ..wish },
        Switch::Webhooks => LinkWish { hold_webhooks: Some(on), ..wish },
    }
}

/// `None` where the switch means nothing: no answer yet, or no tunnel to hold webhooks for.
pub fn is_on(app: &App, id: &str, switch: Switch) -> Option<bool> {
    let link = t3_cloud::link_state(app, id)?;
    let now = match switch {
        Switch::Tunnel => t3_cloud::has_active_tunnel(app, id),
        Switch::Activity => link.publish_agent_activity,
        Switch::Webhooks => {
            link.hold_webhooks_while_offline.filter(|_| t3_cloud::has_active_tunnel(app, id))?
        }
    };
    let asked = app.get::<Access>().connect.asked.get(id);
    Some(asked.filter(|asked| asked.switch == switch).map_or(now, |asked| asked.on))
}

/// Why the switch cannot be turned to `on`, if it cannot.
pub fn blocked(app: &App, env: &Env, switch: Switch, on: bool) -> Option<String> {
    let may = env.scopes.is_some_and(|held| scopes::has(held, "relay:write"));
    let denied = machine::policy_denies(app, &env.id, "connect");
    let leaves = switch == Switch::Tunnel && !on;
    if denied.is_some() && !leaves {
        return denied;
    }
    if !may {
        let words = "Your session does not have permission to manage T3 Connect access.";
        return Some(t(app, words, &[]));
    }
    let wish = with(wish(app, &env.id)?, switch, on);
    if leaves && wish.publish {
        if denied.is_some() {
            return denied;
        }
        // Activity alone takes a new link, which cannot be finished through the old tunnel.
        if t3_cloud::phase(app, &env.id).is_some() {
            return Some(t(app, "Turn off Agent activity first", &[]));
        }
    }
    let words = "This connection needs the relay configuration permission to configure T3 Connect.";
    t3_cloud::needs_permission(app, &env.id, wish).then(|| t(app, words, &[]))
}

/// Turns the switch on every environment in `envs`, after asking when that cannot be undone here.
pub fn change(app: &mut App, tx: &mut Tx, switch: Switch, on: bool, envs: &[EnvironmentId]) {
    let question = (switch == Switch::Tunnel && !on).then(|| off_question(app, envs)).flatten();
    let envs = envs.to_vec();
    let Some(words) = question else { return save(app, tx, switch, on, &envs) };
    let question = Confirm::new(t(app, "Turn off the managed tunnel?", &[]))
        .body(words)
        .action(t(app, "Turn off", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .on_confirm(move |app, tx| save(app, tx, switch, on, &envs));
    t3_ui::confirm(app, tx, question);
}

fn off_question(app: &App, envs: &[EnvironmentId]) -> Option<String> {
    let line = |words: &str, those: &dyn Fn(&EnvironmentId) -> bool| {
        let names: Vec<_> =
            envs.iter().filter(|id| those(id)).map(|id| machine::label(app, id)).collect();
        let names = names.join(", ");
        (!names.is_empty()).then(|| t(app, words, &[("environments", names.as_str().into())]))
    };
    let lost = line("This device loses its connection to {environments}.", &|id| {
        t3_cloud::phase(app, id).is_some()
    });
    let last = line("You can't turn it back on from here for {environments}.", &|id| {
        !machine::may(app, id, "relay:configure")
    });
    let lines: Vec<_> = lost.into_iter().chain(last).collect();
    (!lines.is_empty()).then(|| lines.join(" "))
}

fn save(app: &mut App, tx: &mut Tx, switch: Switch, on: bool, envs: &[EnvironmentId]) {
    let tell = envs.len() == 1;
    for id in envs {
        let Some(wish) = wish(app, id).filter(|_| !t3_cloud::is_link_busy(app, id)) else {
            continue;
        };
        state(app).connect.asked.insert(id.clone(), Asked { switch, on, tell });
        t3_cloud::set_link(app, tx, id, with(wish, switch, on));
    }
    tx.animated();
}

fn tell(app: &mut App, tx: &mut Tx, id: &str, asked: Asked) {
    let publishes = t3_cloud::link_state(app, id).is_some_and(|link| link.publish_agent_activity);
    let (title, words) = match (asked.switch, asked.on) {
        (Switch::Tunnel, true) => {
            ("T3 Connect linked", "This environment is available through T3 Connect.")
        }
        (Switch::Tunnel, false) if publishes => (
            "T3 Connect tunnel disabled",
            "The managed tunnel was removed. Agent activity publishing stays on.",
        ),
        (Switch::Tunnel, false) => {
            ("T3 Connect unlinked", "This environment is no longer available through T3 Connect.")
        }
        (Switch::Activity, true) => (
            "Agent activity enabled",
            "This environment publishes agent activity to your mobile clients.",
        ),
        (Switch::Activity, false) => {
            ("Agent activity disabled", "This environment will stop publishing agent activity.")
        }
        (Switch::Webhooks, true) => (
            "Webhooks held while offline",
            "T3 Connect keeps webhook requests for up to 24 hours while this environment is offline.",
        ),
        (Switch::Webhooks, false) => (
            "Webhooks no longer held",
            "Requests to an offline environment now fail. Anything already held is still delivered.",
        ),
    };
    let toast = Toast::success(t(app, title, &[])).description(t(app, words, &[]));
    t3_ui::toast(app, tx, toast);
}

/// "Sign in", or a way to try again when T3 Connect did not answer.
pub fn sign_in(app: &App) -> El {
    let (words, press): (_, fn(&mut App, &mut Tx)) = match t3_cloud::status(app) {
        Status::LoadFailed(_) => ("Retry sign-in", t3_cloud::retry),
        _ => ("Sign in", t3_cloud::open_sign_in),
    };
    Button::new(t(app, words, &[]))
        .key("connect-sign-in")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(press)
        .build(app)
}

pub fn is_signed_out(app: &App) -> bool {
    matches!(t3_cloud::status(app), Status::SignedOut | Status::LoadFailed(_))
}

/// One environment's rows.
pub fn rows(app: &App, env: &Env) -> Vec<El> {
    if !is_offered(app, env) {
        return Vec::new();
    }
    let plain = |words: &str| {
        let title = t(app, Switch::Tunnel.title(), &[]);
        SettingsRow::new(Switch::Tunnel.key(), title).description(t(app, words, &[])).build(app)
    };
    if !env.scopes.is_some_and(|held| scopes::has(held, "relay:read")) {
        let words = "To edit these settings, pair this connection with both View relay and Manage relay permissions.";
        return vec![plain(words)];
    }
    let link = t3_cloud::link_state(app, &env.id);
    let tunnel = is_on(app, &env.id, Switch::Tunnel).unwrap_or(false);
    let revoked = link.is_some_and(|link| link.link_revoked == Some(true));
    let denied = machine::policy_denies(app, &env.id, "connect");
    // Turning it on takes more permission than turning it off.
    let here = t3_cloud::can_link(app, &env.id)
        && link.is_none_or(|link| link.linkable_here != Some(false));
    let switch_shown = here || link.is_none() || denied.is_some() || tunnel;
    let signed_out = is_signed_out(app);
    let mut rows = Vec::new();
    if switch_shown {
        rows.push(tunnel_row(app, env, tunnel, denied));
    } else if revoked {
        rows.push(plain("This environment was removed from T3 Connect. Run `t3 connect link` on the host to link it again."));
    } else {
        rows.push(plain("Run `t3 connect link` on the host, then restart T3 Code there."));
    }
    if !(signed_out && switch_shown) {
        let row = if signed_out {
            let title = t(app, Switch::Activity.title(), &[]);
            let words = "Sign in to send activity to mobile notifications and Live Activities.";
            SettingsRow::new(Switch::Activity.key(), title)
                .description(t(app, words, &[]))
                .control(sign_in(app))
        } else {
            let words =
                "Send activity to mobile notifications and Live Activities without T3 Connect.";
            switch_row(app, env, Switch::Activity).description(t(app, words, &[]))
        };
        rows.push(row.build(app));
    }
    if !signed_out && tunnel {
        let words = "Keep webhook requests for up to 24 hours while this environment is offline, then deliver them. Off: T3 Connect only forwards requests and stores nothing.";
        rows.push(
            switch_row(app, env, Switch::Webhooks).description(t(app, words, &[])).build(app),
        );
    }
    rows
}

fn switch_row(app: &App, env: &Env, switch: Switch) -> SettingsRow {
    let on = is_on(app, &env.id, switch);
    let known = on.is_some() || switch == Switch::Webhooks;
    let on = on.unwrap_or(false);
    let reason = blocked(app, env, switch, !on);
    let waits = !known
        || t3_cloud::account(app).is_none()
        || t3_cloud::is_link_busy(app, &env.id)
        || reason.is_some();
    let id = env.id.clone();
    let title = t(app, switch.title(), &[]);
    let toggle = Toggle::new(format!("{}-switch", switch.key()), title.clone(), on)
        .disabled(waits && reason.is_none())
        .on_change(move |app, on, tx| change(app, tx, switch, on, std::slice::from_ref(&id)))
        .switch(app);
    SettingsRow::new(switch.key(), title).locked(reason).control(toggle)
}

fn tunnel_row(app: &App, env: &Env, on: bool, denied: Option<String>) -> El {
    let link = t3_cloud::link_state(app, &env.id);
    let reach = link.filter(|_| on).and_then(|link| link.reachability.as_ref());
    let reach_status = reach.and_then(|reach| reach["status"].as_str());
    let out_of_sync = !on && link.is_some_and(|link| link.has_tunnel());
    let signed_out = is_signed_out(app);
    let words = if signed_out {
        "Sign in to make this environment available to your other devices through T3 Connect."
    } else if link.is_some_and(|link| link.link_revoked == Some(true)) {
        "This environment was removed from T3 Connect. Turn it on to link it again."
    } else if on {
        match reach_status {
            Some("unreachable") => {
                "T3 Connect is on, but other devices cannot reach this environment."
            }
            Some("reachable") => {
                "This environment is available to your other devices through T3 Connect."
            }
            _ => "T3 Connect is on. Reachability has not been checked yet.",
        }
    } else if out_of_sync {
        "T3 Connect is out of sync. This environment is linked only to publish agent activity, so other devices cannot connect. Turn T3 Connect on to repair it."
    } else {
        "Make this environment available to your other devices through T3 Connect."
    };
    let locked = denied.is_some() && !on;
    let words = denied.filter(|_| !on).unwrap_or_else(|| t(app, words, &[]));
    let limited = t3_cloud::is_out_of_tunnels(app, &env.id);
    let error = t3_cloud::link_error(app, &env.id).filter(|_| !limited && !signed_out);
    let status = match error {
        Some(error) => Some(problem(app, error)),
        None => reach.map(|reach| reachability(app, reach)),
    };
    let mut row = if signed_out {
        SettingsRow::new(Switch::Tunnel.key(), t(app, Switch::Tunnel.title(), &[]))
            .control(sign_in(app))
    } else {
        switch_row(app, env, Switch::Tunnel)
    };
    row = row.description(words);
    if let Some(status) = status {
        row = row.status(status);
    }
    if !signed_out && !locked {
        let usage = t3_cloud::tunnel_usage_lines(app, !limited);
        let limit = limited.then(|| t3_cloud::tunnel_limit_notice(app));
        if usage.is_some() || limit.is_some() {
            row = row.below(col().w_full().gap(12.0).children(usage).children(limit));
        }
    }
    row.build(app)
}

fn problem(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.error).wrap().selectable(true)
}

/// What the environment found when it last tried its own public address.
fn reachability(app: &App, reach: &Value) -> El {
    if reach["status"] == "unreachable" {
        return unreachable(app, reach);
    }
    let count = reach["readyConnections"].as_i64();
    let connections = count.map(|count| {
        let words = "{count, plural, one {{count} connection} other {{count} connections}}";
        t(app, words, &[("count", count.into())])
    });
    let protocol = reach["protocol"].as_str().filter(|it| !it.is_empty()).map(str::to_uppercase);
    let parts = [Some(t(app, "Tunnel connected", &[])), connections, protocol];
    crate::note(app, parts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
}

fn unreachable(app: &App, reach: &Value) -> El {
    let part = |key: &str| reach[key].as_str().filter(|it| !it.is_empty()).map(str::to_owned);
    let fix = part("fix").map(|fix| t(app, "Fix: {fix}", &[("fix", fix.as_str().into())]));
    let words = [part("reason"), part("hint"), fix].into_iter().flatten().collect::<Vec<_>>();
    let section = match reach["cause"].as_str().unwrap_or_default() {
        "not_linked" => "sign-in-account-or-link-problems",
        "edge_unreachable" => "port-7844-is-blocked-on-the-host",
        "origin_unreachable" | "unexpected_response" => {
            "the-tunnel-works-but-t3-code-does-not-answer"
        }
        "dns_failed" | "timeout" => "the-t3-connect-address-does-not-resolve-or-answer",
        _ => "the-hosts-tunnel-is-offline",
    };
    col().w_full().gap(4.0).child(problem(app, words.join(" "))).child(row().child(t3_ui::link(
        app,
        &t(app, "More info", &[]),
        format!("{HELP}#{section}"),
    )))
}

/// Tunnels that are on but let nobody through, and links that could not be read, one row each.
pub fn problems(app: &App, envs: &[Env]) -> Vec<El> {
    let rows = envs.iter().filter(|env| env.online && is_offered(app, env)).filter_map(|env| {
        let named = |key: &str, title: &str| {
            let key = format!("{key}-{}", env.id);
            SettingsRow::new(key, t(app, title, &[])).description(env.label)
        };
        let Some(link) = t3_cloud::link_state(app, &env.id) else {
            let error = t3_cloud::link_error(app, &env.id)?;
            let id = env.id.clone();
            let again = Button::new(t(app, "Try again", &[]))
                .key(format!("connect-again-{id}"))
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Xs)
                .on_press(move |app, tx| {
                    t3_cloud::load_link(app, &id);
                    tx.animated();
                });
            let row = named("connect-unread", "Couldn't check T3 Connect");
            return Some(row.status(problem(app, error)).control(again.build(app)).build(app));
        };
        let reach = link.reachability.as_ref()?;
        let broken = reach["status"] == "unreachable" && t3_cloud::has_active_tunnel(app, &env.id);
        broken.then(|| {
            named("tunnel-broken", "Tunnel not working").status(unreachable(app, reach)).build(app)
        })
    });
    rows.collect()
}

/// One switch for the same thing on every environment that has it.
pub fn shared(app: &App, envs: &[Env], switch: Switch) -> Option<El> {
    let envs: Vec<_> = envs.iter().filter(|env| env.online && is_offered(app, env)).collect();
    let known: Vec<_> =
        envs.iter().filter_map(|env| Some((*env, is_on(app, &env.id, switch)?))).collect();
    let title = t(app, switch.title(), &[]);
    let words = match switch {
        Switch::Tunnel => "Makes environments available to your other devices through T3 Connect.",
        Switch::Activity => {
            "Sends activity to mobile notifications and Live Activities. Works without T3 Connect."
        }
        Switch::Webhooks => {
            "Keeps webhook requests for up to 24 hours while an environment is offline, then delivers them."
        }
    };
    let row = SettingsRow::new(switch.key(), title.clone());
    if t3_cloud::account(app).is_none() {
        let offered = switch == Switch::Tunnel && !envs.is_empty() && is_signed_out(app);
        return offered
            .then(|| row.description(t(app, words, &[])).control(sign_in(app)).build(app));
    }
    if known.is_empty() {
        let waits = switch != Switch::Webhooks
            && envs.iter().any(|env| t3_cloud::link_error(app, &env.id).is_none());
        return waits.then(|| row.description(t(app, "Checking…", &[])).build(app));
    }
    let count = known.iter().filter(|(_, on)| *on).count();
    let on = count == known.len();
    let next = !on;
    let reasons: Vec<_> = known
        .iter()
        .filter(|(_, on)| *on != next)
        .map(|(env, _)| (env, blocked(app, env, switch, next)))
        .collect();
    let ids: Vec<EnvironmentId> = reasons
        .iter()
        .filter(|(_, reason)| reason.is_none())
        .map(|(env, _)| env.id.clone())
        .collect();
    let reason = if ids.is_empty() { reasons.into_iter().find_map(|(_, it)| it) } else { None };
    let busy = known.iter().any(|(env, _)| t3_cloud::is_link_busy(app, &env.id));
    let toggle = Toggle::new(format!("{}-switch", switch.key()), title, on)
        .mixed(count > 0 && !on)
        .disabled(busy)
        .on_change(move |app, on, tx| change(app, tx, switch, on, &ids))
        .switch(app);
    let row = row.description(t(app, words, &[])).locked(reason).control(toggle);
    let limited = switch == Switch::Tunnel
        && known.iter().any(|(env, _)| t3_cloud::is_out_of_tunnels(app, &env.id));
    let row = if limited { row.below(t3_cloud::tunnel_limit_notice(app)) } else { row };
    Some(row.build(app))
}
