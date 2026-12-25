//! Blocking JSON requests. Nothing here logs, because every request carries a secret.

use std::time::Duration;

use serde_json::Value;
use ureq::Agent;
use ureq::http::{self, Uri};

use crate::failure::Failure;

const USER_AGENT: &str = concat!("T3Code/", env!("CARGO_PKG_VERSION"));

pub struct Http(Agent);

pub enum Body<'a> {
    None,
    Form(&'a [(&'a str, &'a str)]),
    Json(Value),
}

pub struct Reply {
    pub status: u16,
    /// The `authorization` header, where Clerk puts the token for the next request.
    pub authorization: Option<String>,
    /// Null when the server sent no JSON.
    pub body: Value,
}

impl Reply {
    pub fn is_ok(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

impl Http {
    pub fn new() -> Self {
        let config = Agent::config_builder()
            .http_status_as_error(false)
            // A redirect would carry the token to an address nobody checked.
            .max_redirects(0)
            .user_agent(USER_AGENT)
            .timeout_global(Some(Duration::from_secs(10)));
        Self(config.build().into())
    }

    pub fn send(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Body,
        timeout: Duration,
    ) -> Result<Reply, Failure> {
        let mut request = http::Request::builder().method(method).uri(url);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        let (kind, bytes) = match body {
            Body::None => (None, Vec::new()),
            Body::Form(fields) => (Some("application/x-www-form-urlencoded"), form(fields)),
            Body::Json(value) => (Some("application/json"), value.to_string().into_bytes()),
        };
        if let Some(kind) = kind {
            request = request.header("content-type", kind);
        }
        let request = request.body(bytes).map_err(|_| Failure::unreadable())?;
        let request = self.0.configure_request(request).timeout_global(Some(timeout)).build();
        let mut reply = self.0.run(request).map_err(|error| match error {
            ureq::Error::Timeout(_) => Failure::timed_out(),
            _ => Failure::unreachable(),
        })?;
        let authorization = reply.headers().get("authorization");
        Ok(Reply {
            status: reply.status().as_u16(),
            authorization: authorization.and_then(|value| value.to_str().ok()).map(str::to_owned),
            body: reply.body_mut().read_json().unwrap_or_default(),
        })
    }

    pub fn bytes(&self, url: &str, limit: u64) -> Option<Vec<u8>> {
        let mut reply = self.0.get(url).call().ok().filter(|reply| reply.status() == 200)?;
        reply.body_mut().with_config().limit(limit).read_to_vec().ok()
    }
}

fn form(fields: &[(&str, &str)]) -> Vec<u8> {
    let field = |(name, value): &(&str, &str)| format!("{}={}", encode(name), encode(value));
    fields.iter().map(field).collect::<Vec<_>>().join("&").into_bytes()
}

pub fn encode(value: &str) -> String {
    let keep = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    let escape = |byte: u8| {
        if keep(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }
    };
    value.bytes().map(escape).collect()
}

pub fn decode(value: &str) -> String {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let [first, tail @ ..] = rest {
        let hex = tail.get(..2).and_then(|pair| std::str::from_utf8(pair).ok());
        let escaped = hex.and_then(|pair| u8::from_str_radix(pair, 16).ok());
        (rest, bytes) = match (first, escaped) {
            (b'%', Some(byte)) => (&tail[2..], push(bytes, byte)),
            (b'+', _) => (tail, push(bytes, b' ')),
            (byte, _) => (tail, push(bytes, *byte)),
        };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn push(mut bytes: Vec<u8>, byte: u8) -> Vec<u8> {
    bytes.push(byte);
    bytes
}

/// The `http` or `https` origin of an address, without its path.
pub fn origin(url: &str) -> Option<String> {
    let uri: Uri = url.parse().ok()?;
    let scheme = uri.scheme_str().filter(|scheme| matches!(*scheme, "http" | "https"))?;
    let authority = uri.authority()?.as_str();
    (!authority.contains('@')).then(|| format!("{scheme}://{authority}"))
}

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str().filter(|text| !text.is_empty())
}
