//! What the tools page shows for each MCP server, worked out from the server's answers.

use serde::Deserialize;
use serde_json::{Map, Value};
use t3_core::App;
use t3_prefs::server::{self, ServerSettings};

/// One server behind T3 Code's MCP gateway, from `mcpGateway.servers`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GatewayServer {
    pub name: String,
    pub summary: String,
    pub unavailable: Option<String>,
    pub sign_in: String,
    pub unreachable_reason: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Gateway {
    pub enabled: bool,
    pub servers: Vec<GatewayServer>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    SignedIn,
    NeedsSignIn,
    Other,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::SignedIn => "Signed in",
            Self::NeedsSignIn => "Needs sign-in",
            Self::Other => "Other servers",
        }
    }
}

impl GatewayServer {
    fn blocked_by(&self) -> &str {
        self.unavailable.as_deref().unwrap_or_default()
    }

    /// The gateway takes it, or would once it is turned on.
    fn reachable_through_gateway(&self) -> bool {
        matches!(self.blocked_by(), "" | "labs-off")
    }

    pub fn group(&self) -> Group {
        match self.sign_in.as_str() {
            "signed-in" => Group::SignedIn,
            "signed-out" if self.reachable_through_gateway() => Group::NeedsSignIn,
            _ => Group::Other,
        }
    }

    pub fn offers_sign_in(&self) -> bool {
        self.sign_in == "signed-out" && self.unavailable.is_none()
    }

    fn rank(&self) -> u8 {
        if self.sign_in == "signed-in" {
            return u8::from(!self.reachable_through_gateway());
        }
        match self.blocked_by() {
            "turned-off" => 3,
            "insecure-address" => 2,
            "runs-locally" => 1,
            _ if self.sign_in == "unreachable" => 0,
            _ => 1,
        }
    }

    /// A word and a sentence for servers whose group does not say it all.
    pub fn note(&self, has_headers: bool, in_project: bool) -> Option<Note> {
        let note = |tone, label, detail| Some(Note { tone, label, detail });
        let everyone = |project, all| if in_project { project } else { all };
        if self.sign_in == "signed-in" {
            return match self.blocked_by() {
                "turned-off" => note(
                    NoteTone::Warning,
                    "Turned off",
                    "Turned off in settings. T3 Code still holds its sign-in.",
                ),
                "runs-locally" => note(
                    NoteTone::Warning,
                    "Local",
                    "Runs on this machine. T3 Code still holds its sign-in.",
                ),
                "insecure-address" => note(
                    NoteTone::Warning,
                    "Plain HTTP",
                    "Plain HTTP to another machine; T3 Code won't send it a sign-in. T3 Code still holds its sign-in.",
                ),
                _ => None,
            };
        }
        match self.blocked_by() {
            "turned-off" => return note(NoteTone::Muted, "Turned off", "Turned off in settings."),
            "runs-locally" => return note(NoteTone::Ready, "Local", "Runs on this machine."),
            "insecure-address" => {
                return note(
                    NoteTone::Warning,
                    "Plain HTTP",
                    "Plain HTTP to another machine; T3 Code won't send it a sign-in.",
                );
            }
            _ => {}
        }
        match self.sign_in.as_str() {
            "unreachable"
                if self.unreachable_reason.as_deref() == Some("untrusted-certificate") =>
            {
                note(
                    NoteTone::Error,
                    "Untrusted certificate",
                    "T3 Code couldn't verify the MCP server's TLS certificate when checking for sign-in. If you use a private CA, set NODE_EXTRA_CA_CERTS to its PEM file and restart the T3 Code server.",
                )
            }
            "unreachable" => {
                note(NoteTone::Error, "Unreachable", "Couldn't reach it to check for a sign-in.")
            }
            "no-sign-in" if has_headers => note(
                NoteTone::Ready,
                "Uses headers",
                everyone(
                    "Uses the headers set here. Every agent in this project gets it.",
                    "Uses the headers set here. Every agent gets it.",
                ),
            ),
            "no-sign-in" => note(
                NoteTone::Ready,
                "No sign-in",
                everyone(
                    "Needs no sign-in. Every agent in this project gets it.",
                    "Needs no sign-in. Every agent gets it.",
                ),
            ),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteTone {
    Ready,
    Muted,
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Note {
    pub tone: NoteTone,
    pub label: &'static str,
    pub detail: &'static str,
}

/// Servers under their headings, the ones to act on first.
pub fn grouped(servers: &[GatewayServer]) -> Vec<(Group, Vec<&GatewayServer>)> {
    let mut sorted: Vec<&GatewayServer> = servers.iter().collect();
    sorted.sort_by_key(|server| (server.group(), server.rank(), server.name.clone()));
    let mut groups: Vec<(Group, Vec<&GatewayServer>)> = Vec::new();
    for server in sorted {
        match groups.last_mut() {
            Some((group, rows)) if *group == server.group() => rows.push(server),
            _ => groups.push((server.group(), vec![server])),
        }
    }
    groups
}

/// What the switched-off gateway means for the servers on the page.
pub fn gateway_off(gateway: &Gateway) -> Option<&'static str> {
    if gateway.enabled {
        return None;
    }
    let off = |state: &str| {
        gateway.servers.iter().any(|s| s.blocked_by() == "labs-off" && s.sign_in == state)
    };
    match (off("signed-out"), off("signed-in")) {
        (true, true) => Some(
            "The MCP gateway is off, so you can't sign in here and agents don't use these sign-ins.",
        ),
        (true, false) => Some("The MCP gateway is off, so you can't sign in here."),
        (false, true) => Some("The MCP gateway is off, so agents don't use these sign-ins."),
        (false, false) => None,
    }
}

/// The MCP servers a project adds for itself. An entry without a transport only turns one of the
/// server's own on or off.
pub fn project_servers<'a>(
    settings: &'a ServerSettings,
    project: &str,
) -> Vec<(&'a str, &'a Value)> {
    let overrides = settings.project_settings_overrides.get(project);
    let servers = overrides.and_then(|o| o.get("mcpServers")).and_then(Value::as_object);
    let own = |(name, config): (&'a String, &'a Value)| {
        config["transport"].is_object().then_some((name.as_str(), config))
    };
    servers.into_iter().flatten().filter_map(own).collect()
}

/// The saved config of a server, the environment's or a project's.
pub fn saved_config<'a>(
    settings: &'a ServerSettings,
    project: Option<&str>,
    name: &str,
) -> Option<&'a Value> {
    match project {
        None => settings.mcp_servers.get(name),
        Some(project) => {
            project_servers(settings, project).into_iter().find(|(n, _)| *n == name).map(|(_, c)| c)
        }
    }
}

pub fn has_headers(config: Option<&Value>) -> bool {
    config.is_some_and(|c| c["transport"]["headers"].as_array().is_some_and(|h| !h.is_empty()))
}

/// A server that did not start in some agent's last session.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub name: String,
    pub provider: String,
    pub project: Option<String>,
    pub from: Removal,
    /// `threadId` and `providerThreadId`, when a sign-in would fix it.
    pub sign_in: Option<(String, String)>,
}

/// Where a server is configured, so what removing it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Removal {
    Http,
    Command,
    /// In an agent's own config, which stays as it is; T3 Code only stops loading it.
    Agent,
    Unknown,
}

fn removal(config: Option<&Value>) -> Removal {
    match config.map(|config| config["transport"]["type"].as_str()) {
        Some(Some("http")) => Removal::Http,
        Some(_) => Removal::Command,
        None => Removal::Unknown,
    }
}

pub fn removal_of(settings: &ServerSettings, project: Option<&str>, name: &str) -> Removal {
    removal(saved_config(settings, project, name))
}

pub fn failures(app: &App, environment: &str, project: Option<&str>) -> Vec<Failure> {
    let settings = server::settings(app, environment);
    let mut found = Vec::new();
    for provider in server::providers(app, environment).iter().filter(|p| p.enabled) {
        let Some(failures) = provider.rest.get("mcpStartupFailures").and_then(Value::as_array)
        else {
            continue;
        };
        for failure in failures {
            let name = failure["name"].as_str().unwrap_or_default();
            let owner = failure["projectId"].as_str();
            if settings.disabled_agent_mcp_servers.iter().any(|off| off == name)
                || project.is_some() && owner.is_some() && owner != project
            {
                continue;
            }
            let from = match failure["definedBy"].as_str() {
                Some("settings") => removal_of(settings, None, name),
                Some("project") => removal_of(settings, owner, name),
                Some("agent")
                    if failure["canDisable"] == true
                        && !settings.mcp_servers.contains_key(name) =>
                {
                    Removal::Agent
                }
                _ => Removal::Unknown,
            };
            let sign_in = &failure["signIn"];
            let sign_in = sign_in["threadId"].as_str().zip(sign_in["providerThreadId"].as_str());
            found.push(Failure {
                name: name.into(),
                provider: crate::model_select::provider_name(provider),
                project: owner.map(Into::into),
                from,
                sign_in: sign_in.map(|(thread, session)| (thread.into(), session.into())),
            });
        }
    }
    found
}

/// A server named in an agent's own config, from `tools.agentMcpServers`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentServer {
    pub name: String,
    pub transport: Option<Value>,
    pub unsupported: Option<String>,
    pub values_to_enter: Vec<String>,
    pub dropped: Vec<String>,
    pub sources: Vec<AgentSource>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct AgentSource {
    pub agent: String,
    pub driver: String,
    pub file: String,
    pub project: Option<String>,
    pub disabled: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentState {
    Off,
    CanAdd,
    Added,
    Unsupported,
}

pub fn agent_state(server: &AgentServer, settings: &ServerSettings) -> AgentState {
    if settings.disabled_agent_mcp_servers.contains(&server.name) {
        AgentState::Off
    } else if is_added(server, &settings.mcp_servers) {
        AgentState::Added
    } else if server.transport.is_none() || server.unsupported.is_some() {
        AgentState::Unsupported
    } else {
        AgentState::CanAdd
    }
}

/// Whether T3 Code already has this server, under the name an import would give it.
fn is_added(server: &AgentServer, saved: &Map<String, Value>) -> bool {
    let Some(transport) = &server.transport else { return false };
    saved.iter().any(|(name, config)| {
        super::form::is_suggested(&server.name, name)
            && same_server(transport, &config["transport"])
    })
}

fn same_server(a: &Value, b: &Value) -> bool {
    if a["type"] != b["type"] {
        return false;
    }
    if a["type"] == "http" {
        return a["url"] == b["url"] && same_variables(&a["headers"], &b["headers"], true);
    }
    a["command"] == b["command"]
        && a["args"] == b["args"]
        && same_variables(&a["env"], &b["env"], false)
}

fn same_variables(a: &Value, b: &Value, ignore_case: bool) -> bool {
    let items = |value: &Value| value.as_array().cloned().unwrap_or_default();
    let (a, mut b) = (items(a), items(b));
    let same = |x: &Value, y: &Value| {
        let (Some(first), Some(second)) = (x["name"].as_str(), y["name"].as_str()) else {
            return false;
        };
        let named = if ignore_case { first.eq_ignore_ascii_case(second) } else { first == second };
        // A masked value cannot be compared, so the name has to do.
        named && (x["sensitive"] == true || y["sensitive"] == true || x["value"] == y["value"])
    };
    a.len() == b.len()
        && a.iter().all(|x| b.iter().position(|y| same(x, y)).map(|at| b.remove(at)).is_some())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn server(name: &str, sign_in: &str, unavailable: Option<&str>) -> GatewayServer {
        GatewayServer {
            name: name.into(),
            sign_in: sign_in.into(),
            unavailable: unavailable.map(Into::into),
            ..GatewayServer::default()
        }
    }

    #[test]
    fn groups_put_the_servers_to_act_on_first() {
        let servers = [
            server("off", "signed-out", Some("turned-off")),
            server("local", "no-sign-in", Some("runs-locally")),
            server("gone", "unreachable", None),
            server("needs", "signed-out", None),
            server("later", "signed-out", Some("labs-off")),
            server("in", "signed-in", None),
        ];
        let names: Vec<(Group, Vec<&str>)> = grouped(&servers)
            .into_iter()
            .map(|(group, rows)| (group, rows.iter().map(|s| s.name.as_str()).collect()))
            .collect();
        assert_eq!(
            names,
            [
                (Group::SignedIn, vec!["in"]),
                (Group::NeedsSignIn, vec!["later", "needs"]),
                (Group::Other, vec!["gone", "local", "off"]),
            ]
        );
        assert!(!servers[4].offers_sign_in(), "the gateway is off");
    }

    #[test]
    fn an_agents_server_counts_as_added_under_a_numbered_name() {
        let transport = json!({"type": "http", "url": "https://a.test/mcp",
            "headers": [{"name": "Authorization", "value": "", "sensitive": true}]});
        let found = AgentServer {
            name: "Docs".into(),
            transport: Some(transport),
            ..AgentServer::default()
        };
        let saved = |name: &str, header: &str| {
            let config = json!({"enabled": true, "transport": {"type": "http",
                "url": "https://a.test/mcp",
                "headers": [{"name": header, "value": "x", "sensitive": false}]}});
            ServerSettings {
                mcp_servers: Map::from_iter([(name.to_owned(), config)]),
                ..ServerSettings::default()
            }
        };
        assert_eq!(agent_state(&found, &saved("docs-2", "authorization")), AgentState::Added);
        assert_eq!(agent_state(&found, &saved("docs-x", "authorization")), AgentState::CanAdd);
        assert_eq!(agent_state(&found, &saved("docs", "X-Key")), AgentState::CanAdd);
    }
}
