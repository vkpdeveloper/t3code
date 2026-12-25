//! Why a request did not work, made on a worker thread and translated when it is drawn.

use std::borrow::Cow;

use serde_json::Value;
use t3_core::App;
use t3_prefs::Arg;

/// What an account with a paid T3 Chat plan may have, from `T3CHAT_PLAN_TUNNEL_LIMITS`.
pub const PRO_TUNNELS: u32 = 10;
pub const PREMIER_TUNNELS: u32 = 100;

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Unreachable,
    TimedOut,
    /// The account session is over: sign in again.
    SignedOut,
    /// The account has all the tunnels its plan allows.
    TunnelLimit,
    /// The environment lets nobody in until someone there approves this device.
    ApprovalPending,
    /// Trying again gives the same answer.
    Blocked,
    /// The server said no, with this code or tag.
    Refused(String),
    Other,
}

#[derive(Clone, Debug, PartialEq)]
struct Line {
    source: Cow<'static, str>,
    args: Vec<(&'static str, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub kind: Kind,
    pub trace_id: Option<String>,
    lines: Vec<Line>,
}

impl Failure {
    /// `source` is the English source string, with `{name}` where [`Failure::with`] fills in.
    pub fn new(kind: Kind, source: &'static str) -> Self {
        let line = Line { source: source.into(), args: Vec::new() };
        Self { kind, trace_id: None, lines: vec![line] }
    }

    /// Words a server wrote for the person, which have no translation here.
    pub fn said(kind: Kind, text: impl Into<String>) -> Self {
        Self::new(kind, "{text}").with("text", text)
    }

    pub fn unreachable() -> Self {
        Self::new(Kind::Unreachable, "Could not reach T3 Connect. Check your network.")
    }

    pub fn timed_out() -> Self {
        Self::new(Kind::TimedOut, "T3 Connect timed out. Try again.")
    }

    pub fn signed_out() -> Self {
        Self::new(Kind::SignedOut, "Your T3 Connect session ended. Sign in again.")
    }

    pub fn unreadable() -> Self {
        Self::new(Kind::Other, "T3 Connect sent an unexpected answer. Try again.")
    }

    #[must_use]
    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        if let Some(line) = self.lines.last_mut() {
            line.args.push((name, value.into()));
        }
        self
    }

    #[must_use]
    pub fn and(mut self, source: &'static str) -> Self {
        self.lines.push(Line { source: source.into(), args: Vec::new() });
        self
    }

    #[must_use]
    pub fn traced(mut self, trace_id: Option<String>) -> Self {
        self.trace_id = trace_id.or(self.trace_id);
        self
    }

    pub fn is(&self, code: &str) -> bool {
        matches!(&self.kind, Kind::Refused(refused) if refused == code)
    }

    pub fn text(&self, app: &App) -> String {
        let line = |line: &Line| {
            if line.source == "{text}" {
                return line.args.first().map_or_else(String::new, |(_, text)| text.clone());
            }
            let args: Vec<(&str, Arg)> =
                line.args.iter().map(|(name, value)| (*name, Arg::from(value.as_str()))).collect();
            t3_prefs::t(app, &line.source, &args)
        };
        self.lines.iter().map(line).collect::<Vec<_>>().join(" ")
    }
}

/// The relay's refusals in words. Mirrors `relay/errorPresentation.ts` in `client-runtime`.
pub fn from_relay(status: u16, body: &Value) -> Failure {
    let field = |name: &str| body.get(name).and_then(Value::as_str);
    let tag = field("_tag").unwrap_or_default();
    let reason = field("reason").unwrap_or_default();
    let kind = || Kind::Refused(if reason.is_empty() { tag } else { reason }.to_owned());
    let say = |source| Failure::new(kind(), source);
    let failure = match (tag, reason) {
        ("RelayAuthInvalidError", "invalid_dpop") => {
            let failure = say("Relay rejected the DPoP proof.");
            match field("dpopFailureReason") {
                Some("time_window") => failure.and(CLOCK_HINT),
                None => failure.and(CLOCK_MAYBE_HINT),
                Some(_) => {
                    failure.and("Hint: Try again. If the problem continues, copy the trace ID.")
                }
            }
        }
        ("RelayAuthInvalidError", "not_authorized") => {
            say("Relay rejected the authenticated request.")
        }
        ("RelayAuthInvalidError", _) => say("Relay rejected the cloud session token."),
        ("RelayEnvironmentLinkProofExpiredError", _) => {
            say("Relay rejected an expired environment link proof.")
        }
        ("RelayEnvironmentLinkProofInvalidError", _) => {
            say("Relay rejected the environment link proof ({reason}).").with("reason", reason)
        }
        ("RelayEnvironmentConnectNotAuthorizedError", "environment_link_not_found") => say(
            "Relay has no active link for this environment. If it was deregistered from T3 Connect, link it again on that machine.",
        ),
        ("RelayEnvironmentConnectNotAuthorizedError", "managed_endpoint_allocation_not_ready") => {
            say("The environment's T3 Connect tunnel is still being set up.")
        }
        ("RelayEnvironmentConnectNotAuthorizedError", "endpoint_provider_not_managed") => say(
            "This environment is linked only to publish agent activity, so it cannot accept connections. On that computer, open Settings > Sharing & access and turn T3 Connect on.",
        ),
        ("RelayEnvironmentConnectNotAuthorizedError", "") => {
            say("Relay rejected the environment connection request.")
        }
        ("RelayEnvironmentConnectNotAuthorizedError", _) => {
            say("Relay rejected the environment connection request ({reason}).")
                .with("reason", reason)
        }
        ("RelayEnvironmentEndpointUnavailableError", _) => {
            say("Relay could not reach the environment endpoint ({reason}).").with("reason", reason)
        }
        ("RelayEnvironmentEndpointTimedOutError", _) => {
            say("Relay timed out while contacting the environment endpoint.")
        }
        ("RelayEnvironmentLinkFailedError", _) => {
            say("Relay could not link the environment ({reason}).").with("reason", reason)
        }
        ("RelayEnvironmentLinkUnavailableError", _) => match field("provisioningStage") {
            Some(stage) => say(
                "Relay cannot provision the managed endpoint ({reason}). Failed stage: {stage}.",
            )
            .with("reason", reason)
            .with("stage", stage),
            None => say("Relay cannot provision the managed endpoint ({reason}).")
                .with("reason", reason),
        },
        ("RelayEnvironmentLinkLimitExceededError", _) => {
            Failure::new(Kind::TunnelLimit, "Your T3 Connect account is out of tunnels.")
        }
        ("RelayHostRequestInvalidError", "key_mismatch") => {
            say("This machine's key changed. Refresh and compare the code again.")
        }
        ("RelayHostRequestInvalidError", _) => {
            say("Relay rejected the machine request ({reason}).").with("reason", reason)
        }
        ("RelayHostRequestNotFoundError", _) => say("This machine request no longer exists."),
        ("RelayHostRequestConflictError", _) => say("This machine request was already handled."),
        ("RelayHostRequestRateLimitedError", _) => {
            say("Too many machines are waiting for this address.")
        }
        _ if status == 504 => Failure::timed_out(),
        _ if status >= 500 => Failure::new(Kind::Other, "T3 Connect is unavailable. Try again."),
        _ => Failure::new(Kind::Other, "Relay returned an unexpected HTTP {status}.")
            .with("status", status.to_string()),
    };
    failure.traced(field("traceId").map(str::to_owned))
}

pub const CLOCK_HINT: &str =
    "Hint: Check that automatic date and time is enabled on both devices, then try again.";
const CLOCK_MAYBE_HINT: &str = "Hint: Try again. If it still fails, clock skew may be the cause; check that automatic date and time is enabled on both devices.";
