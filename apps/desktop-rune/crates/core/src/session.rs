//! Signing in to a T3 Code server: a one-time credential becomes an access token, and the token
//! buys a short-lived ticket for each socket.

use std::time::Duration;

use serde_json::Value;

// A network change can leave a blocking request behind after the connection has moved on.
const REQUEST_LIMIT: Duration = Duration::from_secs(15);

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Must match `packages/contracts/src/environment.ts`; the server refuses other versions.
const PROTOCOL: &str =
    "orchestrationProtocol=2&clientCapabilities=settingsSecretReferences,httpUsageLimitSources";

pub struct Session {
    pub http_base: String,
    pub access_token: String,
}

impl Session {
    /// Exchanges a pairing or desktop bootstrap credential. Blocks, so call it off the UI thread.
    pub fn sign_in(http_base: &str, credential: &str) -> Result<Self, Error> {
        let http_base = http_base.trim_end_matches('/').to_owned();
        let reply: Value = ureq::post(format!("{http_base}/oauth/token"))
            .config()
            .timeout_global(Some(REQUEST_LIMIT))
            .build()
            .send_form([
                ("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange"),
                ("subject_token", credential),
                ("subject_token_type", "urn:t3:params:oauth:token-type:environment-bootstrap"),
                ("requested_token_type", "urn:ietf:params:oauth:token-type:access_token"),
                ("client_label", "T3 Code"),
                ("client_device_type", "desktop"),
            ])?
            .body_mut()
            .read_json()?;
        let access_token = text(&reply, "access_token")?;
        Ok(Self { http_base, access_token })
    }

    pub fn connect(
        &self,
        on_close: impl FnOnce(String) + Send + 'static,
    ) -> Result<t3_rpc::Client, Error> {
        let reply: Value = ureq::post(format!("{}/api/auth/websocket-ticket", self.http_base))
            .config()
            .timeout_global(Some(REQUEST_LIMIT))
            .build()
            .header("authorization", format!("Bearer {}", self.access_token))
            .send_empty()?
            .body_mut()
            .read_json()?;
        let ticket = encode(&text(&reply, "ticket")?);
        // `http` becomes `ws` and `https` becomes `wss`.
        let socket = self.http_base.replacen("http", "ws", 1);
        t3_rpc::Client::connect(&format!("{socket}/ws?wsTicket={ticket}&{PROTOCOL}"), on_close)
    }
}

fn text(reply: &Value, key: &str) -> Result<String, Error> {
    let value = reply.get(key).and_then(Value::as_str);
    Ok(value.ok_or_else(|| format!("the server's reply has no {key}"))?.to_owned())
}

fn encode(value: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    let escape = |b| {
        if keep(b) { char::from(b).to_string() } else { format!("%{b:02X}") }
    };
    value.bytes().map(escape).collect()
}
