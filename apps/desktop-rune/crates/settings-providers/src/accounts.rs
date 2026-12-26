//! Installing and signing in: what the server says about each followed instance, and the calls that
//! change it.

use std::collections::{HashMap, HashSet};

use rune::{TextEdit, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::t;

use crate::instances::Target;

/// `ProviderAuthState` in `packages/contracts/src/providerSetup.ts`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Auth {
    pub phase: String,
    pub flow_id: Option<String>,
    pub authorization_url: Option<String>,
    pub message: Option<String>,
    pub methods: Option<Vec<Method>>,
    pub interaction: Option<Interaction>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Method {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub account_email: Option<String>,
    pub can_remove: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Interaction {
    Browser {
        id: String,
        url: String,
        #[serde(default)]
        requires_consent: bool,
        #[serde(default)]
        accepts_callback: bool,
    },
    DeviceCode {
        id: String,
        url: String,
        user_code: String,
    },
    Terminal {
        id: String,
        output: String,
    },
    Credentials {
        id: String,
        fields: Vec<Credential>,
    },
    /// The computer has no keychain, so the sign-in could only be kept in a plain file.
    PlaintextStorage {
        id: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Credential {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub secret: bool,
}

impl Interaction {
    fn id(&self) -> Option<&str> {
        match self {
            Self::Browser { id, .. }
            | Self::DeviceCode { id, .. }
            | Self::Terminal { id, .. }
            | Self::Credentials { id, .. }
            | Self::PlaintextStorage { id } => Some(id),
            Self::Unknown => None,
        }
    }
}

impl Auth {
    pub fn is_active(&self) -> bool {
        ["starting", "waiting", "verifying"].contains(&self.phase.as_str())
    }

    /// The page to sign in on.
    pub fn url(&self) -> Option<&str> {
        match &self.interaction {
            Some(Interaction::Browser { url, .. } | Interaction::DeviceCode { url, .. }) => {
                Some(url)
            }
            Some(Interaction::Unknown | Interaction::PlaintextStorage { .. }) => None,
            _ => self.authorization_url.as_deref(),
        }
    }

    /// The browser may end on a page whose address has to be pasted back.
    pub fn takes_callback(&self) -> bool {
        self.url().is_some()
            && match &self.interaction {
                Some(Interaction::Browser { accepts_callback, .. }) => *accepts_callback,
                other => other.is_none(),
            }
    }

    fn needs_consent(&self) -> bool {
        matches!(self.interaction, Some(Interaction::Browser { requires_consent: true, .. }))
    }
}

/// `ProviderInstallState` in `packages/contracts/src/providerSetup.ts`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Install {
    pub operation_id: Option<String>,
    pub phase: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub version: Option<String>,
    pub installed_version: Option<String>,
    pub executable_path: Option<String>,
    pub source: Option<String>,
    pub can_remove: bool,
    pub message: Option<String>,
}

impl Install {
    pub fn is_active(&self) -> bool {
        ["downloading", "extracting", "verifying"].contains(&self.phase.as_str())
    }

    pub fn has_update(&self) -> bool {
        self.installed_version.is_some()
            && self.version.is_some()
            && self.version != self.installed_version
    }

    pub fn fraction(&self) -> Option<f32> {
        let total = self.total_bytes.filter(|total| *total > 0 && self.phase == "downloading")?;
        Some((self.downloaded_bytes as f64 / total as f64) as f32)
    }
}

#[derive(Default)]
pub struct Account {
    pub auth: Option<Auth>,
    pub install: Option<Install>,
    /// The server stopped telling us how setup is going.
    pub lost: bool,
    /// Why the last button press did not work.
    pub error: Option<String>,
    /// A call is on its way.
    pub pending: bool,
    pub method: String,
    pub callback: TextEdit,
    pub credentials: HashMap<String, TextEdit>,
    pub terminal: TextEdit,
    /// Sign in with this method once the running install is done.
    then_sign_in: Option<(String, String)>,
    /// Open the sign-in page of this flow as soon as it has one.
    opening: Option<String>,
    subscriptions: Vec<Subscription>,
}

#[derive(Default)]
pub struct Accounts(HashMap<Target, Account>);

pub fn account<'a>(app: &'a App, target: &Target) -> Option<&'a Account> {
    app.get::<Accounts>().0.get(target)
}

pub fn account_mut<'a>(app: &'a mut App, target: &Target) -> &'a mut Account {
    app.get_mut::<Accounts>().0.entry(target.clone()).or_default()
}

/// Follows exactly these instances. The flag says whether the instance can be installed too.
pub fn follow(app: &mut App, wanted: &[(Target, bool)]) {
    let keep: HashSet<&Target> = wanted.iter().map(|(target, _)| target).collect();
    app.get_mut::<Accounts>().0.retain(|target, _| keep.contains(target));
    for (target, installs) in wanted {
        if account(app, target).is_some_and(|account| !account.subscriptions.is_empty()) {
            continue;
        }
        let mut subscriptions = Vec::new();
        subscriptions.extend(subscribe(app, target, "provider.auth.subscribe", on_auth));
        if *installs {
            subscriptions.extend(subscribe(app, target, "provider.install.subscribe", on_install));
        }
        let account = account_mut(app, target);
        account.lost = false;
        account.subscriptions = subscriptions;
    }
}

pub fn forget(app: &mut App, env: &EnvironmentId) {
    app.get_mut::<Accounts>().0.retain(|target, _| target.env != *env);
}

fn subscribe(
    app: &App,
    target: &Target,
    method: &'static str,
    hear: fn(&mut App, &mut Tx, &Target, Value),
) -> Option<Subscription> {
    let to = target.clone();
    app.subscribe(
        &target.env,
        method,
        json!({ "instanceId": *target.id }),
        move |app, tx, event| {
            if account(app, &to).is_none() {
                return;
            }
            match event {
                StreamEvent::Values(values) => {
                    for value in values {
                        hear(app, tx, &to, value);
                    }
                }
                StreamEvent::End(Err(error)) if !matches!(error, RpcError::Interrupted) => {
                    let account = account_mut(app, &to);
                    account.lost = true;
                    account.subscriptions.clear();
                }
                StreamEvent::End(_) => {}
            }
        },
    )
}

fn on_auth(app: &mut App, tx: &mut Tx, target: &Target, value: Value) {
    let Ok(auth) = serde_json::from_value::<Auth>(value) else {
        let error = t!(app, "Could not read the sign-in request. Update T3 Code and try again.");
        let account = account_mut(app, target);
        account.auth = None;
        account.error = Some(error);
        return;
    };
    let account = account_mut(app, target);
    let finished = auth.phase == "succeeded"
        && account.auth.as_ref().is_some_and(|before| before.phase != "succeeded");
    if account.auth.as_ref().is_some_and(|before| before.flow_id != auth.flow_id) {
        account.callback = TextEdit::default();
        account.credentials.clear();
        account.terminal = TextEdit::default();
    }
    if !auth.is_active() && account.opening == auth.flow_id {
        account.opening = None;
    }
    let page = auth.url().map(str::to_owned).filter(|_| {
        auth.phase == "waiting" && account.opening.is_some() && account.opening == auth.flow_id
    });
    account.auth = Some(auth);
    if let Some(page) = page {
        account.opening = None;
        open_page(app, tx, target, &page);
    }
    if finished {
        let payload = json!({ "instanceId": *target.id });
        app.call(&target.env, "server.refreshProviders", payload, |_, _, _| {});
    }
}

fn on_install(app: &mut App, tx: &mut Tx, target: &Target, value: Value) {
    let Ok(install) = serde_json::from_value::<Install>(value) else { return };
    let account = account_mut(app, target);
    let settled = account
        .then_sign_in
        .take_if(|(operation, _)| {
            !install.is_active() && install.operation_id.as_deref() == Some(operation)
        })
        .filter(|_| install.phase == "succeeded" && install.installed_version.is_some());
    account.install = Some(install);
    if let Some((_, method)) = settled {
        sign_in(app, tx, target, Some(&method), true);
    }
}

/// Calls the server for one instance, showing a failure beside its buttons.
fn call(
    app: &mut App,
    target: &Target,
    method: &'static str,
    mut payload: Value,
    then: impl FnOnce(&mut App, &mut Tx, &Target, Value) + Send + 'static,
) {
    let account = account_mut(app, target);
    if account.pending {
        return;
    }
    account.pending = true;
    account.error = None;
    payload["instanceId"] = (*target.id).into();
    let to = target.clone();
    app.call(&target.env, method, payload, move |app, tx, reply| {
        let Some(account) = app.get_mut::<Accounts>().0.get_mut(&to) else { return };
        account.pending = false;
        match reply {
            Ok(value) => then(app, tx, &to, value),
            Err(RpcError::Interrupted) => {}
            Err(error) => {
                let why = error.to_string();
                let why = if why.is_empty() {
                    t!(app, "Provider sign-in failed. Try again.")
                } else {
                    why
                };
                account_mut(app, &to).error = Some(why);
            }
        }
    });
}

fn done(_: &mut App, _: &mut Tx, _: &Target, _: Value) {}

/// `open` shows the sign-in page as soon as there is one.
pub fn sign_in(app: &mut App, _: &mut Tx, target: &Target, method: Option<&str>, open: bool) {
    // A server on this machine can take the browser's answer itself.
    let mode = if is_local(app, &target.env) { "server" } else { "client" };
    let mut payload = json!({ "callbackMode": mode });
    if let Some(method) = method {
        payload["methodId"] = method.into();
    }
    call(app, target, "provider.auth.start", payload, move |app, tx, target, state| {
        let account = account_mut(app, target);
        let flow = state["flowId"].as_str();
        // The subscription can deliver the first question before the start call returns.
        if state["phase"] == "starting"
            && let Some(current) = account.auth.as_ref().filter(|auth| {
                flow.is_some() && auth.flow_id.as_deref() == flow && auth.interaction.is_some()
            })
        {
            if open && let Some(url) = current.url().map(str::to_owned) {
                open_page(app, tx, target, &url);
            }
            return;
        }
        if open {
            account.opening = flow.map(str::to_owned);
        }
        on_auth(app, tx, target, state);
    });
}

fn is_local(app: &App, env: &str) -> bool {
    let base = app.environments.get(env).map_or("", |environment| &environment.http_base);
    let host = base.split("://").nth(1).unwrap_or_default();
    ["127.0.0.1", "localhost", "[::1]"].iter().any(|local| host.starts_with(local))
}

pub fn cancel_sign_in(app: &mut App, target: &Target) {
    let account = account_mut(app, target);
    account.opening = None;
    if let Some(flow) = account.auth.as_ref().and_then(|auth| auth.flow_id.clone()) {
        call(app, target, "provider.auth.cancel", json!({ "flowId": flow }), done);
    }
}

pub fn sign_out(app: &mut App, target: &Target) {
    call(app, target, "provider.auth.logout", json!({}), |app, tx, target, _| {
        if let Some(row) = crate::instances::row(app, target) {
            let title = t!(app, "Signed out of {provider}", provider = row.label(None));
            t3_ui::toast(app, tx, t3_ui::Toast::success(title));
        }
        let payload = json!({ "instanceId": *target.id });
        app.call(&target.env, "server.refreshProviders", payload, |_, _, _| {});
    });
}

pub fn remove_method(app: &mut App, target: &Target, method: &str) {
    call(app, target, "provider.auth.removeMethod", json!({ "methodId": method }), done);
}

pub fn install(app: &mut App, target: &Target) {
    call(app, target, "provider.install.start", json!({}), |app, tx, target, state| {
        on_install(app, tx, target, state);
    });
}

/// Installs, then signs in when that worked.
pub fn install_and_sign_in(app: &mut App, target: &Target, method: &str) {
    let method = method.to_owned();
    call(app, target, "provider.install.start", json!({}), move |app, tx, target, state| {
        let operation = state["operationId"].as_str().unwrap_or_default().to_owned();
        account_mut(app, target).then_sign_in = Some((operation, method));
        on_install(app, tx, target, state);
    });
}

pub fn cancel_install(app: &mut App, target: &Target) {
    let account = account_mut(app, target);
    account.then_sign_in = None;
    if let Some(operation) = account.install.as_ref().and_then(|state| state.operation_id.clone()) {
        call(app, target, "provider.install.cancel", json!({ "operationId": operation }), done);
    }
}

pub fn remove_install(app: &mut App, target: &Target) {
    call(app, target, "provider.install.remove", json!({}), done);
}

/// Answers what the running sign-in asks for.
pub fn respond(
    app: &mut App,
    target: &Target,
    response: Value,
    then: impl FnOnce(&mut App, &mut Tx, &Target, Value) + Send + 'static,
) {
    let auth = account(app, target).and_then(|account| account.auth.as_ref());
    let Some((flow, interaction)) = auth.and_then(|auth| {
        Some((auth.flow_id.clone()?, auth.interaction.as_ref()?.id()?.to_owned()))
    }) else {
        return;
    };
    let payload = json!({ "flowId": flow, "interactionId": interaction, "response": response });
    call(app, target, "provider.auth.respond", payload, then);
}

pub fn send_credentials(app: &mut App, target: &Target) {
    let values: HashMap<String, String> = account_mut(app, target)
        .credentials
        .iter()
        .map(|(name, edit)| (name.clone(), edit.text.clone()))
        .collect();
    let response = json!({ "type": "credentials", "values": values });
    respond(app, target, response, |app, _, target, _| {
        account_mut(app, target).credentials.clear();
    });
}

pub fn allow_plaintext(app: &mut App, target: &Target, allow: bool) {
    respond(app, target, json!({ "type": "plaintextStorage", "allow": allow }), done);
}

/// Sends the typed line to the sign-in terminal, or a bare key such as an arrow.
pub fn send_to_terminal(app: &mut App, target: &Target, key: Option<&'static str>) {
    let data = match key {
        Some(key) => key.to_owned(),
        None => {
            let line = std::mem::take(&mut account_mut(app, target).terminal);
            format!("{}\r", line.text)
        }
    };
    respond(app, target, json!({ "type": "terminal", "data": data }), done);
}

pub fn send_callback(app: &mut App, target: &Target) {
    let account = account_mut(app, target);
    let url = account.callback.text.trim().to_owned();
    let Some(flow) = account.auth.as_ref().and_then(|auth| auth.flow_id.clone()) else { return };
    if url.is_empty() {
        return;
    }
    let payload = json!({ "flowId": flow, "callbackUrl": url });
    call(app, target, "provider.auth.complete", payload, |app, _, target, _| {
        account_mut(app, target).callback = TextEdit::default();
    });
}

/// Opens the sign-in page, first telling the provider that the person agreed to it.
pub fn open_browser(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(auth) = account(app, target).and_then(|account| account.auth.clone()) else { return };
    let Some(url) = auth.url().map(str::to_owned) else { return };
    if auth.needs_consent() {
        let response = json!({ "type": "browser", "action": "accept" });
        respond(app, target, response, move |app, tx, target, _| open_page(app, tx, target, &url));
    } else {
        open_page(app, tx, target, &url);
    }
}

pub fn copy_link(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(auth) = account(app, target).and_then(|account| account.auth.clone()) else { return };
    let Some(url) = auth.url() else { return };
    t3_ui::copy_marked(app, tx, &target.key("copy-link"), url);
    if auth.needs_consent() {
        respond(app, target, json!({ "type": "browser", "action": "accept" }), done);
    }
}

fn open_page(app: &mut App, tx: &mut Tx, target: &Target, url: &str) {
    let is_web = url.starts_with("https://") || url.starts_with("http://");
    let error = if !is_web {
        Some("This sign-in link is not a web address, so it was not opened.")
    } else if tx.open_url(url).is_err() {
        Some("Could not open the sign-in page. Copy the link and open it in your browser.")
    } else {
        None
    };
    let error = error.map(|error| t!(app, error));
    account_mut(app, target).error = error;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_reads_from_the_wire() {
        let auth: Auth = serde_json::from_value(json!({
            "instanceId": "claudeAgent", "phase": "waiting", "flowId": "f", "expiresAt": null,
            "authorizationUrl": null, "message": null,
            "interaction": {
                "type": "browser", "id": "i", "url": "https://x.test", "requiresConsent": true,
                "acceptsCallback": true
            }
        }))
        .unwrap();
        assert!(auth.is_active() && auth.takes_callback() && auth.needs_consent());
        assert_eq!(auth.url(), Some("https://x.test"));

        let code: Auth = serde_json::from_value(json!({
            "phase": "waiting", "authorizationUrl": "https://other.test",
            "interaction": { "type": "deviceCode", "id": "i", "url": "https://y.test", "userCode": "AB" }
        }))
        .unwrap();
        assert_eq!(code.url(), Some("https://y.test"));
        assert!(!code.takes_callback());
    }

    #[test]
    fn a_storage_question_or_unknown_step_replaces_the_browser() {
        let question = |kind: &str| {
            serde_json::from_value::<Auth>(json!({
                "phase": "waiting", "flowId": "f", "authorizationUrl": "https://example.test",
                "interaction": { "id": "q", "type": kind }
            }))
            .unwrap()
        };
        let storage = question("plaintextStorage");
        assert_eq!(storage.url(), None);
        assert!(
            matches!(storage.interaction, Some(Interaction::PlaintextStorage { id }) if id == "q")
        );
        let future = question("passkey");
        assert!(future.is_active() && future.url().is_none());
        assert!(matches!(future.interaction, Some(Interaction::Unknown)));
    }

    #[test]
    fn progress_needs_a_known_size() {
        let install = |total| Install {
            phase: "downloading".into(),
            downloaded_bytes: 5,
            total_bytes: total,
            ..Install::default()
        };
        assert_eq!(install(Some(10)).fraction(), Some(0.5));
        assert_eq!(install(None).fraction(), None);
        assert_eq!(install(Some(0)).fraction(), None);
    }
}
