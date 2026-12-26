//! Environments this device reaches through T3 Connect, kept connected until they are removed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rune::Tx;
use serde::{Deserialize, Serialize};
use t3_core::{App, Environment, EnvironmentId, intent};
use t3_prefs::{t, ui_state};
use t3_ui::{Toast, after, toast};
use ureq::RequestBuilder;

use crate::access::{Access, Route};
use crate::account::{AccountChanged, account, client, work};
use crate::environments::failed;
use crate::failure::{Failure, Kind};
use crate::relay::Client;

const SAVED: &str = "cloud.environments";
const LONGEST_WAIT: u64 = 60;
/// Someone is walking to the other machine to approve this one.
const APPROVAL_WAIT: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Connecting,
    /// Someone must approve this device on the environment first.
    WaitingForApproval(Failure),
    Connected,
    /// Lost, or not answering. It is tried again by itself.
    Reconnecting(Failure),
    /// Trying again by itself would not help.
    Failed(Failure),
}

struct Connection {
    label: String,
    phase: Phase,
    access: Option<Access>,
    tries: u32,
    /// Names one attempt, so news about an earlier socket is ignored.
    serial: u64,
    closed: bool,
    /// Tell the person when it does not work. Only for the first attempt they asked for.
    loud: bool,
}

#[derive(Default)]
struct Connections {
    by_id: HashMap<String, Connection>,
    serial: u64,
}

#[derive(Serialize, Deserialize)]
struct SavedList {
    account: String,
    environments: Vec<Saved>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    id: String,
    label: String,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Connections::default());
    app.on::<AccountChanged>(|app, tx, _| {
        let mut ids: HashSet<_> = app.get::<Connections>().by_id.keys().cloned().collect();
        let signed_out = account(app).is_none();
        if signed_out && let Some(list) = ui_state::get::<SavedList>(app, SAVED) {
            ids.extend(list.environments.into_iter().map(|saved| saved.id));
            ui_state::remove(app, SAVED);
        }
        for id in ids {
            close(app, tx, &id);
            if signed_out {
                t3_store::forget_environment(app, tx, &id.into());
            }
        }
        for saved in saved(app) {
            start(app, saved.id, saved.label, false);
        }
    });
}

fn state(app: &mut App) -> &mut Connections {
    app.get_mut::<Connections>()
}

/// Only the ones of whoever is signed in.
fn saved(app: &App) -> Vec<Saved> {
    let Some(list) = ui_state::get::<SavedList>(app, SAVED) else { return Vec::new() };
    let mine = account(app).is_some_and(|account| account.id == list.account);
    if mine { list.environments } else { Vec::new() }
}

fn save(app: &mut App, environments: Vec<Saved>) {
    if let Some(account) = account(app).map(|account| account.id.clone()) {
        ui_state::set(app, SAVED, &SavedList { account, environments });
    }
}

/// How the connection to an environment through T3 Connect is doing. `None` when there is none.
pub fn phase<'a>(app: &'a App, environment: &str) -> Option<&'a Phase> {
    app.try_get::<Connections>()?.by_id.get(environment).map(|connection| &connection.phase)
}

/// Every environment reached through T3 Connect, as id, name and state.
pub fn connections(app: &App) -> Vec<(&str, &str, &Phase)> {
    let by_id = app.try_get::<Connections>().map(|state| &state.by_id);
    let mut all: Vec<_> = by_id
        .into_iter()
        .flatten()
        .map(|(id, it)| (id.as_str(), it.label.as_str(), &it.phase))
        .collect();
    all.sort_by_key(|(id, label, _)| (label.to_lowercase(), *id));
    all
}

/// Connects to an environment of the account now and after every restart.
pub fn connect(app: &mut App, tx: &mut Tx, environment: &str, label: &str) {
    if app.environments.contains_key(environment) || phase(app, environment).is_some() {
        return;
    }
    let mut all = saved(app);
    all.retain(|saved| saved.id != environment);
    all.push(Saved { id: environment.into(), label: label.into() });
    save(app, all);
    start(app, environment.into(), label.into(), true);
    tx.animated();
}

/// Tries again now, without waiting for the next automatic attempt.
pub fn reconnect(app: &mut App, _: &mut Tx, environment: &str) {
    if let Some(connection) = state(app).by_id.get_mut(environment)
        && !matches!(connection.phase, Phase::Connected | Phase::Connecting)
    {
        connection.phase = Phase::Connecting;
        connection.tries = 0;
        attempt(app, environment.to_owned());
    }
}

/// Disconnects and stops reconnecting. The environment stays on the account.
pub fn remove_connection(app: &mut App, tx: &mut Tx, environment: &str) {
    let mut all = saved(app);
    all.retain(|saved| saved.id != environment);
    save(app, all);
    close(app, tx, environment);
    t3_store::forget_environment(app, tx, &environment.into());
    tx.animated();
}

fn close(app: &mut App, tx: &mut Tx, id: &str) {
    let connection = state(app).by_id.remove(id);
    if connection.is_some_and(|it| it.phase == Phase::Connected) {
        drop_socket(app, tx, id);
    }
}

fn drop_socket(app: &mut App, tx: &mut Tx, id: &str) {
    if let Some((id, _)) = app.environments.remove_entry(id) {
        app.emit(tx, intent::Disconnected(id));
    }
}

fn start(app: &mut App, id: String, label: String, loud: bool) {
    let connection = Connection {
        label,
        phase: Phase::Connecting,
        access: None,
        tries: 0,
        serial: 0,
        closed: false,
        loud,
    };
    state(app).by_id.insert(id.clone(), connection);
    attempt(app, id);
}

fn attempt(app: &mut App, id: String) {
    let state = state(app);
    state.serial += 1;
    let serial = state.serial;
    let Some(connection) = state.by_id.get_mut(&id) else { return };
    connection.serial = serial;
    connection.closed = false;
    let access = connection.access.take().filter(Access::is_usable);
    let Some(handle) = app.handle.clone() else { return };
    let (environment, watched) = (id.clone(), id.clone());
    let run = move |client: &Arc<Client>| {
        let on_close = move |_why: String| {
            handle.update(move |app: &mut App, tx: &mut Tx| lost(app, tx, &watched, serial));
        };
        dial(client, &environment, access, on_close)
    };
    work(app, run, move |app, tx, result| settle(app, tx, id, serial, result));
}

fn dial(
    client: &Client,
    environment: &str,
    access: Option<Access>,
    on_close: impl FnOnce(String) + Send + Clone + 'static,
) -> Result<(Access, t3_rpc::Client), Failure> {
    if let Some(access) = access {
        match client.open(&access, on_close.clone()) {
            Ok(socket) => return Ok((access, socket)),
            // The environment dropped the sign-in, so ask the relay for another.
            Err(failure) if matches!(failure.kind, Kind::Refused(_)) => {}
            Err(failure) => return Err(failure),
        }
    }
    let access = client.access(environment)?;
    let socket = client.open(&access, on_close)?;
    Ok((access, socket))
}

fn settle(
    app: &mut App,
    tx: &mut Tx,
    id: String,
    serial: u64,
    result: Result<(Access, t3_rpc::Client), Failure>,
) {
    let taken = app.environments.contains_key(id.as_str());
    let Some(connection) = state(app).by_id.get_mut(&id).filter(|it| it.serial == serial) else {
        return;
    };
    tx.animated();
    match result {
        Ok((access, client)) => {
            connection.label.clone_from(&access.label);
            connection.access = Some(access.clone());
            connection.loud = false;
            if connection.closed {
                let failure =
                    Failure::new(Kind::Unreachable, "The connection dropped before this finished.");
                return retry(app, id, failure);
            }
            connection.tries = 0;
            connection.phase = Phase::Connected;
            if taken {
                // Something else connected the same machine meanwhile, and it owns the entry.
                state(app).by_id.remove(&id);
                return;
            }
            let key: EnvironmentId = id.into();
            app.environments.insert(
                key.clone(),
                Environment {
                    label: access.label,
                    http_base: access.http_base,
                    access_token: access.token,
                    client,
                },
            );
            app.emit(tx, intent::Connected(key));
        }
        Err(failure) => {
            let loud = std::mem::take(&mut connection.loud);
            if loud && failure.kind != Kind::ApprovalPending {
                failed(app, tx, t!(app, "Could not connect environment"), &failure);
            }
            retry(app, id, failure);
        }
    }
}

fn retry(app: &mut App, id: String, failure: Failure) {
    let Some(connection) = state(app).by_id.get_mut(&id) else { return };
    let wait = match failure.kind {
        Kind::ApprovalPending => APPROVAL_WAIT,
        _ => Duration::from_secs((1 << connection.tries.min(6)).min(LONGEST_WAIT)),
    };
    connection.tries += 1;
    if is_final(&failure) {
        connection.phase = Phase::Failed(failure);
        return;
    }
    connection.phase = match failure.kind {
        Kind::ApprovalPending => Phase::WaitingForApproval(failure),
        _ => Phase::Reconnecting(failure),
    };
    let serial = connection.serial;
    after(app, wait, move |app, _| {
        let waiting = state(app).by_id.get(&id).is_some_and(|it| {
            it.serial == serial && !matches!(it.phase, Phase::Connecting | Phase::Connected)
        });
        if waiting {
            attempt(app, id);
        }
    });
}

/// Whether only a person can change the outcome.
fn is_final(failure: &Failure) -> bool {
    match &failure.kind {
        Kind::Blocked | Kind::SignedOut => true,
        Kind::Refused(code) => matches!(
            code.as_str(),
            "not_authorized"
                | "invalid_dpop"
                | "environment_link_not_found"
                | "endpoint_provider_not_managed"
        ),
        _ => false,
    }
}

fn lost(app: &mut App, tx: &mut Tx, id: &str, serial: u64) {
    let Some(connection) = state(app).by_id.get_mut(id).filter(|it| it.serial == serial) else {
        return;
    };
    connection.closed = true;
    if connection.phase == Phase::Connected {
        drop_socket(app, tx, id);
        retry(
            app,
            id.to_owned(),
            Failure::new(Kind::Unreachable, "The connection to the environment was lost."),
        );
        tx.animated();
    }
}

/// Says that a connection the person asked for has started.
pub(crate) fn announce(app: &mut App, tx: &mut Tx, label: &str) {
    let line = t!(app, "Connecting to {environment} through T3 Connect.", environment = label);
    toast(app, tx, Toast::success(t!(app, "Environment added")).description(line));
}

/// How to send HTTP requests to a connected environment.
pub(crate) fn route(app: &App, environment: &str) -> Option<Route> {
    let bound = phase(app, environment) == Some(&Phase::Connected);
    let found = app.environments.get(environment)?;
    Some(Route { http_base: found.http_base.clone(), token: found.access_token.clone(), bound })
}

/// The headers that sign a request to an environment. One reached through T3 Connect refuses a
/// bearer token: each request needs its own proof, made for this `method` and `url`.
pub fn request_headers(
    app: &App,
    environment: &str,
    method: &str,
    url: &str,
) -> Vec<(&'static str, String)> {
    signer(app, environment).map_or_else(Vec::new, |signer| signer.headers(method, url))
}

/// [`request_headers`] for the requests to one environment that are made on another thread.
#[derive(Clone)]
pub struct Signer {
    token: String,
    /// Set when the token only works with a proof from this device's key.
    client: Option<Arc<Client>>,
}

pub fn signer(app: &App, environment: &str) -> Option<Signer> {
    let route = route(app, environment)?;
    let client = if route.bound { client(app) } else { None };
    Some(Signer { token: route.token, client })
}

impl Signer {
    /// For a server that takes the token alone.
    pub fn bearer(token: &str) -> Self {
        Self { token: token.into(), client: None }
    }

    /// Good for one request: the environment refuses a proof it has already seen.
    pub fn headers(&self, method: &str, url: &str) -> Vec<(&'static str, String)> {
        let Some(client) = &self.client else {
            return vec![("authorization", format!("Bearer {}", self.token))];
        };
        client.bound_headers(method, url, &self.token).map_or_else(|_| Vec::new(), Vec::from)
    }

    /// Adds [`Signer::headers`] to a request that is about to be sent.
    pub fn sign<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        let method = request.method_ref().map(ToString::to_string).unwrap_or_default();
        let url = request.uri_ref().map(ToString::to_string).unwrap_or_default();
        let headers = self.headers(&method, &url).into_iter();
        headers.fold(request, |request, (name, value)| request.header(name, value))
    }
}

impl std::fmt::Debug for Signer {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Signer")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use rune::credentials::Credentials;
    use serde_json::{Value, json};

    use super::{Signer, is_final};
    use crate::access::environment_refusal;
    use crate::config::Config;
    use crate::failure::{Failure, from_relay};
    use crate::relay::Client;
    use crate::vault::Vault;

    #[test]
    fn signing_out_forgets_cached_threads_before_the_machine_reconnects() {
        let dir = std::env::temp_dir().join(&*t3_store::new_id());
        let mut app = t3_core::App::default();
        t3_store::register(&mut app);
        t3_prefs::register_in(&mut app, &dir);
        super::register(&mut app);
        let thread = t3_store::fixtures::fill(&mut app).long;
        let saved = json!({
            "account": "old",
            "environments": [{"id": thread.environment, "label": "remote"}],
        });
        super::ui_state::set(&mut app, super::SAVED, &saved);
        assert!(app.get::<t3_store::Store>().thread(&thread).is_some());
        app.emit(&mut rune::Tx::default(), super::AccountChanged { fresh: false });
        let store = app.get::<t3_store::Store>();
        assert!(store.shell(&thread.environment).is_none());
        assert!(store.detail(&thread).is_none());
        assert!(super::ui_state::get::<Value>(&app, super::SAVED).is_none());
        t3_prefs::flush(&app);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_bound_request_proves_its_own_method_and_address() {
        let vault = Vault::new(Credentials::memory(), "test");
        let client = Arc::new(Client::new(Config::from_env().unwrap(), vault));
        let signer = Signer { token: "secret".into(), client: Some(client) };
        let request = signer.sign(ureq::post("https://a.b:8443/api/x?y=1"));
        let headers = request.headers_ref().unwrap();
        assert_eq!(headers["authorization"], "DPoP secret");
        let claims = headers["dpop"].to_str().unwrap().split('.').nth(1).unwrap();
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(claims).unwrap()).unwrap();
        assert_eq!(
            (&claims["htm"], &claims["htu"]),
            (&json!("POST"), &json!("https://a.b:8443/api/x"))
        );

        let plain = Signer { token: "secret".into(), client: None };
        let request = plain.sign(ureq::get("https://a.b/api/x"));
        assert_eq!(request.headers_ref().unwrap()["authorization"], "Bearer secret");
    }

    #[test]
    fn only_outcomes_that_can_change_are_tried_again() {
        let relay = |reason| {
            from_relay(
                403,
                &json!({
                    "_tag": "RelayEnvironmentConnectNotAuthorizedError",
                    "reason": reason,
                }),
            )
        };
        assert!(is_final(&relay("environment_link_not_found")));
        assert!(!is_final(&relay("managed_endpoint_allocation_not_ready")));
        assert!(!is_final(&Failure::timed_out()));
        assert!(!is_final(&from_relay(502, &json!(null))));
        let pending = json!({ "_tag": "EnvironmentConnectApprovalPendingError" });
        assert!(!is_final(&environment_refusal(403, &pending)));
    }
}
