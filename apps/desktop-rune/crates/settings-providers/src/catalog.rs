//! The agents this app knows how to set up, and the settings each one takes. Mirrors
//! `providerDriverMeta.ts` and the driver settings in `packages/contracts/src/settings.ts`.
//! Strings are message sources: translate them where they are shown.

use serde_json::{Map, Value};

pub struct Driver {
    pub id: &'static str,
    pub label: &'static str,
    /// Shown before "More agents" when adding a provider.
    pub featured: bool,
    pub badge: Option<&'static str>,
    pub fields: &'static [Field],
    pub environment: &'static [EnvironmentField],
}

pub struct Field {
    pub key: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub placeholder: &'static str,
    pub kind: FieldKind,
    /// Saved as an empty string instead of being left out.
    pub keep_empty: bool,
    /// Shown only while another field has one of these values.
    pub when: Option<(&'static str, &'static [&'static str])>,
    pub accepts: fn(&str) -> bool,
}

#[derive(Clone, Copy, PartialEq)]
pub enum FieldKind {
    Text,
    Secret,
    /// The first choice is what an unset field means.
    Choice(&'static [(&'static str, &'static str)]),
}

/// A variable of the instance's environment with its own row.
pub struct EnvironmentField {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub placeholder: &'static str,
}

const fn field(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    placeholder: &'static str,
) -> Field {
    Field {
        key,
        title,
        description,
        placeholder,
        kind: FieldKind::Text,
        keep_empty: false,
        when: None,
        accepts: |_| true,
    }
}

const fn launch_arguments(description: &'static str, placeholder: &'static str) -> Field {
    let base = field("launchArgs", "Launch arguments", description, placeholder);
    Field { accepts: quotes_close, ..base }
}

const fn choice(
    key: &'static str,
    title: &'static str,
    description: &'static str,
    choices: &'static [(&'static str, &'static str)],
) -> Field {
    Field { kind: FieldKind::Choice(choices), ..field(key, title, description, "") }
}

const PAID_BY_KEY: &[&str] = &["gemini-api-key", "agent-platform"];
const ON_GOOGLE_CLOUD: &[&str] = &["oauth-business", "agent-platform"];

const CODEX: &[Field] = &[
    field("binaryPath", "Command", "Program to run, as a name or a full path.", "codex"),
    field(
        "homePath",
        "Config folder",
        "Where Codex keeps its settings, sign-in and sessions. Sets CODEX_HOME.",
        "~/.codex",
    ),
    field(
        "shadowHomePath",
        "Account folder",
        "Separate sign-in for a second account.",
        "~/.codex-t3/personal",
    ),
    launch_arguments("Extra arguments for codex app-server.", ""),
];

const CLAUDE: &[Field] = &[
    field("binaryPath", "Command", "Program to run, as a name or a full path.", "claude"),
    field(
        "homePath",
        "Config folder",
        "Where Claude keeps its settings, sign-in and sessions. Sets CLAUDE_CONFIG_DIR.",
        "~/.claude",
    ),
    Field {
        accepts: compact_window,
        ..field(
            "autoCompactWindow",
            "Auto-compact after",
            "From 100,000 to 1,000,000 tokens.",
            "e.g. 300000",
        )
    },
    choice(
        "idleCompaction",
        "Compact idle threads",
        "For idle threads over 200,000 tokens.",
        &[
            ("default", "Use default"),
            ("onReturn", "When you return"),
            ("beforeCacheExpires", "Before the cache expires (beta)"),
            ("off", "Never"),
        ],
    ),
    launch_arguments("Extra arguments for claude.", "e.g. --chrome"),
];

const OPENCODE: &[Field] = &[
    field("binaryPath", "Command", "Program to run, as a name or a full path.", "opencode"),
    field(
        "serverUrl",
        "Server URL",
        "Leave empty and T3 Code starts one.",
        "http://127.0.0.1:4096",
    ),
    Field {
        kind: FieldKind::Secret,
        ..field(
            "serverPassword",
            "Server password",
            "Only if that server asks for one.",
            "Optional",
        )
    },
];

const ANTIGRAVITY: &[Field] = &[
    choice(
        "authMethod",
        "Sign-in method",
        "API key and Agent Platform charge per use.",
        &[
            ("oauth-personal", "Google account"),
            ("oauth-business", "Gemini Enterprise"),
            ("gemini-api-key", "Gemini API key"),
            ("agent-platform", "Agent Platform (Vertex AI)"),
        ],
    ),
    Field {
        kind: FieldKind::Secret,
        when: Some(("authMethod", PAID_BY_KEY)),
        ..field("apiKey", "API key", "Gemini or Vertex AI express key.", "Optional")
    },
    Field {
        when: Some(("authMethod", ON_GOOGLE_CLOUD)),
        ..field(
            "gcpProject",
            "Google Cloud project",
            "The project's ID, not its name.",
            "my-project-id",
        )
    },
    Field {
        when: Some(("authMethod", ON_GOOGLE_CLOUD)),
        ..field(
            "gcpLocation",
            "Google Cloud region",
            "Needed together with the project.",
            "us-central1",
        )
    },
    Field {
        keep_empty: true,
        ..field("binaryPath", "Command", "Program to run, as a name or a full path.", "Automatic")
    },
];

const ACP: &[Field] = &[
    choice(
        "source",
        "Agent source",
        "",
        &[("registry", "ACP Registry"), ("local", "Local command")],
    ),
    Field {
        keep_empty: true,
        when: Some(("source", &["registry"])),
        ..field("agentId", "Agent ID", "From the ACP Registry, such as devin.", "devin")
    },
    Field {
        when: Some(("source", &["registry"])),
        ..field(
            "commandPath",
            "Command",
            "Runs instead of the registry's program.",
            "Registry default",
        )
    },
    Field {
        when: Some(("source", &["local"])),
        ..field("commandPath", "Command", "Program to run, as a name or a full path.", "e.g. dsh")
    },
    Field {
        when: Some(("source", &["registry"])),
        ..field(
            "authMethodId",
            "Sign-in method",
            "ID of a sign-in method the agent offers.",
            "auto",
        )
    },
];

/// In the order the page lists them.
pub const DRIVERS: &[Driver] = &[
    Driver { fields: CODEX, ..driver("codex", "Codex") },
    Driver { fields: CLAUDE, ..driver("claudeAgent", "Claude") },
    Driver {
        environment: &[EnvironmentField {
            name: "CURSOR_API_KEY",
            title: "Grok Build API key",
            description: "Sign in, or use an API key.",
            placeholder: "Paste API key",
        }],
        ..driver("cursor", "Grok Build")
    },
    Driver {
        featured: false,
        fields: &[field(
            "binaryPath",
            "Command",
            "Program to run, as a name or a full path.",
            "fx",
        )],
        ..driver("fx", "fx")
    },
    Driver { fields: OPENCODE, ..driver("opencode", "OpenCode") },
    Driver { fields: ANTIGRAVITY, ..driver("antigravity", "Antigravity") },
    Driver {
        featured: false,
        badge: Some("Early Access"),
        fields: &[field(
            "binaryPath",
            "Command",
            "Program to run, as a name or a full path.",
            "kiro-cli",
        )],
        environment: &[EnvironmentField {
            name: "KIRO_API_KEY",
            title: "Kiro API key",
            description: "Needs Kiro Pro or higher.",
            placeholder: "Paste API key",
        }],
        ..driver("kiro", "Kiro")
    },
    Driver {
        fields: &[field(
            "binaryPath",
            "Command",
            "Program to run, as a name or a full path.",
            "copilot",
        )],
        environment: &[EnvironmentField {
            name: "COPILOT_GITHUB_TOKEN",
            title: "GitHub token",
            description: "Sign in, or use a GitHub token.",
            placeholder: "Paste token",
        }],
        ..driver(COPILOT, "GitHub Copilot")
    },
    Driver {
        fields: &[field(
            "binaryPath",
            "Command",
            "Program to run, as a name or a full path.",
            "muse",
        )],
        ..driver("muse", "Muse Code")
    },
    Driver {
        fields: &[
            field("binaryPath", "Command", "Program to run, as a name or a full path.", "pi"),
            launch_arguments("Extra arguments for pi --mode rpc.", ""),
        ],
        ..driver("pi", "Pi")
    },
    Driver { fields: ACP, ..driver(ACP_REGISTRY, "ACP Registry") },
];

pub const ACP_REGISTRY: &str = "acpRegistry";
/// Not every server can run it.
pub const COPILOT: &str = "githubCopilot";

const fn driver(id: &'static str, label: &'static str) -> Driver {
    Driver { id, label, featured: true, badge: None, fields: &[], environment: &[] }
}

pub fn find(id: &str) -> Option<&'static Driver> {
    DRIVERS.iter().find(|driver| driver.id == id)
}

/// Registry agents that already have a driver of their own.
pub fn is_built_in_agent(agent: &str) -> bool {
    ["cursor", "github-copilot-cli", "grok-build", "opencode", "opencode-v2", "pi-acp"]
        .contains(&agent)
}

/// The value a field has now; an unset choice is its first one.
pub fn field_value<'a>(
    fields: &[Field],
    config: Option<&'a Map<String, Value>>,
    key: &str,
) -> &'a str {
    if let Some(value) = config.and_then(|config| config.get(key)).and_then(Value::as_str)
        && !value.is_empty()
    {
        return value;
    }
    match fields.iter().find(|field| field.key == key).map(|field| field.kind) {
        Some(FieldKind::Choice(choices)) => choices.first().map_or("", |choice| choice.0),
        _ => "",
    }
}

pub fn is_visible(fields: &[Field], field: &Field, config: Option<&Map<String, Value>>) -> bool {
    field.when.is_none_or(|(key, values)| values.contains(&field_value(fields, config, key)))
}

/// Saves a field the way the server expects it: empty and default values are left out.
pub fn store(field: &Field, config: &mut Map<String, Value>, value: Value) {
    let first = match field.kind {
        FieldKind::Choice(choices) => choices.first().map(|choice| choice.0),
        _ => None,
    };
    let empty = value.as_str().is_some_and(|text| text.is_empty() || Some(text) == first);
    if !empty {
        config.insert(field.key.into(), value);
    } else if field.keep_empty {
        config.insert(field.key.into(), "".into());
    } else {
        config.remove(field.key);
    }
}

fn compact_window(value: &str) -> bool {
    value.is_empty()
        || value.parse::<u32>().is_ok_and(|tokens| (100_000..=1_000_000).contains(&tokens))
}

fn quotes_close(value: &str) -> bool {
    let mut quote = None;
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        match (quote, character) {
            (None | Some('"'), '\\') if characters.next().is_none() => return false,
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), close) if open == close => quote = None,
            _ => {}
        }
    }
    quote.is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_and_default_values_are_left_out() {
        let claude = find("claudeAgent").unwrap().fields;
        let idle = claude.iter().find(|field| field.key == "idleCompaction").unwrap();
        let mut config = Map::new();
        store(idle, &mut config, "off".into());
        assert_eq!(field_value(claude, Some(&config), "idleCompaction"), "off");
        store(idle, &mut config, "default".into());
        assert!(config.is_empty());
        assert_eq!(field_value(claude, Some(&config), "idleCompaction"), "default");
    }

    #[test]
    fn fields_follow_the_sign_in_method() {
        let fields = find("antigravity").unwrap().fields;
        let shown = |method: &str| -> Vec<&str> {
            let config = serde_json::json!({ "authMethod": method });
            let config = config.as_object();
            fields.iter().filter(|f| is_visible(fields, f, config)).map(|f| f.key).collect()
        };
        assert_eq!(shown(""), ["authMethod", "binaryPath"]);
        assert_eq!(shown("gemini-api-key"), ["authMethod", "apiKey", "binaryPath"]);
        assert_eq!(
            shown("oauth-business"),
            ["authMethod", "gcpProject", "gcpLocation", "binaryPath"]
        );
    }

    #[test]
    fn launch_arguments_need_closed_quotes() {
        assert!(quotes_close(r#"--flag "two words" 'it"s' \""#));
        assert!(!quotes_close(r#"--flag "open"#));
    }
}
