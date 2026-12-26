//! What each agent on a server still needs, and how the welcome page groups them.

use serde_json::Value;
use t3_core::App;
use t3_prefs::server::{
    self, AuthStatus, ProviderInstance, ProviderStatus, ServerProvider, ServerSettings,
};
use t3_prefs::t;

/// Head the page in this order, whatever their state.
const FIRST_CLASS: [&str; 3] = ["claudeAgent", "codex", "antigravity"];
/// The agents whose session history the server can import.
pub const IMPORT_SOURCES: [(&str, &str); 3] =
    [("claudeAgent", "Claude Code"), ("codex", "Codex"), ("pi", "Pi")];
/// A free agent development servers register. It is always ready, so it does not count as one.
const DEV_REPLAY: &str = "devReplay";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentState {
    Ready,
    SignIn,
    Attention,
    Install,
    Disabled,
    Checking,
}

pub fn is_available(provider: &ServerProvider) -> bool {
    provider.availability.as_deref() != Some("unavailable")
}

pub fn is_import_source(driver: &str) -> bool {
    IMPORT_SOURCES.iter().any(|(source, _)| *source == driver)
}

/// A CLI the server knows is too old or otherwise broken; Settings updates it.
pub fn is_broken(provider: &ServerProvider) -> bool {
    provider.installed && advisory(provider, "status") == Some("broken")
}

pub fn advisory<'a>(provider: &'a ServerProvider, field: &str) -> Option<&'a str> {
    provider.rest.get("compatibilityAdvisory")?.get(field)?.as_str()
}

/// What the server says it can do for this agent in the app; `None` from servers too old to say.
pub fn can(provider: &ServerProvider, what: &str) -> Option<bool> {
    Some(provider.rest.get("setup")?[what] == true)
}

/// The mirror of `resolveProjectProviderInstanceEnabled` for the whole computer.
fn is_turned_on(settings: &ServerSettings, provider: &ServerProvider) -> bool {
    let Some(instance) = settings.provider_instances.get(&provider.instance_id) else {
        return ["claudeAgent", "codex"].contains(&provider.instance_id.as_str());
    };
    if instance.driver == "grok" {
        return false;
    }
    let config = instance.config.as_ref().and_then(|config| config["enabled"].as_bool());
    if instance.enabled == Some(false) || config == Some(false) {
        return false;
    }
    let off_by_default =
        ["cursor", "githubCopilot", "fx", "kiro", "muse", "pi", "opencode", "antigravity"];
    instance.enabled.or(config).unwrap_or(!off_by_default.contains(&instance.driver.as_str()))
}

/// `settings` is `None` until the server has sent them.
pub fn state(provider: &ServerProvider, settings: Option<&ServerSettings>) -> AgentState {
    if !is_available(provider) {
        return AgentState::Attention;
    }
    if settings.is_some_and(|settings| !is_turned_on(settings, provider)) {
        return AgentState::Disabled;
    }
    if !provider.enabled || provider.status == ProviderStatus::Disabled {
        return AgentState::Disabled;
    }
    let checking = !provider.installed
        && provider.status == ProviderStatus::Warning
        && provider.auth.status == AuthStatus::Unknown;
    match provider.status {
        // An ACP agent that is not prepared reports the same fields as one still being checked.
        _ if checking && provider.driver == "acpRegistry" => AgentState::Attention,
        _ if checking => AgentState::Checking,
        _ if !provider.installed => AgentState::Install,
        _ if provider.auth.status == AuthStatus::Unauthenticated => AgentState::SignIn,
        ProviderStatus::Ready if !is_broken(provider) => AgentState::Ready,
        _ => AgentState::Attention,
    }
}

#[derive(Default)]
pub struct Groups<'a> {
    pub first_class: Vec<&'a ServerProvider>,
    /// Others already on the computer: ready ones, then ones to sign in or look at.
    pub found: Vec<&'a ServerProvider>,
    /// Agents to add, and those still being checked, so a slow check drops none.
    pub available: Vec<&'a ServerProvider>,
    pub ready: usize,
    pub checking: bool,
}

pub fn group<'a>(
    providers: impl IntoIterator<Item = &'a ServerProvider>,
    settings: Option<&ServerSettings>,
) -> Groups<'a> {
    let providers: Vec<_> = providers.into_iter().collect();
    let first = |driver: &&str| {
        let of_driver = || providers.iter().filter(move |it| it.driver == **driver);
        of_driver().find(|it| it.instance_id == **driver).or_else(|| of_driver().next()).copied()
    };
    let mut groups = Groups {
        first_class: FIRST_CLASS.iter().filter_map(first).collect(),
        checking: providers.is_empty(),
        ..Groups::default()
    };
    let mut found = Vec::new();
    for provider in providers {
        let state = state(provider, settings);
        let replay = provider.instance_id == DEV_REPLAY;
        groups.ready += usize::from(state == AgentState::Ready && !replay);
        groups.checking |= state == AgentState::Checking;
        if groups.first_class.iter().any(|it| it.instance_id == provider.instance_id) {
            continue;
        }
        if state <= AgentState::Attention && !replay {
            found.push((state, name(provider).to_lowercase(), provider));
        } else {
            groups.available.push(provider);
        }
    }
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    groups.found = found.into_iter().map(|(.., provider)| provider).collect();
    groups.available.sort_by_key(|provider| name(provider).to_lowercase());
    groups
}

/// What an organisation's policy says about agents on this server.
fn policy<'a>(app: &'a App, environment: &str) -> Option<&'a Value> {
    server::config(app, environment)?.get("managedPolicy")?.get("limits")?.get("providers")
}

pub fn is_allowed(app: &App, environment: &str, driver: &str) -> bool {
    let drivers = policy(app, environment).and_then(|policy| policy["allowedDrivers"].as_array());
    drivers.is_none_or(|drivers| drivers.iter().any(|allowed| allowed == driver))
}

/// The agents the policy leaves on this server.
pub fn allowed<'a>(app: &'a App, environment: &'a str) -> impl Iterator<Item = &'a ServerProvider> {
    let all = server::providers(app, environment).iter();
    all.filter(move |provider| is_allowed(app, environment, &provider.driver))
}

/// Whether the policy holds Codex in the mode it is in.
pub fn mode_is_locked(app: &App, environment: &str, driver: &str) -> bool {
    let fields =
        policy(app, environment).and_then(|it| it["lockedInstanceFields"][driver].as_array());
    fields.is_some_and(|fields| fields.iter().any(|field| field == "config.setupMode"))
}

/// The settings once the server has sent them.
pub fn loaded_settings<'a>(app: &'a App, environment: &str) -> Option<&'a ServerSettings> {
    server::is_loaded(app, environment).then(|| server::settings(app, environment))
}

pub fn name(provider: &ServerProvider) -> String {
    let kind = match provider.driver.as_str() {
        "antigravity" => "Antigravity".into(),
        "codex" => "Codex".into(),
        "claudeAgent" => "Claude".into(),
        "cursor" => "Grok Build".into(),
        "grok" => "Grok Build (legacy ACP)".into(),
        "fx" => "fx".into(),
        "githubCopilot" => "GitHub Copilot".into(),
        "kiro" => "Kiro".into(),
        "muse" => "Muse Code".into(),
        "acpRegistry" => "ACP Registry".into(),
        "pi" => "Pi".into(),
        "opencode" => "OpenCode".into(),
        other => humanize(other),
    };
    let given = provider.display_name.as_deref().map(str::trim).filter(|it| !it.is_empty());
    match given {
        Some(given) if given != kind => given.to_owned(),
        _ if provider.instance_id != provider.driver && !provider.instance_id.is_empty() => {
            humanize(&provider.instance_id)
        }
        _ => kind,
    }
}

/// `codexWork` and `codex-work` read as "Codex Work".
fn humanize(slug: &str) -> String {
    let mut out = String::new();
    let mut before = ' ';
    for letter in slug.chars() {
        let letter = if matches!(letter, '-' | '_') { ' ' } else { letter };
        if before.is_ascii_lowercase() && letter.is_ascii_uppercase() {
            out.push(' ');
            before = ' ';
        }
        if letter != ' ' && before == ' ' {
            out.extend(letter.to_uppercase());
        } else if letter != ' ' || before != ' ' {
            out.push(letter);
        }
        before = letter;
    }
    out.trim().to_owned()
}

/// One line on where an agent that is not ready stands.
pub fn headline(app: &App, provider: &ServerProvider) -> String {
    let with_method = |line: &str| match &provider.auth.label {
        Some(method) => format!("{line} · {method}"),
        None => line.to_owned(),
    };
    if !is_available(provider) {
        return t(app, "Unavailable", &[]);
    }
    if !provider.enabled {
        return t(app, "Disabled", &[]);
    }
    if !provider.installed {
        return t(app, "Not found", &[]);
    }
    let unchecked = provider.driver == "antigravity" && provider.status == ProviderStatus::Warning;
    match provider.auth.status {
        AuthStatus::Authenticated => with_method(&t(app, "Authenticated", &[])),
        AuthStatus::Unauthenticated => with_method(&t(app, "Not authenticated", &[])),
        AuthStatus::Unknown if unchecked => t(app, "Installed · Sign-in not checked", &[]),
        AuthStatus::Unknown => t(app, "Needs attention", &[]),
    }
}

/// The account turned on. `leave_chatgpt` also moves Codex from its ChatGPT account to the CLI.
pub fn turned_on(mut instance: ProviderInstance, leave_chatgpt: bool) -> ProviderInstance {
    instance.enabled = Some(true);
    if let Some(Value::Object(config)) = &mut instance.config {
        if config.get("enabled") == Some(&Value::Bool(false)) {
            config.insert("enabled".into(), true.into());
        }
        if leave_chatgpt && config.get("setupMode").is_some_and(|mode| mode == "managed") {
            config.insert("setupMode".into(), "existing".into());
        }
    }
    instance
}

/// The vendor's own installer, as a command for the server's shell.
pub fn install_command(driver: &str, os: &str) -> Option<&'static str> {
    Some(match (driver, os == "windows") {
        ("claudeAgent", false) => "curl -fsSL https://claude.ai/install.sh | bash",
        ("claudeAgent", true) => "irm https://claude.ai/install.ps1 | iex",
        ("codex", false) => {
            "curl -fsSL https://chatgpt.com/codex/install.sh | CODEX_NON_INTERACTIVE=1 sh"
        }
        ("codex", true) => {
            "$env:CODEX_NON_INTERACTIVE='1'; irm https://chatgpt.com/codex/install.ps1 | iex"
        }
        ("antigravity", false) => "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        ("antigravity", true) => "irm https://antigravity.google/cli/install.ps1 | iex",
        _ => return None,
    })
}

/// The CLI's own sign-in, as a command for the server's shell.
pub fn login_command(
    provider: &ServerProvider,
    settings: &ServerSettings,
    os: &str,
) -> Option<String> {
    let (program, arguments) = match provider.driver.as_str() {
        "claudeAgent" => ("claude", "auth login"),
        "codex" => ("codex", "login"),
        _ => return None,
    };
    let instance = settings.provider_instances.get(&provider.instance_id);
    let path = instance
        .and_then(|instance| instance.config.as_ref()?["binaryPath"].as_str())
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .unwrap_or(program);
    Some(format!("{} {arguments}", quote(path, program, os)))
}

fn quote(path: &str, fallback: &str, os: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./:\\-".contains(c);
    if path.chars().all(plain) && (os == "windows" || !path.contains('\\')) {
        return path.to_owned();
    }
    let single = |path: &str| format!("'{}'", path.replace('\'', r#"'"'"'"#));
    match os {
        "windows" => format!("& '{}'", path.replace('\'', "''")),
        "darwin" | "linux" => match path.strip_prefix("~/") {
            Some(rest) => format!("~/{}", single(rest)),
            None => single(path),
        },
        _ => fallback.to_owned(),
    }
}

/// The server's operating system: `darwin`, `linux`, `windows` or `unknown`.
pub fn platform<'a>(app: &'a App, environment: &str) -> &'a str {
    let environment = server::config(app, environment).and_then(|config| config.get("environment"));
    environment.and_then(|it| it["platform"]["os"].as_str()).unwrap_or("unknown")
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    pub fn provider(fields: Value) -> ServerProvider {
        let mut base = json!({
            "enabled": true, "installed": true, "status": "ready",
            "auth": {"status": "authenticated"},
        });
        for (key, value) in fields.as_object().expect("an object") {
            base[key] = value.clone();
        }
        if base["instanceId"].is_null() {
            base["instanceId"] = base["driver"].clone();
        }
        serde_json::from_value(base).expect("a provider")
    }

    fn settings(instances: Value) -> ServerSettings {
        serde_json::from_value(json!({"providerInstances": instances})).expect("settings")
    }

    #[test]
    fn state_reads_settings_before_status() {
        let codex = provider(json!({"driver": "codex"}));
        assert_eq!(state(&codex, None), AgentState::Ready);
        let off = settings(json!({"codex": {"driver": "codex", "config": {"enabled": false}}}));
        assert_eq!(state(&codex, Some(&off)), AgentState::Disabled);
        let opencode = provider(json!({"driver": "opencode"}));
        assert_eq!(state(&opencode, Some(&settings(json!({})))), AgentState::Disabled);

        let broken = provider(json!({
            "driver": "codex", "compatibilityAdvisory": {"status": "broken"}
        }));
        assert_eq!(state(&broken, None), AgentState::Attention);
        let pending = json!({
            "driver": "codex", "installed": false, "status": "warning", "auth": {"status": "unknown"}
        });
        assert_eq!(state(&provider(pending), None), AgentState::Checking);
    }

    #[test]
    fn groups_lead_with_the_three_agents_and_skip_the_replay_agent() {
        let all = [
            provider(json!({"driver": "opencode"})),
            provider(json!({"driver": "codex", "instanceId": "codex-work"})),
            provider(json!({"driver": "codex", "installed": false, "status": "error"})),
            provider(json!({"driver": "pi", "auth": {"status": "unauthenticated"}})),
            provider(json!({"driver": "devReplay"})),
            provider(json!({"driver": "claudeAgent"})),
            provider(json!({"driver": "kiro", "installed": false, "status": "error"})),
        ];
        let groups = group(&all, None);
        let ids = |list: &[&ServerProvider]| -> Vec<String> {
            list.iter().map(|it| it.instance_id.clone()).collect()
        };
        assert_eq!(ids(&groups.first_class), ["claudeAgent", "codex"]);
        assert_eq!(ids(&groups.found), ["codex-work", "opencode", "pi"]);
        assert_eq!(ids(&groups.available), ["devReplay", "kiro"]);
        assert_eq!(groups.ready, 3);
    }

    #[test]
    fn commands_quote_only_when_they_must() {
        let codex = provider(json!({"driver": "codex"}));
        let at = |path: &str| {
            settings(json!({"codex": {"driver": "codex", "config": {"binaryPath": path}}}))
        };
        let run = |path: &str, os: &str| login_command(&codex, &at(path), os).unwrap_or_default();
        assert_eq!(run("", "linux"), "codex login");
        assert_eq!(run("/opt/codex", "linux"), "/opt/codex login");
        assert_eq!(run("~/my tools/codex", "darwin"), "~/'my tools/codex' login");
        assert_eq!(run("C:\\My Tools\\codex.exe", "windows"), "& 'C:\\My Tools\\codex.exe' login");
    }

    #[test]
    fn names_tell_accounts_apart() {
        let named = |fields| name(&provider(fields));
        assert_eq!(named(json!({"driver": "claudeAgent", "displayName": "Claude"})), "Claude");
        assert_eq!(named(json!({"driver": "codex", "instanceId": "codex-work"})), "Codex Work");
        assert_eq!(named(json!({"driver": "codex", "displayName": "Mine"})), "Mine");
    }
}
