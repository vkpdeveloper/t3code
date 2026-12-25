//! What a server says about who can reach it: `AuthAccessSnapshot` and the stream that keeps it
//! current, from `packages/contracts/src/auth.ts`.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceType {
    Desktop,
    Mobile,
    Tablet,
    Bot,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Client {
    pub label: Option<String>,
    pub ip_address: Option<String>,
    pub device_type: DeviceType,
    pub os: Option<String>,
    pub browser: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub session_id: String,
    pub subject: String,
    scopes: Vec<String>,
    /// Newer servers put the whole grant here and only the scopes old clients know in `scopes`.
    permissions: Option<Vec<String>>,
    pub method: String,
    pub client: Client,
    #[serde(deserialize_with = "time")]
    pub issued_at: i64,
    #[serde(deserialize_with = "maybe_time")]
    pub last_connected_at: Option<i64>,
    pub connected: bool,
    pub current: bool,
    pub proof_key_thumbprint: Option<String>,
}

impl Session {
    pub fn scopes(&self) -> &[String] {
        self.permissions.as_ref().unwrap_or(&self.scopes)
    }

    pub fn is_live(&self) -> bool {
        self.current || self.connected
    }

    /// Signed in through the T3 Connect account rather than with a pairing link.
    pub fn uses_connect(&self) -> bool {
        self.subject == "cloud-connect"
    }

    pub fn name(&self) -> String {
        let Client { label, os, browser, .. } = &self.client;
        label.clone().unwrap_or_else(|| {
            let parts: Vec<&str> =
                [os, browser].into_iter().flatten().map(String::as_str).collect();
            if parts.is_empty() { self.subject.clone() } else { parts.join(" · ") }
        })
    }

    /// When it was last here, with a session that is still here above any time.
    pub fn recency(&self) -> i64 {
        if self.is_live() { i64::MAX } else { self.last_connected_at.unwrap_or(i64::MIN) }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRequest {
    pub verification_code: String,
    pub client: Option<Client>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingLink {
    pub id: String,
    scopes: Vec<String>,
    permissions: Option<Vec<String>>,
    pub label: Option<String>,
    #[serde(deserialize_with = "time")]
    pub created_at: i64,
    #[serde(deserialize_with = "time")]
    pub expires_at: i64,
    /// Set while a T3 Connect device waits for approval; the link is then not one to share.
    pub connect_device_request: Option<DeviceRequest>,
}

impl PairingLink {
    pub fn scopes(&self) -> &[String] {
        self.permissions.as_ref().unwrap_or(&self.scopes)
    }
}

/// A T3 Connect device the server lets in without asking again.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectDevice {
    pub proof_key_thumbprint: String,
    pub client: Option<Client>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub pairing_links: Vec<PairingLink>,
    pub client_sessions: Vec<Session>,
    /// Older servers leave it out: they cannot hold devices for approval.
    pub connect_devices: Option<Vec<ConnectDevice>>,
}

impl Snapshot {
    /// Applies one stream event to what is known so far. An event of an unknown type changes nothing.
    pub fn apply(current: &mut Option<Self>, mut event: Value) -> Result<(), serde_json::Error> {
        let payload = event["payload"].take();
        let kind = event["type"].as_str().unwrap_or_default();
        if kind == "snapshot" {
            *current = Some(serde_json::from_value(payload)?);
            return Ok(());
        }
        let Some(lists) = current else { return Ok(()) };
        match kind {
            "pairingLinkUpserted" => {
                let link: PairingLink = serde_json::from_value(payload)?;
                lists.pairing_links.retain(|other| other.id != link.id);
                lists.pairing_links.push(link);
            }
            "pairingLinkRemoved" => {
                lists.pairing_links.retain(|link| payload["id"] != link.id.as_str());
            }
            "clientUpserted" => {
                let session: Session = serde_json::from_value(payload)?;
                lists.client_sessions.retain(|other| other.session_id != session.session_id);
                lists.client_sessions.push(session);
            }
            "clientRemoved" => {
                lists
                    .client_sessions
                    .retain(|session| payload["sessionId"] != session.session_id.as_str());
            }
            _ => {}
        }
        Ok(())
    }

    /// Links to share that still work, newest first.
    pub fn open_links(&self, now: i64) -> Vec<&PairingLink> {
        self.links(now, false)
    }

    /// T3 Connect devices waiting for an answer, newest first.
    pub fn requests(&self, now: i64) -> Vec<&PairingLink> {
        self.links(now, true)
    }

    fn links(&self, now: i64, requests: bool) -> Vec<&PairingLink> {
        let wanted = |link: &&PairingLink| {
            link.connect_device_request.is_some() == requests && link.expires_at > now
        };
        let mut links: Vec<_> = self.pairing_links.iter().filter(wanted).collect();
        links.sort_by_key(|link| std::cmp::Reverse(link.created_at));
        links
    }

    /// Whether signing out all others has anything to end.
    pub fn has_others(&self) -> bool {
        self.client_sessions.iter().any(|session| !session.current)
            || self.connect_devices.as_ref().is_some_and(|devices| !devices.is_empty())
    }

    /// Whether signing out all others cuts off T3 Connect devices, which may come straight back.
    pub fn has_connect_devices(&self) -> bool {
        self.connect_devices.as_ref().is_some_and(|devices| !devices.is_empty())
            || self.client_sessions.iter().any(|session| !session.current && session.uses_connect())
    }
}

fn time<'de, D: Deserializer<'de>>(input: D) -> Result<i64, D::Error> {
    let iso = String::deserialize(input)?;
    t3_prefs::parse_time(&iso).ok_or_else(|| serde::de::Error::custom("not a time"))
}

fn maybe_time<'de, D: Deserializer<'de>>(input: D) -> Result<Option<i64>, D::Error> {
    let iso = Option::<String>::deserialize(input)?;
    Ok(iso.as_deref().and_then(t3_prefs::parse_time))
}
