//! The T3 Connect relay: what the account has linked, and how this device reaches it.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_prefs::now_ms;

use crate::clerk::Clerk;
use crate::config::Config;
use crate::dpop::Key;
use crate::failure::{Failure, Kind, from_relay};
use crate::http::{Body, Http, encode, text};
use crate::vault::Vault;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Making a tunnel takes the relay a while.
const LINK_TIMEOUT: Duration = Duration::from_secs(60);
/// A token this close to its end may not survive the trip.
const TOKEN_SLACK: Duration = Duration::from_secs(20);

/// Everything the account can do over the network. Every call blocks, so none may run on the UI
/// thread.
pub struct Client {
    pub config: Config,
    pub clerk: Clerk,
    pub http: Http,
    session: Mutex<Option<String>>,
    bearer: Mutex<Option<Expiring>>,
    bound: Mutex<Option<Expiring>>,
    key: Mutex<Option<std::sync::Arc<Key>>>,
    minting_bearer: Mutex<()>,
    minting_bound: Mutex<()>,
}

struct Expiring {
    token: String,
    until: Instant,
}

impl Expiring {
    fn usable(slot: &Mutex<Option<Self>>) -> Option<String> {
        let now = Instant::now();
        lock(slot).as_ref().filter(|held| held.until > now).map(|held| held.token.clone())
    }
}

fn lock<T>(slot: &Mutex<T>) -> MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum ProviderKind {
    #[serde(rename = "cloudflare_tunnel")]
    CloudflareTunnel,
    #[serde(rename = "t3_relay")]
    Relay,
    #[serde(other, rename = "manual")]
    Manual,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub http_base_url: String,
    pub ws_base_url: String,
    pub provider_kind: ProviderKind,
}

/// An environment registered to the account.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedEnvironment {
    pub environment_id: String,
    pub label: String,
    pub endpoint: Endpoint,
    pub linked_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub device_id: String,
    pub label: String,
    pub platform: String,
    pub ios_major_version: Option<u32>,
    pub app_version: Option<String>,
    pub notifications: Notifications,
    pub live_activities: LiveActivities,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notifications {
    pub enabled: bool,
    pub notify_on_approval: bool,
    pub notify_on_input: bool,
    pub notify_on_completion: bool,
    pub notify_on_failure: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct LiveActivities {
    pub enabled: bool,
}

/// A machine that asks to join the account.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostRequest {
    pub request_id: String,
    pub status: String,
    pub environment_public_key: String,
    pub host_key_thumbprint: String,
    pub reported: Reported,
    pub observed: Option<Observed>,
    pub created_at: String,
    pub expires_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reported {
    pub host_name: String,
    pub platform: String,
    pub arch: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Observed {
    pub country: Option<String>,
    pub city: Option<String>,
    pub as_organization: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Plan {
    Pro,
    Premier,
    #[serde(other)]
    Free,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ChatAccount {
    pub email: Option<String>,
    pub plan: Plan,
}

/// The T3 Chat account that raises the tunnel limit.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatLink {
    pub available: bool,
    pub link: Option<ChatAccount>,
    pub max_tunnels_override: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Online,
    Offline { tunnel_released: bool },
}

pub struct Grant {
    pub http_base: String,
    pub ws_base: String,
    pub credential: String,
}

impl Client {
    pub fn new(config: Config, vault: Vault) -> Self {
        let clerk = Clerk::new(config.clerk.clone(), config.hosted_app.clone(), vault);
        Self {
            config,
            clerk,
            http: Http::new(),
            session: Mutex::default(),
            bearer: Mutex::default(),
            bound: Mutex::default(),
            key: Mutex::default(),
            minting_bearer: Mutex::default(),
            minting_bound: Mutex::default(),
        }
    }

    /// Whose tokens the next requests use. `None` drops the ones held.
    pub fn use_session(&self, session: Option<String>) {
        *lock(&self.session) = session;
        *lock(&self.bearer) = None;
        *lock(&self.bound) = None;
    }

    pub fn key(&self) -> Result<std::sync::Arc<Key>, Failure> {
        let mut held = lock(&self.key);
        if held.is_none() {
            *held = self.clerk.vault().key().map(std::sync::Arc::new);
        }
        held.clone().ok_or_else(|| {
            Failure::new(Kind::Blocked, "Could not load the environment authorization key.")
        })
    }

    pub fn proof(&self, method: &str, url: &str, bound: Option<&str>) -> Result<String, Failure> {
        self.key()?.proof(method, url, bound).ok_or_else(|| {
            Failure::new(Kind::Blocked, "Could not create the environment authorization proof.")
        })
    }

    fn bearer(&self) -> Result<String, Failure> {
        // Requests that start together share one new token.
        let _minting = lock(&self.minting_bearer);
        if let Some(token) = Expiring::usable(&self.bearer) {
            return Ok(token);
        }
        let session = lock(&self.session).clone().ok_or_else(Failure::signed_out)?;
        let token = self.clerk.session_token(&session, &self.config.template)?;
        let life = lifetime(&token, now_ms()).unwrap_or(Duration::from_secs(60));
        let until = Instant::now() + life.saturating_sub(TOKEN_SLACK);
        // The person may have signed out while the token was on its way.
        if lock(&self.session).as_deref() != Some(session.as_str()) {
            return Err(Failure::signed_out());
        }
        *lock(&self.bearer) = Some(Expiring { token: token.clone(), until });
        Ok(token)
    }

    /// Sends with the account's token, once more with a new one when the relay refuses it.
    fn relay(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        let url = format!("{}{path}", self.config.relay);
        let send = || {
            let headers = [("authorization", format!("Bearer {}", self.bearer()?))];
            let body = body.clone().map_or(Body::None, Body::Json);
            let reply = self.http.send(method, &url, &headers, body, timeout)?;
            if reply.is_ok() { Ok(reply.body) } else { Err(from_relay(reply.status, &reply.body)) }
        };
        match send() {
            Err(failure) if failure.is("invalid_bearer") => {
                *lock(&self.bearer) = None;
                send()
            }
            other => other,
        }
    }

    /// A token bound to this device's key, for reaching environments.
    fn bound(&self) -> Result<String, Failure> {
        let _minting = lock(&self.minting_bound);
        if let Some(token) = Expiring::usable(&self.bound) {
            return Ok(token);
        }
        let url = format!("{}/v1/client/dpop-token", self.config.relay);
        let exchange = || {
            let subject = self.bearer()?;
            let headers = [("dpop", self.proof("POST", &url, None)?)];
            let fields = [
                ("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange"),
                ("subject_token", subject.as_str()),
                ("subject_token_type", "urn:ietf:params:oauth:token-type:jwt"),
                ("requested_token_type", "urn:ietf:params:oauth:token-type:access_token"),
                ("resource", self.config.relay.as_str()),
                ("scope", "environment:connect environment:status"),
                ("client_id", "t3-web"),
            ];
            let reply = self.http.send("POST", &url, &headers, Body::Form(&fields), TIMEOUT)?;
            if reply.is_ok() { Ok(reply.body) } else { Err(from_relay(reply.status, &reply.body)) }
        };
        let reply = match exchange() {
            Err(failure) if failure.is("invalid_bearer") => {
                *lock(&self.bearer) = None;
                exchange()?
            }
            other => other?,
        };
        let token = text(&reply, "access_token").ok_or_else(Failure::unreadable)?.to_owned();
        let life = Duration::from_secs(reply["expires_in"].as_u64().unwrap_or(60));
        let until = Instant::now() + life.saturating_sub(TOKEN_SLACK);
        *lock(&self.bound) = Some(Expiring { token: token.clone(), until });
        Ok(token)
    }

    fn relay_bound(&self, path: &str, body: Option<Value>) -> Result<Value, Failure> {
        let url = format!("{}{path}", self.config.relay);
        let send = || {
            let token = self.bound()?;
            let headers = [
                ("dpop", self.proof("POST", &url, Some(&token))?),
                ("authorization", format!("DPoP {token}")),
            ];
            let body = body.clone().map_or(Body::None, Body::Json);
            let reply = self.http.send("POST", &url, &headers, body, TIMEOUT)?;
            if reply.is_ok() { Ok(reply.body) } else { Err(from_relay(reply.status, &reply.body)) }
        };
        match send() {
            Err(failure) if failure.is("invalid_bearer") => {
                *lock(&self.bound) = None;
                send()
            }
            other => other,
        }
    }

    pub fn environments(&self) -> Result<Vec<LinkedEnvironment>, Failure> {
        list(self.relay("GET", "/v1/environments", None, TIMEOUT)?, "environments")
    }

    pub fn devices(&self) -> Result<Vec<Device>, Failure> {
        list(self.relay("GET", "/v2/client/devices", None, TIMEOUT)?, "devices")
    }

    pub fn host_requests(&self) -> Result<Vec<HostRequest>, Failure> {
        list(self.relay("GET", "/v1/client/host-requests", None, TIMEOUT)?, "requests")
    }

    /// `thumbprint` is the key whose code the person compared, so a swapped key is refused.
    pub fn approve_host(&self, request: &str, thumbprint: &str) -> Result<(), Failure> {
        let path = format!("/v1/client/host-requests/{}/approve", encode(request));
        let body = json!({ "hostKeyThumbprint": thumbprint });
        self.relay("POST", &path, Some(body), TIMEOUT).map(drop)
    }

    pub fn reject_host(&self, request: &str) -> Result<(), Failure> {
        let path = format!("/v1/client/host-requests/{}/reject", encode(request));
        self.relay("POST", &path, None, TIMEOUT).map(drop)
    }

    pub fn deregister(&self, environment: &str) -> Result<(), Failure> {
        let path = format!("/v1/client/environment-links/{}", encode(environment));
        self.relay("DELETE", &path, None, LINK_TIMEOUT).map(drop)
    }

    pub fn chat_link(&self) -> Result<ChatLink, Failure> {
        read(self.relay("GET", "/v1/client/t3chat-link", None, TIMEOUT)?)
    }

    /// Where the person confirms the link on t3.chat.
    pub fn start_chat_link(&self) -> Result<String, Failure> {
        let reply = self.relay("POST", "/v1/client/t3chat-link-requests", None, TIMEOUT)?;
        text(&reply, "url").map(str::to_owned).ok_or_else(Failure::unreadable)
    }

    pub fn unlink_chat(&self) -> Result<(), Failure> {
        self.relay("DELETE", "/v1/client/t3chat-link", None, TIMEOUT).map(drop)
    }

    pub fn link_challenge(&self, managed: bool) -> Result<String, Failure> {
        let path = "/v1/client/environment-link-challenges";
        let reply = self.relay("POST", path, Some(link_wishes(managed)), LINK_TIMEOUT)?;
        text(&reply, "challenge").map(str::to_owned).ok_or_else(Failure::unreadable)
    }

    pub fn link(&self, managed: bool, proof: Value) -> Result<Value, Failure> {
        let mut body = link_wishes(managed);
        body["proof"] = proof;
        self.relay("POST", "/v1/client/environment-links", Some(body), LINK_TIMEOUT)
    }

    pub fn reach(&self, environment: &str) -> Result<Reach, Failure> {
        let path = format!("/v1/environments/{}/status", encode(environment));
        let reply = self.relay_bound(&path, None)?;
        Ok(match reply["status"].as_str() {
            Some("online") => Reach::Online,
            _ => Reach::Offline { tunnel_released: reply["offlineReason"] == "tunnel_released" },
        })
    }

    /// A one-time credential for an environment of this account.
    pub fn connect(&self, environment: &str) -> Result<Grant, Failure> {
        let path = format!("/v1/environments/{}/connect", encode(environment));
        let body = json!({ "clientKeyThumbprint": self.key()?.thumbprint });
        let reply = self.relay_bound(&path, Some(body))?;
        if text(&reply, "environmentId") != Some(environment) {
            return Err(Failure::new(
                Kind::Blocked,
                "Relay returned credentials for a different environment.",
            ));
        }
        let endpoint = |key| {
            text(&reply["endpoint"], key)
                .map(|url| url.trim_end_matches('/').to_owned())
                .ok_or_else(Failure::unreadable)
        };
        Ok(Grant {
            http_base: endpoint("httpBaseUrl")?,
            ws_base: endpoint("wsBaseUrl")?,
            credential: text(&reply, "credential").ok_or_else(Failure::unreadable)?.into(),
        })
    }
}

fn link_wishes(managed: bool) -> Value {
    json!({
        "notificationsEnabled": true,
        "liveActivitiesEnabled": true,
        "managedTunnelsEnabled": managed,
    })
}

fn read<T: DeserializeOwned>(value: Value) -> Result<T, Failure> {
    serde_json::from_value(value).map_err(|_| Failure::unreadable())
}

fn list<T: DeserializeOwned>(mut reply: Value, key: &str) -> Result<Vec<T>, Failure> {
    read(reply.get_mut(key).map(Value::take).unwrap_or_default())
}

/// How long a JWT is good for, by its own `exp`.
fn lifetime(jwt: &str, now_ms: i64) -> Option<Duration> {
    let claims = URL_SAFE_NO_PAD.decode(jwt.split('.').nth(1)?).ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    let left = claims["exp"].as_i64()?.checked_mul(1000)?.saturating_sub(now_ms);
    Some(Duration::from_millis(left.max(0).unsigned_abs()))
}
