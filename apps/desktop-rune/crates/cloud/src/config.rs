//! Which T3 Connect this app talks to. The defaults are the public values the web app ships.

use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use ureq::http::Uri;

const CLERK_KEY: &str = "pk_live_Y2xlcmsudDMuY29kZXMk";
const RELAY: &str = "https://relay.t3.codes";
const HOSTED_APP: &str = "https://app.t3.codes";
const TOKEN_TEMPLATE: &str = "t3-relay";

/// Only origins: no path and no trailing slash.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub clerk: String,
    pub relay: String,
    pub hosted_app: String,
    /// The Clerk token template whose tokens the relay accepts.
    pub template: String,
    /// The browser returns here after sign-in. Clerk refuses addresses its settings do not list.
    pub redirect: String,
}

impl Config {
    /// `None` when an override is not usable, which leaves T3 Connect out of the app.
    pub fn from_env() -> Option<Self> {
        let value = |name, default: &str| {
            let set = std::env::var(name).ok().map(|value| value.trim().to_owned());
            set.filter(|value| !value.is_empty()).unwrap_or_else(|| default.to_owned())
        };
        Some(Self {
            clerk: clerk_origin(&value("T3CODE_CLERK_PUBLISHABLE_KEY", CLERK_KEY))?,
            relay: https_origin(&value("T3CODE_RELAY_URL", RELAY))?,
            hosted_app: https_origin(&value("T3CODE_HOSTED_APP_URL", HOSTED_APP))?,
            template: value("T3CODE_CLERK_JWT_TEMPLATE", TOKEN_TEMPLATE),
            redirect: format!("{}://app/", redirect_scheme()),
        })
    }
}

/// The URL scheme the system must open this app for, or a browser sign-in cannot come back.
pub const fn redirect_scheme() -> &'static str {
    if cfg!(debug_assertions) { "t3code-dev" } else { "t3code" }
}

/// A publishable key is `pk_live_` and the base64 of its host with a `$` behind it.
fn clerk_origin(key: &str) -> Option<String> {
    let encoded = key.strip_prefix("pk_live_").or_else(|| key.strip_prefix("pk_test_"))?;
    let host = STANDARD_NO_PAD.decode(encoded.trim_end_matches('=')).ok()?;
    let host = String::from_utf8(host).ok()?;
    https_origin(&format!("https://{}", host.strip_suffix('$')?))
}

fn https_origin(url: &str) -> Option<String> {
    let uri: Uri = url.parse().ok()?;
    let plain = uri.scheme_str() == Some("https") && matches!(uri.path(), "" | "/");
    let authority = uri.authority()?.as_str();
    (plain && uri.query().is_none() && !authority.contains('@'))
        .then(|| format!("https://{authority}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_clerk_host_from_its_key() {
        assert_eq!(clerk_origin(CLERK_KEY).as_deref(), Some("https://clerk.t3.codes"));
        assert_eq!(clerk_origin("pk_live_!!"), None);
        assert_eq!(clerk_origin("sk_live_Y2xlcmsudDMuY29kZXMk"), None);
    }

    #[test]
    fn only_secure_origins_are_used() {
        assert_eq!(https_origin("https://relay.t3.codes/").as_deref(), Some(RELAY));
        for url in ["http://relay.t3.codes", "https://a@b.c", "https://a.b/path", "https://a.b/?q"]
        {
            assert_eq!(https_origin(url), None, "{url}");
        }
    }
}
