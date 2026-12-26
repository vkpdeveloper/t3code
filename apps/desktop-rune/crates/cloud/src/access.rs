//! Reaching an environment through the relay. The relay hands out a one-time credential, the
//! environment turns it into a token bound to this device's key, and the token buys socket tickets.

use std::time::{Duration, Instant};

use serde_json::Value;
use t3_rpc::Client as Rpc;

use crate::dpop::device_code;
use crate::failure::{Failure, Kind};
use crate::http::{Body, Reply, encode, origin, text};
use crate::relay::Client;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Must match `packages/contracts/src/environment.ts`.
const PROTOCOL: i64 = 2;
const SOCKET_QUERY: &str =
    "orchestrationProtocol=2&clientCapabilities=settingsSecretReferences,httpUsageLimitSources";

/// A sign-in to one environment. It works for many sockets until it runs out.
#[derive(Clone)]
pub struct Access {
    pub label: String,
    pub http_base: String,
    ws_base: String,
    pub token: String,
    until: Instant,
}

impl Access {
    pub fn is_usable(&self) -> bool {
        self.until > Instant::now()
    }
}

impl Client {
    pub fn access(&self, environment: &str) -> Result<Access, Failure> {
        let grant = self.connect(environment)?;
        let unreadable = || Failure::new(Kind::Other, "The environment sent an unexpected answer.");
        origin(&grant.http_base).ok_or_else(unreadable)?;

        let url = format!("{}/.well-known/t3/environment", grant.http_base);
        let about = self.environment("GET", &url, &[], Body::None)?.body;
        if text(&about, "environmentId") != Some(environment) {
            return Err(Failure::new(
                Kind::Blocked,
                "Another environment answered at this address.",
            ));
        }
        let label = text(&about, "label").unwrap_or(environment).to_owned();
        check_protocol(&about, &label)?;

        let url = format!("{}/oauth/token", grant.http_base);
        let headers = [("dpop", self.proof("POST", &url, None)?)];
        let fields = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:token-exchange"),
            ("subject_token", grant.credential.as_str()),
            ("subject_token_type", "urn:t3:params:oauth:token-type:environment-bootstrap"),
            ("requested_token_type", "urn:ietf:params:oauth:token-type:access_token"),
            ("client_label", "T3 Code"),
            ("client_device_type", "desktop"),
        ];
        let reply = self.environment("POST", &url, &headers, Body::Form(&fields));
        let reply = reply.map_err(|failure| match failure.kind {
            Kind::ApprovalPending => {
                match self.key().ok().and_then(|key| device_code(&key.thumbprint)) {
                    Some(code) => Failure::new(
                        Kind::ApprovalPending,
                        "Approve this device on {host}. It shows code {verificationCode}.",
                    )
                    .with("host", label.clone())
                    .with("verificationCode", code),
                    None => failure,
                }
            }
            _ => failure,
        })?;
        let life = Duration::from_secs(reply.body["expires_in"].as_u64().unwrap_or(300));
        Ok(Access {
            label,
            http_base: grant.http_base,
            ws_base: grant.ws_base,
            token: text(&reply.body, "access_token").ok_or_else(unreadable)?.into(),
            until: Instant::now() + life.saturating_sub(Duration::from_secs(60)),
        })
    }

    /// Opens a socket. `on_close` runs once, and only after this returned a client.
    pub fn open(
        &self,
        access: &Access,
        on_close: impl FnOnce(String) + Send + 'static,
    ) -> Result<Rpc, Failure> {
        let ticket = |path: &str| {
            let url = format!("{}{path}", access.http_base);
            let headers = self.bound_headers("POST", &url, &access.token)?;
            self.environment("POST", &url, &headers, Body::None)
        };
        // Servers before this route give the same ticket under the older one.
        let reply = match ticket("/api/auth/websocket-ticket/rpc") {
            Err(failure) if failure.is("404") => ticket("/api/auth/websocket-ticket"),
            reply => reply,
        }?;
        let ticket = text(&reply.body, "ticket").ok_or_else(|| {
            Failure::new(Kind::Other, "The environment sent an unexpected answer.")
        })?;
        // The proof names the address as HTTP, and binds the ticket rather than the token.
        let endpoint = websocket_endpoint(&access.ws_base);
        let upgrade = endpoint.replacen("ws", "http", 1);
        let proof = self.proof("GET", &upgrade, Some(ticket))?;
        let url = format!(
            "{endpoint}?wsTicket={}&dpop={}&{SOCKET_QUERY}",
            encode(ticket),
            encode(&proof)
        );
        Rpc::connect(&url, on_close).map_err(|_| {
            Failure::new(Kind::Unreachable, "Could not open a connection to the environment.")
        })
    }

    /// The headers a request to an environment needs when its token is bound to this device.
    pub fn bound_headers(
        &self,
        method: &str,
        url: &str,
        token: &str,
    ) -> Result<[(&'static str, String); 2], Failure> {
        let proof = self.proof(method, url, Some(token))?;
        Ok([("authorization", format!("DPoP {token}")), ("dpop", proof)])
    }

    fn environment(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Body,
    ) -> Result<Reply, Failure> {
        self.environment_within(method, url, headers, body, TIMEOUT)
    }

    fn environment_within(
        &self,
        method: &str,
        url: &str,
        headers: &[(&str, String)],
        body: Body,
        timeout: Duration,
    ) -> Result<Reply, Failure> {
        let reply = self.http.send(method, url, headers, body, timeout).map_err(|failure| {
            let words = match failure.kind {
                Kind::TimedOut => "The environment did not answer in time.",
                _ => "Could not reach the environment.",
            };
            Failure::new(failure.kind, words)
        })?;
        if reply.is_ok() { Ok(reply) } else { Err(environment_refusal(reply.status, &reply.body)) }
    }
}

/// How this app talks to an environment it is already connected to.
#[derive(Clone)]
pub struct Route {
    pub http_base: String,
    pub token: String,
    /// Whether the token only works with a proof from this device's key.
    pub bound: bool,
}

impl Client {
    pub fn ask(
        &self,
        route: &Route,
        method: &str,
        path: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Value, Failure> {
        let url = format!("{}{path}", route.http_base);
        let headers = if route.bound {
            self.bound_headers(method, &url, &route.token)?.to_vec()
        } else {
            vec![("authorization", format!("Bearer {}", route.token))]
        };
        let body = body.map_or(Body::None, Body::Json);
        self.environment_within(method, &url, &headers, body, timeout).map(|reply| reply.body)
    }
}

/// What an environment says when it refuses a request.
pub fn environment_refusal(status: u16, body: &Value) -> Failure {
    let trace = text(body, "traceId").map(str::to_owned);
    let failure = match text(body, "_tag") {
        Some("EnvironmentConnectApprovalPendingError") => {
            Failure::new(Kind::ApprovalPending, "This device is waiting for approval on the host.")
        }
        Some("EnvironmentScopeRequiredError") => Failure::new(
            Kind::Refused("insufficient_scope".into()),
            "This request needs the {scope} scope, which this client does not have.",
        )
        .with(
            "scope",
            text(body, "requiredPermission")
                .or_else(|| text(body, "requiredScope"))
                .unwrap_or_default(),
        ),
        Some("EnvironmentAuthInvalidError") => {
            let failure = Failure::new(
                Kind::Refused("auth_invalid".into()),
                "The environment refused this sign-in.",
            );
            match text(body, "dpopFailureReason") {
                Some("time_window") => failure.and(crate::failure::CLOCK_HINT),
                _ => failure,
            }
        }
        _ => match text(body, "message").or_else(|| text(body, "detail")) {
            Some(words) => Failure::said(Kind::Refused(status.to_string()), words),
            None => Failure::new(
                Kind::Refused(status.to_string()),
                "The environment returned an unexpected HTTP {status}.",
            )
            .with("status", status.to_string()),
        },
    };
    failure.traced(trace)
}

/// The relay may name the socket itself or only its host. Same rule as `rpcSocketUrl` in
/// `packages/client-runtime/src/authorization/remote.ts`.
fn websocket_endpoint(ws_base: &str) -> String {
    let base = ws_base.trim_end_matches('/');
    let host = base.split_once("://").map_or(base, |(_, rest)| rest);
    if host.contains('/') { base.to_owned() } else { format!("{base}/ws") }
}

fn check_protocol(about: &Value, label: &str) -> Result<(), Failure> {
    // Servers from before the number existed speak the first version.
    let theirs = about["orchestrationProtocolVersion"].as_i64().unwrap_or(1);
    let source = match theirs.cmp(&PROTOCOL) {
        std::cmp::Ordering::Equal => return Ok(()),
        std::cmp::Ordering::Greater => {
            "This client is not supported by this server. Update your app or use a compatible release to connect to {host}."
        }
        std::cmp::Ordering::Less => {
            "This client requires a newer server. Update T3 Code on {host} to connect."
        }
    };
    Err(Failure::new(Kind::Blocked, source).with("host", label))
}

#[cfg(test)]
mod tests {
    use super::websocket_endpoint;

    #[test]
    fn websocket_endpoint_adds_a_path_only_to_a_bare_host() {
        for (base, endpoint) in [
            ("wss://env.example", "wss://env.example/ws"),
            ("wss://env.example/", "wss://env.example/ws"),
            ("wss://env.example/ws", "wss://env.example/ws"),
            ("wss://env.example/ws/", "wss://env.example/ws"),
            ("wss://env.example/socket", "wss://env.example/socket"),
            ("ws://ws", "ws://ws/ws"),
        ] {
            assert_eq!(websocket_endpoint(base), endpoint);
        }
    }
}
