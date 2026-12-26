//! What a provider's last check means for the person: its state, its version and its updates.

use serde_json::Value;
use t3_core::App;
use t3_prefs::server::{AuthStatus, ProviderAuth, ProviderStatus, ServerProvider};
use t3_prefs::t;
use t3_ui::Tone;

use crate::instances::{Row, is_enabled};

pub struct Status {
    pub headline: String,
    pub detail: Option<String>,
    /// Set when the row needs a mark: something is wrong.
    pub tone: Option<Tone>,
}

pub fn status(app: &App, row: &Row, provider: Option<&ServerProvider>) -> Status {
    let plain = |headline: String, detail: Option<String>| Status { headline, detail, tone: None };
    if !is_enabled(&row.instance) {
        return plain(t!(app, "Disabled"), None);
    }
    let checking = t!(app, "Checking provider status");
    let Some(p) = provider else {
        let detail = "Waiting for the server to report installation and authentication details.";
        return plain(checking, Some(t!(app, detail)));
    };
    let detail = |fallback: &str| Some(p.message.clone().unwrap_or_else(|| t!(app, fallback)));
    let warning = p.status == ProviderStatus::Warning;
    let unknown = p.auth.status == AuthStatus::Unknown;
    if !p.enabled {
        let detail = detail("This provider is installed but disabled for new sessions in T3 Code.");
        return plain(t!(app, "Disabled"), detail);
    }
    if row.driver() != "acpRegistry" && is_check_pending(p) {
        return plain(checking, p.message.clone());
    }
    if !p.installed {
        let detail = detail("CLI not detected on PATH.");
        return Status { headline: t!(app, "Not found"), detail, tone: Some(Tone::Error) };
    }
    if p.auth.status == AuthStatus::Unauthenticated {
        let headline = with_method(app, t!(app, "Not authenticated"), &p.auth);
        return Status { headline, detail: p.message.clone(), tone: Some(Tone::Warning) };
    }
    if row.driver() == "antigravity" && warning && unknown && by_google_account(&p.auth) {
        let headline = t!(app, "Installed · Sign-in not checked");
        return plain(headline, p.message.clone());
    }
    match p.status {
        ProviderStatus::Warning => Status {
            headline: t!(app, "Needs attention"),
            detail: detail("The provider is installed, but the server could not fully verify it."),
            tone: Some(Tone::Warning),
        },
        ProviderStatus::Error => Status {
            headline: t!(app, "Unavailable"),
            detail: detail("The provider failed its startup checks."),
            tone: Some(Tone::Error),
        },
        _ if p.auth.status == AuthStatus::Authenticated => {
            plain(with_method(app, t!(app, "Authenticated"), &p.auth), p.message.clone())
        }
        _ => plain(t!(app, "Available"), p.message.clone()),
    }
}

/// The server has not looked for the program yet.
pub fn is_check_pending(provider: &ServerProvider) -> bool {
    !provider.installed
        && provider.status == ProviderStatus::Warning
        && provider.auth.status == AuthStatus::Unknown
}

fn by_google_account(auth: &ProviderAuth) -> bool {
    matches!(auth.kind.as_deref(), None | Some("oauth-personal" | "oauth-business"))
}

fn with_method(app: &App, headline: String, auth: &ProviderAuth) -> String {
    let method = match auth.kind.as_deref() {
        Some("customEndpoint") => Some(t!(app, "Custom API endpoint")),
        kind => auth.label.clone().or_else(|| kind.map(str::to_owned)),
    };
    match method {
        Some(method) => format!("{headline} · {method}"),
        None => headline,
    }
}

/// `1.2.3` reads as "v1.2.3"; Antigravity's build name reads as its date.
pub fn version_label(version: &str) -> String {
    if let Some(build) = version.strip_prefix("agy_acp_server_")
        && let Some((date, rest)) = build.split_at_checked(8)
        && date.bytes().all(|byte| byte.is_ascii_digit())
    {
        let candidate = if rest.ends_with("_cand") { " cand" } else { "" };
        return format!("{}-{}-{}{candidate}", &date[..4], &date[4..6], &date[6..]);
    }
    if version.starts_with(|c: char| c.is_ascii_digit()) {
        format!("v{version}")
    } else {
        version.to_owned()
    }
}

/// Something to say about the installed version, and maybe a way to change it.
#[derive(Debug, Default, PartialEq)]
pub struct Advisory {
    pub kind: AdvisoryKind,
    pub message: Option<String>,
    /// The version to install, when it is not simply the newest.
    pub target: Option<String>,
    pub latest: Option<String>,
    /// What to run by hand.
    pub command: Option<String>,
    /// The server can make the change itself.
    pub runnable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AdvisoryKind {
    #[default]
    Update,
    Limited,
    Unsupported,
    Broken,
    Reinstall,
}

impl Advisory {
    pub fn is_strong(&self) -> bool {
        !matches!(self.kind, AdvisoryKind::Update | AdvisoryKind::Limited)
    }

    pub fn title(&self, app: &App) -> String {
        t!(
            app,
            match self.kind {
                AdvisoryKind::Update => "Update available",
                AdvisoryKind::Limited => "Limited support",
                AdvisoryKind::Unsupported => "Unsupported version",
                AdvisoryKind::Broken => "Known broken version",
                AdvisoryKind::Reinstall => "Reinstall needed",
            }
        )
    }

    pub fn detail(&self, app: &App) -> String {
        if let Some(message) = &self.message
            && message.trim_end_matches('.') != self.title(app)
        {
            return message.clone();
        }
        match (self.kind, &self.target, &self.latest) {
            (AdvisoryKind::Reinstall, ..) => {
                t!(
                    app,
                    "This installation is missing files it needs to start. Reinstall it to fix it."
                )
            }
            (AdvisoryKind::Update, _, Some(latest)) => {
                t!(app, "Install {version}.", version = version_label(latest))
            }
            (AdvisoryKind::Update, ..) => {
                t!(app, "Install the latest provider version.")
            }
            (_, Some(target), _) => {
                t!(app, "Use {version} for full support.", version = version_label(target))
            }
            _ => t!(app, "Update for full support."),
        }
    }

    pub fn action(&self, app: &App) -> String {
        match (&self.target, self.kind) {
            (Some(target), _) => t!(app, "Install {version}", version = version_label(target)),
            (None, AdvisoryKind::Reinstall) => t!(app, "Reinstall"),
            _ => t!(app, "Update now"),
        }
    }
}

fn text(value: Option<&Value>, key: &str) -> Option<String> {
    let found = value?.get(key)?.as_str().filter(|text| !text.trim().is_empty())?;
    Some(found.to_owned())
}

pub fn advisory(provider: &ServerProvider, enabled: bool) -> Option<Advisory> {
    let release = provider.rest.get("versionAdvisory");
    let support = provider.rest.get("compatibilityAdvisory");
    let flag = |key: &str| release.and_then(|r| r.get(key)).and_then(Value::as_bool) == Some(true);
    let release_status = text(release, "status");
    let latest = text(release, "latestVersion");
    let latest_status = text(support, "latestVersionStatus");
    let latest_works = !matches!(latest_status.as_deref(), Some("broken" | "unsupported"));
    let behind = release_status.as_deref() == Some("behind_latest");
    let can_update = flag("canUpdate");
    let command = text(release, "updateCommand");
    let runs_latest = enabled && provider.enabled && latest_works && behind && can_update;

    let concern = match text(support, "status").as_deref().filter(|_| enabled) {
        Some("graceful") => Some(AdvisoryKind::Limited),
        Some("unsupported") => Some(AdvisoryKind::Unsupported),
        Some("broken") => Some(AdvisoryKind::Broken),
        _ => None,
    };
    if let Some(kind) = concern {
        let target = text(support, "recommendedVersion");
        let message = text(support, "message");
        let current = release_status.as_deref() == Some("current");
        let runnable = match &target {
            Some(_) => message.is_some() && flag("canInstallVersion"),
            None => runs_latest,
        };
        let command = command.filter(|_| target.is_none() && latest_works && !current);
        return Some(Advisory { kind, message, target, latest, command, runnable });
    }
    let known = !matches!(release_status.as_deref(), None | Some("current" | "unknown"));
    if known && latest_works {
        let message = text(release, "message");
        return Some(Advisory {
            kind: AdvisoryKind::Update,
            message,
            target: None,
            latest,
            command,
            runnable: runs_latest,
        });
    }
    let incomplete = provider.installed
        && provider.status == ProviderStatus::Error
        && provider.version.is_none()
        && provider.message.as_deref().is_some_and(|m| m.contains("Missing optional dependency"));
    (enabled && incomplete && latest_works && can_update && command.is_some()).then(|| Advisory {
        kind: AdvisoryKind::Reinstall,
        command,
        runnable: true,
        ..Advisory::default()
    })
}

/// Where a running or finished update stands, from the server.
pub enum UpdateState {
    Idle,
    Running(Option<String>),
    /// It failed or changed nothing.
    Problem(String),
    /// Running sessions keep the old version.
    NeedsRestart(String),
}

pub fn update_state(provider: &ServerProvider) -> UpdateState {
    let state = provider.rest.get("updateState");
    let message = text(state, "message");
    let installed = provider.rest.get("installedVersion").and_then(Value::as_str);
    match text(state, "status").as_deref() {
        Some("queued" | "running") => UpdateState::Running(message),
        Some("failed" | "unchanged") => message.map_or(UpdateState::Idle, UpdateState::Problem),
        Some("succeeded") if installed.is_some() && installed != provider.version.as_deref() => {
            message.map_or(UpdateState::Idle, UpdateState::NeedsRestart)
        }
        _ => UpdateState::Idle,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn provider(value: Value) -> ServerProvider {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn versions_read_well() {
        assert_eq!(version_label("1.2.3"), "v1.2.3");
        assert_eq!(version_label("agy_acp_server_20260112_3_cand"), "2026-01-12 cand");
        assert_eq!(version_label("nightly"), "nightly");
    }

    #[test]
    fn an_update_needs_a_working_latest_version() {
        let behind = |latest: &str| {
            provider(json!({
                "enabled": true,
                "versionAdvisory": {
                    "status": "behind_latest", "latestVersion": "2.0.0", "canUpdate": true,
                    "updateCommand": "npm i -g x"
                },
                "compatibilityAdvisory": { "status": "full", "latestVersionStatus": latest }
            }))
        };
        let found = advisory(&behind("full"), true).unwrap();
        assert!(found.runnable && !found.is_strong());
        assert_eq!(found.command.as_deref(), Some("npm i -g x"));
        assert_eq!(advisory(&behind("broken"), true), None);
    }

    #[test]
    fn a_recommended_version_wins_over_the_latest() {
        let value = provider(json!({
            "versionAdvisory": {
                "status": "behind_latest", "latestVersion": "3.0.0", "canUpdate": true,
                "canInstallVersion": true, "updateCommand": "npm i -g x"
            },
            "compatibilityAdvisory": {
                "status": "broken", "recommendedVersion": "2.5.0", "message": "Use 2.5.0"
            }
        }));
        let found = advisory(&value, true).unwrap();
        assert_eq!((found.kind, found.target.as_deref()), (AdvisoryKind::Broken, Some("2.5.0")));
        assert!(found.runnable && found.command.is_none());
        assert_eq!(advisory(&value, false).unwrap().kind, AdvisoryKind::Update);
    }
}
