//! The requests this app makes to a server before it has a socket. All of them block.

use std::sync::mpsc::channel;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;
use t3_core::session::Session;
use t3_core::{Environment, EnvironmentId};
use ureq::Agent;

use crate::connection::{Blocked, Failure, FailureKind, Link, OnClose};
use crate::message::Message;

/// `ORCHESTRATION_PROTOCOL_VERSION` in `packages/contracts/src/environment.ts`.
const PROTOCOL: u32 = 2;
const PROBE_LIMIT: Duration = Duration::from_secs(1);
const REQUEST_LIMIT: Duration = Duration::from_secs(10);
/// From the first request to an open socket.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);

type Error = Box<dyn std::error::Error + Send + Sync>;

/// What a server says about itself without a sign-in.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Descriptor {
    pub environment_id: String,
    pub label: String,
    #[serde(default)]
    orchestration_protocol_version: Option<u32>,
}

impl Descriptor {
    pub fn fetch(http_base: &str) -> Result<Self, Failure> {
        let url = format!("{}/.well-known/t3/environment", trim(http_base));
        let read = || -> Result<Self, Error> {
            Ok(agent(REQUEST_LIMIT).get(url).call()?.into_body().read_json()?)
        };
        read().map_err(|error| failure(&*error))
    }

    /// Whether this app speaks the server's protocol. Servers from before versions speak 1.
    pub fn check(&self, expected: Option<&str>) -> Result<(), Failure> {
        if let Some(expected) = expected
            && expected != self.environment_id
        {
            let text = Message::new(
                "This address now runs a different T3 Code install ({actual}, not {expected}). Remove this connection and add it again.",
            );
            let text = text.with("actual", &self.environment_id).with("expected", expected);
            return Err(Failure::blocked(Blocked::Configuration, text));
        }
        let text = match self.orchestration_protocol_version.unwrap_or(1) {
            PROTOCOL => return Ok(()),
            newer if newer > PROTOCOL => {
                "This client is not supported by this server. Update your app or use a compatible release to connect to {host}."
            }
            _ => "This client requires a newer server. Update T3 Code on {host} to connect.",
        };
        Err(Failure::blocked(Blocked::Unsupported, Message::new(text).with("host", &self.label)))
    }
}

/// Whether the server at this address answers and is the one started with `secret`.
pub fn is_ready(http_base: &str, secret: &str) -> bool {
    let challenge = crate::random::hex::<16>();
    let url = format!("{http_base}/.well-known/t3/desktop-readiness?challenge={challenge}");
    let ask = || agent(PROBE_LIMIT).get(url).call()?.into_body().read_to_string();
    ask().is_ok_and(|reply| reply.contains(&crate::random::readiness_proof(secret, &challenge)))
}

/// Whether anything answers as a T3 server.
pub fn answers(http_base: &str, limit: Duration) -> bool {
    agent(limit).get(format!("{}/.well-known/t3/environment", trim(http_base))).call().is_ok()
}

/// Trades a one-time credential for an access token.
pub fn sign_in(http_base: &str, credential: &str) -> Result<String, Failure> {
    let (http_base, credential) = (http_base.to_owned(), credential.to_owned());
    within(CONNECT_LIMIT, move || {
        let session = Session::sign_in(&http_base, &credential);
        session.map(|session| session.access_token).map_err(|error| failure(&*error))
    })
}

/// Checks the server, then opens its socket.
pub fn open(
    http_base: &str,
    access_token: &str,
    expected: Option<&str>,
    on_close: OnClose,
) -> Result<Link, Failure> {
    let (http_base, access_token) = (trim(http_base).to_owned(), access_token.to_owned());
    let expected = expected.map(str::to_owned);
    within(CONNECT_LIMIT, move || {
        let descriptor = Descriptor::fetch(&http_base)?;
        descriptor.check(expected.as_deref())?;
        let session = Session { http_base, access_token };
        let client = session.connect(on_close).map_err(|error| {
            let failure = failure(&*error);
            if failure.is_sign_in() { rejection(&session).unwrap_or(failure) } else { failure }
        })?;
        Ok(Link {
            id: EnvironmentId::from(descriptor.environment_id),
            environment: Environment {
                label: descriptor.label,
                http_base: session.http_base,
                access_token: session.access_token,
                client,
            },
        })
    })
}

/// Asks once more to read why the token was refused; the first reply's body is gone by now.
fn rejection(session: &Session) -> Option<Failure> {
    let config = Agent::config_builder()
        .timeout_global(Some(REQUEST_LIMIT))
        .http_status_as_error(false)
        .build();
    let reply: Value = Agent::from(config)
        .post(format!("{}/api/auth/websocket-ticket", session.http_base))
        .header("authorization", format!("Bearer {}", session.access_token))
        .send_empty()
        .ok()?
        .into_body()
        .read_json()
        .ok()?;
    let text = match (reply["credentialFailureReason"].as_str(), reply["reason"].as_str()) {
        (Some("session_expired"), _) => "The environment session has expired.",
        (Some("session_revoked"), _) => "The environment session was revoked.",
        (_, Some("missing_credential")) => {
            "The environment did not receive credentials for this request."
        }
        _ => return None,
    };
    Some(Failure::blocked(Blocked::Authentication, text))
}

/// Sorts an error into what a retry can fix and what it cannot.
fn failure(error: &(dyn std::error::Error + Send + Sync + 'static)) -> Failure {
    let transient =
        |text: &'static str| Failure::transient(Message::new(text)).with_detail(error.to_string());
    let Some(ureq::Error::StatusCode(status)) = error.downcast_ref() else {
        return transient("The machine did not answer.");
    };
    let blocked =
        |why, text: &'static str| Failure::blocked(why, text).with_detail(error.to_string());
    match status {
        401 => blocked(Blocked::Authentication, "The environment credential is invalid."),
        403 => blocked(
            Blocked::Permission,
            "The environment credential does not grant the required access.",
        ),
        400 => {
            blocked(Blocked::Configuration, "The environment rejected the authentication request.")
        }
        404 => blocked(Blocked::Configuration, "The environment endpoint could not be found."),
        500 => transient("The environment could not authorize the connection."),
        _ => transient("The machine did not answer."),
    }
}

/// Gives up on a server that accepts a connection and then says nothing. The abandoned thread ends
/// with its request, and a socket it still opens closes at once.
fn within<T: Send + 'static>(
    limit: Duration,
    run: impl FnOnce() -> Result<T, Failure> + Send + 'static,
) -> Result<T, Failure> {
    let (done, result) = channel();
    std::thread::spawn(move || {
        let _ = done.send(run());
    });
    result.recv_timeout(limit).unwrap_or_else(|_| {
        Err(Failure {
            kind: FailureKind::Transient,
            message: "The machine did not answer.".into(),
            detail: Some("timed out".into()),
        })
    })
}

fn agent(limit: Duration) -> Agent {
    Agent::config_builder().timeout_global(Some(limit)).build().into()
}

fn trim(http_base: &str) -> &str {
    http_base.trim_end_matches('/')
}
