//! The numbered steps that set one agent up, from its status and its live sign-in.

use serde::Deserialize;
use t3_prefs::server::{AuthStatus, ServerProvider, ServerSettings};

use crate::agents::{self, AgentState};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallPhase {
    #[default]
    Idle,
    Downloading,
    Extracting,
    Verifying,
    Succeeded,
    Failed,
    Cancelled,
}

/// `ProviderInstallState` from `packages/contracts/src/providerSetup.ts`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Install {
    pub operation_id: Option<String>,
    pub phase: InstallPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub can_remove: bool,
    pub message: Option<String>,
}

impl Install {
    pub fn is_running(&self) -> bool {
        use InstallPhase::{Downloading, Extracting, Verifying};
        matches!(self.phase, Downloading | Extracting | Verifying)
    }

    /// Whether it ended with the agent installed; `None` while it runs.
    pub fn outcome(&self) -> Option<bool> {
        let done = matches!(self.phase, InstallPhase::Succeeded | InstallPhase::Idle);
        (!self.is_running()).then_some(done)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthPhase {
    #[default]
    Idle,
    Starting,
    Waiting,
    Verifying,
    Succeeded,
    Failed,
    Cancelled,
}

/// `ProviderAuthState` from `packages/contracts/src/providerSetup.ts`.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Auth {
    pub phase: AuthPhase,
    pub flow_id: Option<String>,
    pub authorization_url: Option<String>,
    pub message: Option<String>,
    pub methods: Vec<Method>,
    pub interaction: Option<Interaction>,
}

impl Auth {
    pub fn is_running(&self) -> bool {
        matches!(self.phase, AuthPhase::Starting | AuthPhase::Waiting | AuthPhase::Verifying)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Method {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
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
        url: String,
        user_code: String,
    },
    Credentials {
        id: String,
        fields: Vec<Field>,
    },
    PlaintextStorage {
        id: String,
    },
    Terminal {},
    /// A kind newer than this app.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Field {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub secret: bool,
}

/// The next thing Set up does for an agent. `Wait` means its status is still being checked; `Done`
/// means the page has nothing left to do, and Settings handles anything that remains.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Wait,
    TurnOn,
    Install,
    TerminalInstall,
    SignIn,
    TerminalSignIn,
    Done,
}

pub fn phase(provider: &ServerProvider, settings: Option<&ServerSettings>, locked: bool) -> Phase {
    let state = agents::state(provider, settings);
    match state {
        AgentState::Disabled => return Phase::TurnOn,
        AgentState::Checking => return Phase::Wait,
        _ => {}
    }
    let signed_out = provider.auth.status != AuthStatus::Authenticated;
    let mode = settings
        .and_then(|settings| settings.provider_instances.get(&provider.instance_id))
        .and_then(|instance| instance.config.as_ref()?["setupMode"].as_str());
    // Codex on a ChatGPT account that is neither ready nor signed in moves to the CLI, unless a
    // policy holds its mode.
    let managed = state != AgentState::Ready
        && agents::is_available(provider)
        && signed_out
        && mode == Some("managed");
    if managed && !locked {
        return Phase::TurnOn;
    }
    if agents::is_broken(provider) {
        return Phase::Done;
    }
    if state == AgentState::Install {
        return match agents::can(provider, "canInstall") {
            None => Phase::TerminalInstall,
            Some(true) => Phase::Install,
            // Such as a custom binary path: a terminal would install the default CLI instead.
            Some(false) => Phase::Done,
        };
    }
    // Claude Code and Codex report a missing sign-in themselves. Others check credentials only on
    // first use, so an unchecked install still gets a sign-in.
    let unchecked = state == AgentState::Attention
        && agents::is_available(provider)
        && signed_out
        && !["claudeAgent", "codex"].contains(&provider.driver.as_str());
    let sign_in = state == AgentState::SignIn || unchecked;
    if !sign_in || managed {
        Phase::Done
    } else if agents::can(provider, "canAuthenticate") == Some(true) {
        Phase::SignIn
    } else {
        Phase::TerminalSignIn
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignIn {
    Idle,
    Starting,
    Verifying,
    Failed,
    Unsupported,
    Stopped,
}

/// Where a pasted code goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Via {
    Complete,
    Respond { interaction: String, fields: Vec<Field> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Install,
    TerminalInstall,
    TerminalSignIn,
    SignIn {
        status: SignIn,
        message: Option<String>,
    },
    /// A vendor page the person opens.
    OpenPage {
        url: String,
        host: Option<String>,
    },
    PasteCode {
        host: Option<String>,
        via: Via,
    },
    CopyCode {
        code: String,
    },
    EnterCode {
        url: String,
        host: Option<String>,
    },
    Credentials {
        interaction: String,
        fields: Vec<Field>,
    },
    /// The computer has no keychain to save the sign-in in.
    Plaintext {
        interaction: String,
    },
}

/// What the person did on this sign-in that the server cannot see.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub opened: bool,
    pub copied: bool,
}

/// An agent's steps and the index of the current one, which is past the end once all are done.
pub fn steps(
    phase: Phase,
    auth: Option<&Auth>,
    marks: Marks,
    can_sign_in: bool,
) -> (Vec<Step>, usize) {
    let installing =
        matches!(phase, Phase::Wait | Phase::TurnOn | Phase::Install | Phase::TerminalInstall);
    let install =
        if phase == Phase::TerminalInstall { Step::TerminalInstall } else { Step::Install };
    let sign_in = if phase == Phase::TerminalSignIn || (installing && !can_sign_in) {
        vec![Step::TerminalSignIn]
    } else {
        sign_in_steps(auth)
    };
    let advanced = sign_in.len() > 1
        && match sign_in[0] {
            Step::OpenPage { .. } => marks.opened,
            Step::CopyCode { .. } => marks.copied,
            _ => false,
        };
    let steps: Vec<Step> = std::iter::once(install).chain(sign_in).collect();
    let current = match phase {
        Phase::Done => steps.len(),
        _ if installing => 0,
        _ => 1 + usize::from(advanced),
    };
    (steps, current)
}

fn sign_in_steps(auth: Option<&Auth>) -> Vec<Step> {
    let Some(auth) = auth.filter(|auth| auth.is_running()) else {
        let (status, message) = match auth {
            Some(auth) if auth.phase == AuthPhase::Failed => (SignIn::Failed, auth.message.clone()),
            Some(auth) if auth.phase == AuthPhase::Cancelled => (SignIn::Stopped, None),
            _ => (SignIn::Idle, None),
        };
        return vec![Step::SignIn { status, message }];
    };
    match &auth.interaction {
        Some(Interaction::Browser { url, accepts_callback, .. }) => {
            let host = host(url);
            let mut steps = vec![Step::OpenPage { url: url.clone(), host: host.clone() }];
            if *accepts_callback {
                steps.push(Step::PasteCode { host, via: Via::Complete });
            }
            steps
        }
        Some(Interaction::DeviceCode { url, user_code }) => vec![
            Step::CopyCode { code: user_code.clone() },
            Step::EnterCode { url: url.clone(), host: host(url) },
        ],
        Some(Interaction::Credentials { id, fields }) => match &auth.authorization_url {
            None => vec![Step::Credentials { interaction: id.clone(), fields: fields.clone() }],
            Some(url) => {
                let via = Via::Respond { interaction: id.clone(), fields: fields.clone() };
                let open = Step::OpenPage { url: url.clone(), host: host(url) };
                vec![open, Step::PasteCode { host: host(url), via }]
            }
        },
        Some(Interaction::PlaintextStorage { id }) => {
            vec![Step::Plaintext { interaction: id.clone() }]
        }
        Some(Interaction::Terminal {}) => vec![Step::TerminalSignIn],
        Some(Interaction::Unknown) => {
            vec![Step::SignIn { status: SignIn::Unsupported, message: None }]
        }
        None => {
            let checking = auth.phase == AuthPhase::Verifying;
            let status = if checking { SignIn::Verifying } else { SignIn::Starting };
            vec![Step::SignIn { status, message: auth.message.clone() }]
        }
    }
}

/// The host a sign-in page lives on, such as `claude.ai`, which the steps name.
fn host(address: &str) -> Option<String> {
    let host = url::Url::parse(address).ok()?.host_str()?.to_owned();
    Some(host.strip_prefix("www.").map(str::to_owned).unwrap_or(host))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agents::tests::provider;

    fn auth(state: serde_json::Value) -> Auth {
        serde_json::from_value(state).expect("a sign-in state")
    }

    #[test]
    fn phase_follows_what_the_server_can_do() {
        let of = |fields| phase(&provider(fields), None, false);
        let missing = |setup: serde_json::Value| {
            let mut fields = json!({"driver": "codex", "installed": false, "status": "error"});
            if !setup.is_null() {
                fields["setup"] = setup;
            }
            fields
        };
        assert_eq!(of(missing(json!(null))), Phase::TerminalInstall);
        assert_eq!(of(missing(json!({"canInstall": true}))), Phase::Install);
        assert_eq!(of(missing(json!({"canInstall": false}))), Phase::Done);

        let out = json!({"status": "unauthenticated"});
        let can = json!({"canAuthenticate": true});
        assert_eq!(of(json!({"driver": "codex", "auth": out})), Phase::TerminalSignIn);
        assert_eq!(of(json!({"driver": "codex", "auth": out, "setup": can})), Phase::SignIn);

        let unknown = json!({"status": "unknown"});
        let unchecked =
            |driver| json!({"driver": driver, "status": "warning", "auth": unknown, "setup": can});
        assert_eq!(of(unchecked("antigravity")), Phase::SignIn);
        assert_eq!(of(unchecked("claudeAgent")), Phase::Done);
        assert_eq!(of(json!({"driver": "codex"})), Phase::Done);
    }

    #[test]
    fn a_locked_chatgpt_account_is_left_to_settings() {
        let settings: ServerSettings = serde_json::from_value(json!({"providerInstances": {
            "codex": {"driver": "codex", "enabled": true, "config": {"setupMode": "managed"}}
        }}))
        .expect("settings");
        let codex = provider(json!({"driver": "codex", "auth": {"status": "unauthenticated"}}));
        assert_eq!(phase(&codex, Some(&settings), false), Phase::TurnOn);
        assert_eq!(phase(&codex, Some(&settings), true), Phase::Done);
    }

    #[test]
    fn opening_the_page_moves_on_only_when_a_code_follows() {
        let browser = |callback: bool| {
            auth(json!({"phase": "waiting", "flowId": "f", "interaction": {
                "type": "browser", "id": "i", "url": "https://www.claude.ai/oauth",
                "requiresConsent": false, "acceptsCallback": callback,
            }}))
        };
        let opened = Marks { opened: true, copied: false };
        let (list, current) = steps(Phase::SignIn, Some(&browser(true)), opened, true);
        assert_eq!((list.len(), current), (3, 2));
        assert!(
            matches!(&list[2], Step::PasteCode { host: Some(host), .. } if host == "claude.ai")
        );
        let (list, current) = steps(Phase::SignIn, Some(&browser(false)), opened, true);
        assert_eq!((list.len(), current), (2, 1));
    }

    #[test]
    fn an_interaction_newer_than_this_app_still_reads() {
        let state =
            auth(json!({"phase": "starting", "interaction": {"type": "passkey", "id": "x"}}));
        let (list, _) = steps(Phase::SignIn, Some(&state), Marks::default(), true);
        assert_eq!(list[1], Step::SignIn { status: SignIn::Unsupported, message: None });
    }
}
