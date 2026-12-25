//! Publishing an environment through T3 Connect: a tunnel to reach it, its agent activity, or both.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rune::{El, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, StreamEvent, Subscription};
use t3_prefs::t;
use t3_ui::{Button, Dialog, Icon, close, font, icon, open, progress, settings_card};
use ureq::http::Uri;

use crate::access::Route;
use crate::account::{AccountChanged, Query, account, is_configured, work};
use crate::connections::route;
use crate::environments::{LinksChanged, failed, linked_environments, refresh};
use crate::failure::{Failure, Kind};
use crate::relay::{Client, ProviderKind};

const INSTALL: &str = "cloud-relay-client";
/// Linking may start a tunnel before the environment answers.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The tunnel closes before the environment can answer through it.
const THROUGH_TUNNEL: Duration = Duration::from_secs(15);

/// What an environment says about its own link.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkState {
    pub linked: bool,
    pub cloud_user_id: Option<String>,
    /// Older servers do not say, and then a link always has a tunnel.
    pub managed_tunnel_active: Option<bool>,
    pub publish_agent_activity: bool,
    pub hold_webhooks_while_offline: Option<bool>,
    pub link_revoked: Option<bool>,
    /// The environment's own last check of its public address.
    pub reachability: Option<Value>,
    pub tunnel_hostname: Option<String>,
    /// Whether linking works from this client.
    pub linkable_here: Option<bool>,
}

impl LinkState {
    pub fn has_tunnel(&self) -> bool {
        self.link_revoked != Some(true) && self.managed_tunnel_active.unwrap_or(self.linked)
    }
}

/// What the person wants an environment to share.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkWish {
    pub tunnel: bool,
    pub publish: bool,
    /// `None` leaves it as it is.
    pub hold_webhooks: Option<bool>,
}

/// An environment answered [`load_link`], or failed to.
#[derive(Clone, Debug)]
pub struct LinkLoaded(pub String);

/// The outcome of [`set_link`].
#[derive(Clone, Debug)]
pub struct LinkSettled {
    pub environment: String,
    pub ok: bool,
}

#[derive(Default)]
struct Link {
    state: Query<LinkState>,
    scopes: HashSet<String>,
    busy: bool,
    error: Option<Failure>,
}

#[derive(Default)]
struct Links {
    by_environment: HashMap<String, Link>,
    install: Option<Install>,
}

struct Install {
    environment: String,
    wish: LinkWish,
    version: String,
    /// `None` until the person agreed to install.
    stage: Option<usize>,
    follow: Option<Subscription>,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Links::default());
    app.on::<AccountChanged>(|app, tx, _| {
        close(app, tx, INSTALL);
        let links = state(app);
        links.install = None;
        // An answer for the previous account is dropped, so nothing would clear these.
        for link in links.by_environment.values_mut() {
            link.busy = false;
            link.error = None;
            link.state.pending = false;
        }
    });
}

fn state(app: &mut App) -> &mut Links {
    app.get_mut::<Links>()
}

fn link_mut<'a>(app: &'a mut App, environment: &str) -> &'a mut Link {
    state(app).by_environment.entry(environment.into()).or_default()
}

fn link<'a>(app: &'a App, environment: &str) -> Option<&'a Link> {
    app.try_get::<Links>()?.by_environment.get(environment)
}

/// `None` until the environment answered. Ask with [`load_link`].
pub fn link_state<'a>(app: &'a App, environment: &str) -> Option<&'a LinkState> {
    link(app, environment)?.state.data.as_ref()
}

pub fn link_error(app: &App, environment: &str) -> Option<String> {
    let link = link(app, environment)?;
    let error = link.error.as_ref().or(link.state.error.as_ref())?;
    Some(error.text(app))
}

/// Whether the last change failed because the account has no tunnel left.
pub fn is_out_of_tunnels(app: &App, environment: &str) -> bool {
    link(app, environment)
        .and_then(|link| link.error.as_ref())
        .is_some_and(|failure| failure.kind == Kind::TunnelLimit)
}

pub fn is_link_busy(app: &App, environment: &str) -> bool {
    link(app, environment).is_some_and(|link| link.busy)
}

/// Whether this client may view and change the link, and set up a new one.
pub fn can_link(app: &App, environment: &str) -> bool {
    link(app, environment).is_some_and(|link| {
        ["relay:read", "relay:write", "relay:configure"]
            .iter()
            .all(|scope| link.scopes.contains(*scope))
    })
}

/// Whether this client may decide who can connect to the environment.
pub(crate) fn can_change_access(app: &App, environment: &str) -> bool {
    link(app, environment).is_some_and(|link| link.scopes.contains("access:write"))
}

fn provider_kind(app: &App, environment: &str) -> Option<ProviderKind> {
    let found = linked_environments(app).iter().find(|it| it.environment_id == environment);
    found.map(|it| it.endpoint.provider_kind)
}

/// A tunnel that the environment has but T3 Connect does not list is not one to rely on.
fn is_tunnel_active(state: &LinkState, listed: Option<ProviderKind>) -> bool {
    state.has_tunnel() && listed.is_none_or(|kind| kind == ProviderKind::CloudflareTunnel)
}

/// Whether other devices can reach the environment through T3 Connect.
pub fn has_active_tunnel(app: &App, environment: &str) -> bool {
    link_state(app, environment)
        .is_some_and(|state| is_tunnel_active(state, provider_kind(app, environment)))
}

/// Whether `wish` needs a new link. Anything else only changes settings on the current one.
fn replaces_link(state: &LinkState, listed: Option<ProviderKind>, wish: LinkWish) -> bool {
    (wish.tunnel || wish.publish)
        && (!state.linked
            || state.link_revoked == Some(true)
            || is_tunnel_active(state, listed) != wish.tunnel)
}

/// Whether `wish` takes the permission to set up a new link, and this client lacks it.
pub fn needs_permission(app: &App, environment: &str, wish: LinkWish) -> bool {
    let Some(state) = link_state(app, environment) else { return false };
    replaces_link(state, provider_kind(app, environment), wish)
        && !link(app, environment).is_some_and(|link| link.scopes.contains("relay:configure"))
}

/// Reads an environment's link and what this client may do with it.
pub fn load_link(app: &mut App, environment: &str) {
    let Some(route) = route(app, environment).filter(|_| is_configured(app)) else { return };
    if !link_mut(app, environment).state.start() {
        return;
    }
    let id = environment.to_owned();
    let read = move |client: &Arc<Client>| read_link(client, &route);
    work(app, read, move |app, tx, result| {
        let link = link_mut(app, &id);
        link.state.finish(result.map(|(state, scopes)| {
            link.scopes = scopes;
            state
        }));
        app.emit(tx, LinkLoaded(id));
        tx.animated();
    });
}

fn read_link(client: &Client, route: &Route) -> Result<(LinkState, HashSet<String>), Failure> {
    let session = client.ask(route, "GET", "/api/auth/session", None, TIMEOUT)?;
    let state = client.ask(route, "GET", "/api/connect/link-state", None, TIMEOUT)?;
    let state = serde_json::from_value(state).map_err(|_| Failure::unreadable())?;
    Ok((state, granted(&session)))
}

/// Newer servers name every grant in `permissions` and keep `scopes` to what older clients know,
/// which leaves out `relay:configure`.
fn granted(session: &Value) -> HashSet<String> {
    let names = session["permissions"].as_array().or_else(|| session["scopes"].as_array());
    names.into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// Links, unlinks or updates an environment until it matches `wish`. [`LinkSettled`] follows.
pub fn set_link(app: &mut App, tx: &mut Tx, environment: &str, wish: LinkWish) {
    if is_link_busy(app, environment) || app.get::<Links>().install.is_some() {
        return;
    }
    let refuse = |app: &mut App, tx: &mut Tx, source| {
        settle(app, tx, environment.to_owned(), Err(Failure::new(Kind::Other, source)));
    };
    let link = link(app, environment);
    let may = |scope| link.is_some_and(|link| link.scopes.contains(scope));
    let wanted = wish.tunnel || wish.publish;
    let Some(state) = link_state(app, environment) else {
        return refuse(app, tx, "Wait until the current T3 Connect settings can be read.");
    };
    if !may("relay:read") || !may("relay:write") {
        let source = "This connection needs permission to view and manage T3 Connect settings.";
        return refuse(app, tx, source);
    }
    if wanted && account(app).is_none() {
        return refuse(app, tx, "Sign in to T3 Connect before enabling this.");
    }
    let replaces = replaces_link(state, provider_kind(app, environment), wish);
    if replaces && !may("relay:configure") {
        let source =
            "This connection needs the relay configuration permission to configure T3 Connect.";
        return refuse(app, tx, source);
    }
    let link = link_mut(app, environment);
    link.busy = true;
    link.error = None;
    tx.animated();
    if replaces && wish.tunnel {
        check_relay_client(app, environment.to_owned(), wish);
    } else {
        apply(app, environment.to_owned(), wish, replaces);
    }
}

fn settle(app: &mut App, tx: &mut Tx, environment: String, result: Result<(), Failure>) {
    let link = link_mut(app, &environment);
    link.busy = false;
    let ok = result.is_ok();
    if let Err(failure) = result {
        link.error = Some(failure.clone());
        if failure.kind != Kind::TunnelLimit {
            failed(app, tx, t!(app, "Could not update T3 Connect"), &failure);
        }
    }
    load_link(app, &environment);
    refresh(app, tx);
    app.emit(tx, LinkSettled { environment, ok });
    app.emit(tx, LinksChanged);
    tx.animated();
}

/// A tunnel needs a program on the environment, so make sure it is there first.
fn check_relay_client(app: &mut App, environment: String, wish: LinkWish) {
    let id = environment.clone();
    app.call(&environment, "cloud.getRelayClientStatus", json!({}), move |app, tx, result| {
        let unknown = || Failure::new(Kind::Other, "Could not check relay client availability.");
        let status = result.unwrap_or_default();
        match status["status"].as_str() {
            Some("available") => apply(app, id, wish, true),
            Some("missing") => {
                let version = status["version"].as_str().unwrap_or_default().to_owned();
                state(app).install =
                    Some(Install { environment: id, wish, version, stage: None, follow: None });
                open(app, tx, INSTALL);
            }
            Some("unsupported") => {
                settle(app, tx, id, Err(unsupported(&status)));
            }
            _ => settle(app, tx, id, Err(unknown())),
        }
    });
}

fn unsupported(status: &Value) -> Failure {
    let part = |key: &str| status[key].as_str().unwrap_or_default().to_owned();
    Failure::new(
        Kind::Blocked,
        "T3 Code cannot install the relay client automatically on {platform}-{arch}.",
    )
    .with("platform", part("platform"))
    .with("arch", part("arch"))
}

const STAGES: [(&str, &str); 7] = [
    ("checking", "Checking current installation"),
    ("waiting_for_lock", "Waiting for installer"),
    ("downloading", "Downloading relay client"),
    ("verifying", "Verifying download"),
    ("installing", "Installing relay client"),
    ("validating", "Validating executable"),
    ("activating", "Activating installation"),
];

fn install(app: &mut App, _: &mut Tx) {
    let Some(waiting) = state(app).install.as_mut().filter(|it| it.stage.is_none()) else {
        return;
    };
    waiting.stage = Some(0);
    let environment = waiting.environment.clone();
    let follow =
        app.subscribe(&environment, "cloud.installRelayClient", json!({}), |app, tx, event| {
            let Some(running) = state(app).install.as_mut() else { return };
            match event {
                StreamEvent::Values(values) => {
                    for value in values {
                        if value["type"] == "progress" {
                            let at = STAGES.iter().position(|(id, _)| value["stage"] == *id);
                            running.stage = at.or(running.stage);
                        } else if value["type"] == "complete" {
                            let status = &value["status"];
                            let done = if status["status"] == "available" {
                                Ok(())
                            } else {
                                Err(unsupported(status))
                            };
                            return installed(app, tx, done);
                        }
                    }
                    tx.animated();
                }
                StreamEvent::End(end) => {
                    let failure = match end {
                        Err(t3_core::RpcError::Failed(error)) => {
                            let words = error["message"].as_str().unwrap_or_default().to_owned();
                            Failure::said(Kind::Other, words)
                        }
                        _ => Failure::new(
                            Kind::Other,
                            "The connection dropped before this finished.",
                        ),
                    };
                    installed(app, tx, Err(failure));
                }
            }
        });
    match (follow, &mut state(app).install) {
        (Some(follow), Some(running)) => running.follow = Some(follow),
        (_, Some(_)) => state(app).install.as_mut().unwrap().stage = None,
        _ => {}
    }
}

fn installed(app: &mut App, tx: &mut Tx, result: Result<(), Failure>) {
    let Some(done) = state(app).install.take() else { return };
    close(app, tx, INSTALL);
    match result {
        Ok(()) => apply(app, done.environment, done.wish, true),
        Err(failure) => settle(app, tx, done.environment, Err(failure)),
    }
}

fn cancel_install(app: &mut App, tx: &mut Tx) {
    let Some(cancelled) = state(app).install.take() else { return };
    close(app, tx, INSTALL);
    link_mut(app, &cancelled.environment).busy = false;
    app.emit(tx, LinkSettled { environment: cancelled.environment, ok: false });
}

fn apply(app: &mut App, environment: String, wish: LinkWish, replaces: bool) {
    let Some(route) = route(app, &environment) else {
        link_mut(app, &environment).busy = false;
        return;
    };
    let signed_in = account(app).is_some();
    let id = environment.clone();
    let run = move |client: &Arc<Client>| {
        if !wish.tunnel && !wish.publish {
            return unlink(client, &route, &id, signed_in);
        }
        if replaces {
            make_link(client, &route, &id, wish.tunnel)?;
        }
        let mut preferences = json!({ "publishAgentActivity": wish.publish });
        if let Some(hold) = wish.hold_webhooks {
            preferences["holdWebhooksWhileOffline"] = hold.into();
        }
        client.ask(&route, "POST", "/api/connect/preferences", Some(preferences), TIMEOUT)?;
        Ok(())
    };
    work(app, run, move |app, tx, result| settle(app, tx, environment, result));
}

fn unlink(client: &Client, route: &Route, id: &str, signed_in: bool) -> Result<(), Failure> {
    let timeout = if route.bound { THROUGH_TUNNEL } else { TIMEOUT };
    match client.ask(route, "POST", "/api/connect/unlink", None, timeout) {
        // Its own tunnel went away under the answer. Taking it off the account settles it.
        Err(failure)
            if route.bound
                && signed_in
                && matches!(failure.kind, Kind::Unreachable | Kind::TimedOut) => {}
        other => drop(other?),
    }
    if !signed_in {
        return Ok(());
    }
    client.deregister(id).map_err(|failure| {
        Failure::new(
            Kind::Other,
            "Disconnected here, but T3 Connect still lists it. Remove it in Account.",
        )
        .traced(failure.trace_id)
    })
}

fn make_link(client: &Client, route: &Route, id: &str, managed: bool) -> Result<(), Failure> {
    let ask = |path: &str, body| client.ask(route, "POST", path, Some(body), TIMEOUT);
    let relay = &client.config.relay;
    let kind = if managed { "cloudflare_tunnel" } else { "manual" };
    let proof = ask(
        "/api/connect/link-proof",
        json!({
            "challenge": client.link_challenge(managed)?,
            "relayIssuer": relay,
            "endpoint": {
                "httpBaseUrl": route.http_base,
                "wsBaseUrl": route.http_base.replacen("http", "ws", 1),
                "providerKind": kind,
            },
            "origin": { "localHttpHost": "127.0.0.1", "localHttpPort": port(&route.http_base) },
        }),
    )?;
    let link = client.link(managed, proof)?;
    if link["environmentId"] != id {
        return Err(Failure::new(
            Kind::Blocked,
            "Relay returned credentials for a different environment.",
        ));
    }
    if link["endpoint"]["providerKind"] != kind {
        return Err(Failure::new(
            Kind::Blocked,
            "Relay returned credentials for a different endpoint provider.",
        ));
    }
    ask(
        "/api/connect/relay-config",
        json!({
            "relayUrl": relay,
            "relayIssuer": link["relayIssuer"],
            "cloudUserId": link["cloudUserId"],
            "environmentCredential": link["environmentCredential"],
            "cloudMintPublicKey": link["cloudMintPublicKey"],
            "endpointRuntime": link["endpointRuntime"],
        }),
    )?;
    Ok(())
}

fn port(url: &str) -> u16 {
    let uri: Option<Uri> = url.parse().ok();
    let named = uri.as_ref().and_then(Uri::port_u16);
    named.unwrap_or(if url.starts_with("https:") { 443 } else { 80 })
}

pub(crate) fn dialog(app: &App) {
    let Some(waiting) = &app.get::<Links>().install else { return };
    let (title, line) = match waiting.stage {
        None => (
            t!(app, "Install relay client?"),
            t!(
                app,
                "T3 Code needs the relay client to make this environment available through T3 Connect."
            ),
        ),
        Some(_) => (
            t!(app, "Installing relay client"),
            t!(app, "T3 Code is preparing this environment for secure access through T3 Connect."),
        ),
    };
    Dialog::new(INSTALL, title)
        .description(line)
        .width(440.0)
        .locked(waiting.stage.is_some())
        .on_close(cancel_install)
        .build(app, |dialog| match waiting.stage {
            None => {
                let cancel = Button::new(t!(app, "Cancel"))
                    .key("install-cancel")
                    .ghost()
                    .on_press(cancel_install);
                let go = Button::new(t!(app, "Download and install"))
                    .key("install-go")
                    .primary()
                    .on_press(install);
                dialog.child(about(app, &waiting.version)).action(cancel).action(go)
            }
            Some(stage) => dialog.child(installing(app, stage)),
        });
}

fn about(app: &App, version: &str) -> El {
    let c = &app.colors;
    let title = text(t!(app, "Managed relay client")).font(font::BODY_MEDIUM).color(c.text);
    let line =
        t!(app, "T3 Code will download and install version {version} locally.", version = version);
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(title)
        .child(text(line).font(font::SMALL).color(c.text_muted).wrap());
    let mark = icon(Icon::Download, 16.0).color(c.text_muted);
    settings_card(app)
        .w_full()
        .padding(14.0)
        .child(row().w_full().gap(12.0).items_center().child(mark).child(words))
}

fn installing(app: &App, stage: usize) -> El {
    let c = &app.colors;
    let (_, label) = STAGES[stage];
    let count = t!(app, "{step} of {total}", step = stage + 1, total = STAGES.len());
    let label = t3_prefs::t(app, label, &[]);
    let small = |line: String| text(line).font(font::SMALL).color(c.text_muted);
    let head = row()
        .w_full()
        .justify_between()
        .items_center()
        .child(text(label.clone()).font(font::BODY_MEDIUM).color(c.text))
        .child(small(count));
    let bar = progress(app, label, (stage + 1) as f32 / STAGES.len() as f32);
    let hint = small(t!(app, "Keep T3 Code open while the relay client is installed.")).wrap();
    col().w_full().gap(10.0).child(head).child(bar).child(hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_link_is_made_only_when_the_tunnel_changes() {
        let wish = |tunnel, publish| LinkWish { tunnel, publish, hold_webhooks: None };
        let linked =
            LinkState { linked: true, managed_tunnel_active: Some(true), ..LinkState::default() };
        let tunnel = Some(ProviderKind::CloudflareTunnel);
        assert!(replaces_link(&LinkState::default(), None, wish(false, true)));
        assert!(!replaces_link(&LinkState::default(), None, wish(false, false)));
        assert!(!replaces_link(&linked, tunnel, wish(true, true)));
        assert!(replaces_link(&linked, tunnel, wish(false, true)));
        // Left over from before the account switched it to activity only.
        assert!(replaces_link(&linked, Some(ProviderKind::Manual), wish(true, true)));
        let revoked = LinkState { link_revoked: Some(true), ..linked };
        assert!(replaces_link(&revoked, tunnel, wish(true, true)));
    }

    #[test]
    fn permissions_win_over_the_older_scopes() {
        let old = json!({ "scopes": ["relay:write"] });
        let new = json!({ "scopes": ["relay:write"], "permissions": ["relay:configure"] });
        assert!(granted(&old).contains("relay:write"));
        assert_eq!(granted(&new), HashSet::from(["relay:configure".to_owned()]));
    }

    #[test]
    fn the_port_is_the_one_in_the_address() {
        let ports = ["http://127.0.0.1:3780", "http://a.b", "https://a.b"].map(port);
        assert_eq!(ports, [3780, 80, 443]);
    }
}
