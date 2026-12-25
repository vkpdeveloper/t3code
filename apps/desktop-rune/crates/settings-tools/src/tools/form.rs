//! The add, edit and import form: what it holds, what is wrong with it, and what it saves.

use rune::TextEdit;
use serde_json::{Map, Value, json};
use t3_prefs::server::ServerSettings;

use super::logic::{AgentServer, saved_config};
use crate::common::{list, string};

const NAME_MAX: usize = 48;
/// T3 Code's own servers, which every session already gets.
const RESERVED: [&str; 2] = ["t3-code", "t3-code-direct"];

fn name_base(name: &str) -> String {
    let mut base = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-' {
            base.push(c);
        } else if !base.ends_with('\u{0}') {
            base.push('\u{0}');
        }
    }
    let base = base.replace('\u{0}', "-");
    let base = base.trim_start_matches(|c: char| !c.is_ascii_lowercase()).trim_end_matches('-');
    let base = &base[..base.len().min(NAME_MAX)];
    if base.is_empty() { "server".into() } else { base.into() }
}

fn numbered(base: &str, number: u32) -> String {
    let room = NAME_MAX - number.to_string().len() - 1;
    format!("{}-{number}", &base[..base.len().min(room)])
}

/// A name T3 Code accepts for a server an agent calls `name`, and that nothing else has.
pub fn suggest_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = name_base(name);
    let free = |name: &String| !taken(name) && !RESERVED.contains(&name.as_str());
    if free(&base) {
        return base;
    }
    (2..).map(|number| numbered(&base, number)).find(free).unwrap_or(base)
}

/// Whether [`suggest_name`] could have picked `candidate`.
pub fn is_suggested(name: &str, candidate: &str) -> bool {
    let base = name_base(name);
    let number = candidate.rsplit_once('-').and_then(|(_, number)| number.parse::<u32>().ok());
    !RESERVED.contains(&candidate)
        && (candidate == base
            || number.is_some_and(|number| number >= 2 && candidate == numbered(&base, number)))
}

fn is_name(name: &str) -> bool {
    name.len() <= NAME_MAX
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
        && !RESERVED.contains(&name)
}

/// An argument, environment variable or header being edited.
pub struct Variable {
    pub id: u32,
    pub name: TextEdit,
    pub value: TextEdit,
    pub sensitive: bool,
    /// The name the server keeps this secret under. The value itself never comes back.
    pub saved_as: Option<String>,
}

impl Variable {
    /// A saved secret nobody replaced.
    pub fn keeps_saved(&self) -> bool {
        self.saved_as.is_some() && self.value.text.is_empty()
    }
}

#[derive(Default)]
pub struct OAuth {
    pub manual: bool,
    pub client_id: TextEdit,
    pub client_secret: TextEdit,
    pub secret_saved: bool,
    pub issuer: TextEdit,
    pub token_endpoint: TextEdit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Edit { project: Option<String> },
    Import { from: String, enabled: bool, dropped: Vec<String> },
}

pub struct Draft {
    pub mode: Mode,
    pub name: TextEdit,
    pub http: bool,
    pub command: TextEdit,
    pub args: Vec<(u32, TextEdit)>,
    saved_args: Option<Vec<String>>,
    pub url: TextEdit,
    pub variables: Vec<Variable>,
    pub eager: bool,
    /// `eager` as an edit opened, so a save leaves it alone unless it changed.
    opened_eager: Option<bool>,
    pub oauth: OAuth,
    /// The config an edit started from.
    pub previous: Option<Value>,
    next_id: u32,
    /// Problems show once a save was tried.
    pub tried: bool,
    pub saving: bool,
    /// The server went away while the form was open. Saving would add it back.
    pub removed: bool,
    pub failure: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Command,
    Url,
    ClientId,
    Issuer,
    TokenEndpoint,
    VariableName(u32),
    VariableValue(u32),
}

pub type Problem = (Field, &'static str);

const WEB_URL: &str = "Enter an http:// or https:// URL.";

impl Draft {
    pub fn add() -> Self {
        Self::of(Mode::Add, "", &Value::Null)
    }

    pub fn edit(settings: &ServerSettings, project: Option<&str>, name: &str) -> Option<Self> {
        let config = saved_config(settings, project, name)?;
        let mode = Mode::Edit { project: project.map(Into::into) };
        let mut draft = Self::of(mode, name, &config["transport"]);
        draft.eager = config["eager"]
            .as_bool()
            .unwrap_or_else(|| settings.eager_mcp_servers.iter().any(|eager| eager == name));
        draft.opened_eager = Some(draft.eager);
        draft.previous = Some(config.clone());
        Some(draft)
    }

    pub fn import(server: &AgentServer, name: &str) -> Self {
        let enabled = server.sources.iter().any(|source| source.disabled != Some(true));
        let mode = Mode::Import { from: name.into(), enabled, dropped: server.dropped.clone() };
        Self::of(mode, name, server.transport.as_ref().unwrap_or(&Value::Null))
    }

    fn of(mode: Mode, name: &str, transport: &Value) -> Self {
        let http = transport["type"] == "http";
        let oauth = &transport["oauth"];
        let mut draft = Self {
            mode,
            name: TextEdit::new(name),
            http,
            command: TextEdit::new(string(transport, "command")),
            args: Vec::new(),
            saved_args: None,
            url: TextEdit::new(string(transport, "url")),
            variables: Vec::new(),
            eager: false,
            opened_eager: None,
            oauth: OAuth {
                manual: oauth.is_object(),
                client_id: TextEdit::new(string(oauth, "clientId")),
                client_secret: TextEdit::new(string(&oauth["clientSecret"], "value")),
                secret_saved: oauth["clientSecret"]["valueRedacted"] == true,
                issuer: TextEdit::new(string(oauth, "issuer")),
                token_endpoint: TextEdit::new(string(oauth, "tokenEndpoint")),
            },
            previous: None,
            next_id: 0,
            tried: false,
            saving: false,
            removed: false,
            failure: None,
        };
        let args = list(transport, "args").iter().filter_map(Value::as_str);
        let args: Vec<String> = args.map(Into::into).collect();
        for arg in &args {
            draft.add_argument(arg);
        }
        draft.saved_args = transport.is_object().then_some(args);
        for variable in list(transport, if http { "headers" } else { "env" }) {
            let name = string(variable, "name");
            let id = draft.take_id();
            draft.variables.push(Variable {
                id,
                value: TextEdit::new(string(variable, "value")),
                sensitive: variable["sensitive"] == true,
                saved_as: (variable["valueRedacted"] == true).then(|| name.clone()),
                name: TextEdit::new(name),
            });
        }
        draft
    }

    fn take_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    pub fn add_argument(&mut self, text: &str) {
        let id = self.take_id();
        self.args.push((id, TextEdit::new(text)));
    }

    /// Puts pasted lines after `row`, one argument each. The row itself takes the first line.
    pub fn split_argument(&mut self, row: u32, text: &str) -> bool {
        let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
        let Some(at) = self.args.iter().position(|(id, _)| *id == row) else { return false };
        if lines.len() < 2 {
            return false;
        }
        let first = usize::from(self.args[at].1.text.is_empty());
        if first == 1 {
            self.args[at].1 = TextEdit::new(lines[0]);
        }
        for (offset, line) in lines[first..].iter().enumerate() {
            let id = self.take_id();
            self.args.insert(at + 1 + offset, (id, TextEdit::new(*line)));
        }
        true
    }

    pub fn add_variable(&mut self) {
        let id = self.take_id();
        self.variables.push(Variable {
            id,
            name: TextEdit::new(""),
            value: TextEdit::new(""),
            sensitive: true,
            saved_as: None,
        });
    }

    pub fn project(&self) -> Option<&str> {
        match &self.mode {
            Mode::Edit { project } => project.as_deref(),
            _ => None,
        }
    }

    /// The first thing in the way of a save. `taken` says whether another server has a name.
    pub fn problem(&self, taken: impl Fn(&str) -> bool) -> Option<Problem> {
        let name = self.name.text.trim();
        if !is_name(name) {
            return Some((
                Field::Name,
                "Use lowercase letters, digits, - and _, starting with a letter.",
            ));
        }
        if !matches!(self.mode, Mode::Edit { .. }) && taken(name) {
            return Some((Field::Name, "T3 Code already has a server with this name."));
        }
        if !self.http && self.command.text.trim().is_empty() {
            return Some((Field::Command, "Enter the command that starts the server."));
        }
        if self.http {
            let url = self.url.text.trim();
            if url.is_empty() {
                return Some((Field::Url, "Enter the server's URL."));
            }
            if !is_url_once_expanded(url) {
                return Some((Field::Url, WEB_URL));
            }
            if self.oauth.manual {
                if self.oauth.client_id.text.trim().is_empty() {
                    return Some((Field::ClientId, "Enter the client ID you registered."));
                }
                let addresses = [
                    (Field::Issuer, &self.oauth.issuer),
                    (Field::TokenEndpoint, &self.oauth.token_endpoint),
                ];
                for (field, address) in addresses {
                    let address = address.text.trim();
                    if !address.is_empty() && !is_web_url(address) {
                        return Some((field, WEB_URL));
                    }
                }
            }
        }
        let mut seen = Vec::new();
        for variable in &self.variables {
            let name = variable.name.text.trim();
            if name.is_empty() || name.contains(|c: char| c.is_whitespace() || "=:".contains(c)) {
                return Some((Field::VariableName(variable.id), "Give it a name without spaces."));
            }
            let key = if self.http { name.to_lowercase() } else { name.to_owned() };
            if seen.contains(&key) {
                return Some((
                    Field::VariableName(variable.id),
                    "This name is already used above.",
                ));
            }
            seen.push(key);
            if variable.sensitive && variable.value.text.is_empty() && !variable.keeps_saved() {
                return Some((Field::VariableValue(variable.id), "Enter a value, or remove it."));
            }
        }
        None
    }

    pub fn config(&self) -> Value {
        let server = self.name.text.trim();
        let variables = self.variables.iter().map(|variable| {
            let name = variable.name.text.trim();
            match &variable.saved_as {
                Some(saved) if variable.value.text.is_empty() => {
                    let mut kept =
                        json!({"name": name, "value": "", "sensitive": true, "valueRedacted": true});
                    // Tells the server where the secret was kept, so a rename moves it.
                    if saved != name {
                        kept["storedAs"] = json!({"server": server, "variable": saved});
                    }
                    kept
                }
                _ => json!({"name": name, "value": variable.value.text,
                    "sensitive": variable.sensitive}),
            }
        });
        let variables: Vec<Value> = variables.collect();
        let transport = if self.http {
            let mut transport =
                json!({"type": "http", "url": self.url.text.trim(), "headers": variables});
            if let Some(oauth) = self.oauth_config() {
                transport["oauth"] = oauth;
            }
            transport
        } else {
            json!({"type": "stdio", "command": self.command.text.trim(),
                "args": self.arguments(), "env": variables})
        };
        let enabled = match &self.mode {
            Mode::Add => true,
            Mode::Import { enabled, .. } => *enabled,
            Mode::Edit { .. } => self.previous.as_ref().is_none_or(|p| p["enabled"] != false),
        };
        json!({"enabled": enabled, "transport": transport})
    }

    fn oauth_config(&self) -> Option<Value> {
        let oauth = &self.oauth;
        let client = oauth.client_id.text.trim();
        if !oauth.manual || client.is_empty() {
            return None;
        }
        let mut config = Map::from_iter([("clientId".to_owned(), json!(client))]);
        for (key, edit) in [("issuer", &oauth.issuer), ("tokenEndpoint", &oauth.token_endpoint)] {
            if !edit.text.trim().is_empty() {
                config.insert(key.into(), json!(edit.text.trim()));
            }
        }
        if !oauth.client_secret.text.is_empty() {
            let secret = json!({"value": oauth.client_secret.text, "sensitive": true});
            config.insert("clientSecret".into(), secret);
        } else if oauth.secret_saved {
            let kept = json!({"value": "", "sensitive": true, "valueRedacted": true});
            config.insert("clientSecret".into(), kept);
        }
        Some(Value::Object(config))
    }

    /// Blank rows are not arguments, but a saved server may have an empty one.
    fn arguments(&self) -> Vec<String> {
        let rows: Vec<String> = self.args.iter().map(|(_, arg)| arg.text.to_string()).collect();
        match &self.saved_args {
            Some(saved) if *saved == rows => rows,
            _ => rows.into_iter().filter(|arg| !arg.trim().is_empty()).collect(),
        }
    }

    /// The settings patch that saves this. `can_set_startup` is false while a policy decides it,
    /// since the server would refuse everything else with it.
    pub fn patch(&self, can_set_startup: bool) -> Value {
        let name = self.name.text.trim();
        let mut config = self.config();
        let startup = can_set_startup && !self.http && self.opened_eager != Some(self.eager);
        if let Some(project) = self.project() {
            if startup {
                config["eager"] = json!(self.eager);
            }
            return json!({"setProjectMcpServer":
                {"projectId": project, "name": name, "server": config}});
        }
        let mut patch = json!({"mcpServers": {name: config}});
        if startup {
            patch["setMcpServerEager"] = json!({"name": name, "eager": self.eager});
        }
        patch
    }

    /// A sign-in belongs to an address, so one that changes has to be signed out of first.
    pub fn leaves_address(&self) -> bool {
        let Some(previous) = self.previous.as_ref().map(|p| &p["transport"]) else { return false };
        previous["type"] == "http"
            && (!self.http || previous["url"].as_str() != Some(self.url.text.trim()))
    }

    /// Everything typed here that must not be repeated in an error.
    pub fn secrets(&self) -> Vec<String> {
        let variables = self.variables.iter().filter(|variable| variable.sensitive);
        let values = variables.map(|variable| variable.value.text.to_string());
        values.chain([self.oauth.client_secret.text.to_string()]).collect()
    }
}

/// `${NAME}`, `${env:NAME}` and `${NAME:-default}` at the start of `text`, as its length.
fn reference(text: &str) -> Option<usize> {
    let inner = text.strip_prefix("${")?;
    let end = inner.find('}')?;
    let name = inner[..end].strip_prefix("env:").unwrap_or(&inner[..end]);
    let name = name.split_once(":-").map_or(name, |(name, _)| name);
    let valid = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    valid.then_some(end + 3)
}

fn is_url_once_expanded(url: &str) -> bool {
    if reference(url).is_some() {
        return true;
    }
    let (mut filled, mut rest) = (String::new(), url);
    while let Some(at) = rest.find("${") {
        filled.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(length) = reference(rest) else { break };
        // A port has to be a number.
        let port = filled.trim_end_matches(|c: char| c.is_ascii_digit()).ends_with(':');
        filled.push(if port { '0' } else { 'x' });
        rest = &rest[length..];
    }
    filled.push_str(rest);
    is_web_url(&filled)
}

pub fn is_web_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let (host, port) = match host.rsplit_once(':') {
        Some((host, port)) if !port.contains(']') => (host, port),
        _ => (host, ""),
    };
    !host.is_empty()
        && !host.contains(|c: char| c.is_whitespace() || "<>\"{}|\\^`%".contains(c))
        && port.chars().all(|c| c.is_ascii_digit())
        && (port.is_empty() || port.parse::<u16>().is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio() -> Draft {
        let mut draft = Draft::add();
        draft.name = TextEdit::new("docs");
        draft.command = TextEdit::new("npx");
        draft
    }

    #[test]
    fn names_are_made_to_fit_and_kept_apart() {
        assert_eq!(suggest_name("Chrome DevTools!", |_| false), "chrome-devtools");
        assert_eq!(suggest_name("42", |_| false), "server");
        assert_eq!(suggest_name("t3-code", |_| false), "t3-code-2");
        assert_eq!(suggest_name("docs", |name| ["docs", "docs-2"].contains(&name)), "docs-3");
        let long = "a".repeat(60);
        assert_eq!(suggest_name(&long, |name| name.len() == 48 && !name.contains('-')).len(), 48);
        assert!(is_suggested("Docs", "docs-3") && !is_suggested("Docs", "docs-1"));
    }

    #[test]
    fn references_may_stand_in_for_any_part_of_an_address() {
        for url in ["https://a.test/mcp", "${BASE}/mcp", "http://${env:HOST}:${PORT:-80}/x"] {
            assert!(is_url_once_expanded(url), "{url}");
        }
        for url in ["a.test/mcp", "ftp://a.test", "https://", "http://a:${not a name}/"] {
            assert!(!is_url_once_expanded(url), "{url}");
        }
    }

    #[test]
    fn a_secret_left_alone_is_kept_and_follows_a_rename() {
        let mcp_servers = Map::from_iter([(
            "docs".to_owned(),
            json!({"enabled": false, "transport": {"type": "http", "url": "https://a.test",
                "headers": [{"name": "Old", "value": "", "sensitive": true, "valueRedacted": true}]}}),
        )]);
        let settings = ServerSettings { mcp_servers, ..ServerSettings::default() };
        let mut draft = Draft::edit(&settings, None, "docs").unwrap();
        draft.variables[0].name = TextEdit::new("New");
        assert_eq!(draft.problem(|_| true), None);
        assert!(!draft.leaves_address());
        assert_eq!(
            draft.patch(true),
            json!({"mcpServers": {"docs": {"enabled": false, "transport": {"type": "http",
                "url": "https://a.test", "headers": [{"name": "New", "value": "", "sensitive": true,
                "valueRedacted": true, "storedAs": {"server": "docs", "variable": "Old"}}]}}}})
        );
        draft.url = TextEdit::new("https://b.test");
        assert!(draft.leaves_address());
    }

    #[test]
    fn a_new_secret_needs_a_value_and_header_names_ignore_case() {
        let mut draft = stdio();
        draft.add_variable();
        let id = draft.variables[0].id;
        assert_eq!(draft.problem(|_| false).unwrap().0, Field::VariableName(id));
        draft.variables[0].name = TextEdit::new("KEY");
        assert_eq!(draft.problem(|_| false).unwrap().0, Field::VariableValue(id));
        draft.variables[0].value = TextEdit::new("x");
        draft.add_variable();
        let second = draft.variables[1].id;
        draft.variables[1].name = TextEdit::new("key");
        draft.variables[1].value = TextEdit::new("y");
        assert_eq!(draft.problem(|_| false), None);
        draft.http = true;
        draft.url = TextEdit::new("https://a.test");
        assert_eq!(draft.problem(|_| false).unwrap().0, Field::VariableName(second));
    }

    #[test]
    fn pasted_lines_become_arguments_and_blank_rows_are_dropped() {
        let mut draft = stdio();
        draft.add_argument("");
        let row = draft.args[0].0;
        assert!(draft.split_argument(row, "-y\n\n@scope/server\n"));
        draft.add_argument("  ");
        assert_eq!(draft.config()["transport"]["args"], json!(["-y", "@scope/server"]));
    }
}
