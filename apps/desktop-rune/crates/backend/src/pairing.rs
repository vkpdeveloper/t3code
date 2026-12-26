//! Reads what people paste to add an environment, and trades it for a saved connection.

use url::Url;

use crate::catalog::{Route, Saved, Secrets};
use crate::connection::{Blocked, Failure, FailureKind};
use crate::http::{self, Descriptor};
use crate::message::Message;

/// Where to pair, and the one-time code to do it with.
#[derive(Clone, Debug, PartialEq)]
pub struct PairingTarget {
    pub http_base: String,
    pub credential: String,
}

impl PairingTarget {
    /// A pairing link: the server's own, one through app.t3.codes, or a `t3code://pair` link.
    pub fn from_link(link: &str) -> Result<Self, Message> {
        let invalid = || Message::new("Pairing URL is invalid.");
        let url = Url::parse(link.trim()).map_err(|_| invalid())?;
        if let Some(inner) = app_link(&url) {
            return Self::from_link(&inner);
        }
        if !is_supported(&url) {
            return Err(invalid());
        }
        let token = token(&url);
        let host = url.query_pairs().find(|(key, _)| key == "host").map(|(_, host)| host);
        match (host.as_deref().map(str::trim).filter(|host| !host.is_empty()), token) {
            (_, None) => Err("Pairing URL is missing its token.".into()),
            (Some(host), Some(credential)) => Ok(Self { http_base: http_base(host)?, credential }),
            (None, Some(credential)) => Ok(Self { http_base: base_of(url), credential }),
        }
    }

    /// An address and a code typed separately.
    pub fn from_host(host: &str, code: &str) -> Result<Self, Message> {
        let http_base = http_base(host)?;
        let credential = code.trim().to_owned();
        if credential.is_empty() {
            return Err("Enter a pairing code.".into());
        }
        Ok(Self { http_base, credential })
    }

    /// Redeems the code and stores the token. Blocks.
    pub(crate) fn redeem(&self, secrets: &Secrets) -> Result<Saved, Failure> {
        let host = Url::parse(&self.http_base).ok();
        let host = host.as_ref().and_then(Url::host_str).unwrap_or(&self.http_base).to_owned();
        let descriptor = Descriptor::fetch(&self.http_base).map_err(|failure| {
            if failure.kind != FailureKind::Transient {
                return failure;
            }
            Failure {
                message: Message::new(
                    "T3 Code on {host} did not answer\nMake sure T3 Code is running on {host}.",
                )
                .with("host", host),
                ..failure
            }
        })?;
        // The code works once, so do not spend it on a server this app cannot use.
        descriptor.check(None)?;
        let token = http::sign_in(&self.http_base, &self.credential, None)?;
        secrets
            .write(&descriptor.environment_id, &token)
            .map_err(|error| Failure::blocked(Blocked::Configuration, Message::plain(error)))?;
        Ok(Saved {
            environment_id: descriptor.environment_id,
            label: descriptor.label,
            enabled: true,
            route: Route::Bearer { http_base: self.http_base.clone() },
        })
    }
}

/// `t3code://pair?pairingUrl=..`, from any release channel's scheme.
fn app_link(url: &Url) -> Option<String> {
    let ours = url.scheme() == "t3code" || url.scheme().starts_with("t3code-");
    if !ours || url.host_str() != Some("pair") || !matches!(url.path(), "" | "/") {
        return None;
    }
    let (_, link) = url.query_pairs().find(|(key, _)| key == "pairingUrl")?;
    let link = link.trim();
    // A link inside a link inside a link is nobody's pairing URL.
    (!link.is_empty() && !link.starts_with("t3code")).then(|| link.to_owned())
}

fn token(url: &Url) -> Option<String> {
    let find = |pairs: url::form_urlencoded::Parse| {
        let mut values = pairs.filter(|(key, _)| key == "token");
        let token = values.next()?.1.trim().to_owned();
        (!token.is_empty()).then_some(token)
    };
    let hash = url.fragment().unwrap_or_default();
    let hash = hash.trim_start_matches(['?', '/']);
    find(url::form_urlencoded::parse(hash.as_bytes())).or_else(|| find(url.query_pairs()))
}

/// The server address for what someone typed: `box:3773` means `https://box:3773/`.
pub fn http_base(address: &str) -> Result<String, Message> {
    let address = address.trim();
    if address.is_empty() {
        return Err("Enter a backend URL.".into());
    }
    let address = address.trim_start_matches('/');
    let has_scheme = address.split_once("://").is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-".contains(c))
    });
    let url = if has_scheme { address.to_owned() } else { format!("https://{address}") };
    match Url::parse(&url) {
        Ok(url) if is_supported(&url) => Ok(base_of(url)),
        _ => Err("Backend URL is invalid.".into()),
    }
}

fn is_supported(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "ws" | "wss")
}

fn base_of(mut url: Url) -> String {
    let scheme = match url.scheme() {
        "ws" => "http",
        "wss" => "https",
        other => other,
    }
    .to_owned();
    let _ = url.set_scheme(&scheme);
    url.set_path("/");
    url.set_query(None);
    url.set_fragment(None);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(link: &str) -> Result<(String, String), String> {
        let target = PairingTarget::from_link(link).map_err(|error| error.to_string())?;
        Ok((target.http_base, target.credential))
    }

    #[test]
    fn reads_every_kind_of_pairing_link() {
        let ok = |base: &str, token: &str| Ok((base.to_owned(), token.to_owned()));
        let direct = "http://192.168.1.4:3773/pair#token=AB%2BC";
        assert_eq!(link(direct), ok("http://192.168.1.4:3773/", "AB+C"));
        assert_eq!(link("wss://box.example/pair?token=XY"), ok("https://box.example/", "XY"));
        let hosted = "https://app.t3.codes/pair?host=http%3A%2F%2Fbox%3A3773%2Fx&label=Box#token=T";
        assert_eq!(link(hosted), ok("http://box:3773/", "T"));
        let app = "t3code-nightly://pair?pairingUrl=http%3A%2F%2Fbox%3A1%2Fpair%23token%3DZ";
        assert_eq!(link(app), ok("http://box:1/", "Z"));
        assert_eq!(link("https://box/pair"), Err("Pairing URL is missing its token.".into()));
        assert_eq!(link("ftp://box/#token=1"), Err("Pairing URL is invalid.".into()));
        assert_eq!(link("box"), Err("Pairing URL is invalid.".into()));
    }

    #[test]
    fn completes_a_typed_address() {
        let base = |address| http_base(address).map_err(|error| error.to_string());
        assert_eq!(base(" //box:3773/deep?x=1#y "), Ok("https://box:3773/".into()));
        assert_eq!(base("ws://box"), Ok("http://box/".into()));
        assert_eq!(base("  "), Err("Enter a backend URL.".into()));
        assert_eq!(base("file:///etc"), Err("Backend URL is invalid.".into()));
        let code = PairingTarget::from_host("box", " ").map_err(|error| error.to_string());
        assert_eq!(code, Err("Enter a pairing code.".into()));
    }
}
