//! The agents this app knows how to set up, and the settings each one takes. Mirrors
//! `providerDriverMeta.ts` and the driver settings in `packages/contracts/src/settings.ts`.
//! Strings are message sources: translate them where they are shown.

use serde_json::{Map, Value};

pub struct Driver {
    pub id: &'static str,
    pub label: &'static str,
    /// Shown before "Show more" when adding a provider.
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
    field("binaryPath", "Binary path", "Path to the Codex binary used by this instance.", "codex"),
    field("homePath", "CODEX_HOME path", "Custom Codex home and config directory.", "~/.codex"),
    field(
        "shadowHomePath",
        "Shadow home path",
        "Account-specific Codex home. Keeps auth.json separate while sharing state from CODEX_HOME.",
        "~/.codex-t3/personal",
    ),
    launch_arguments("Additional CLI arguments passed to codex app-server on session start.", ""),
];

const CLAUDE: &[Field] = &[
    field(
        "binaryPath",
        "Binary path",
        "Path to the Claude binary used by this instance.",
        "claude",
    ),
    field(
        "homePath",
        "CLAUDE_CONFIG_DIR path",
        "Custom Claude home and config directory. Keeps .claude.json and .claude separate.",
        "~/.claude",
    ),
    Field {
        accepts: compact_window,
        ..field(
            "autoCompactWindow",
            "Auto-compact after",
            "Compact after 100,000 to 1,000,000 tokens. Leave empty to use Claude's default.",
            "e.g. 300000",
        )
    },
    choice(
        "idleCompaction",
        "Compact idle threads",
        "When to compact an idle thread over 200,000 tokens: after you return, just before its \
         prompt cache expires, or never. Overrides the default in Providers > Advanced.",
        &[
            ("default", "Use default"),
            ("onReturn", "When you return"),
            ("beforeCacheExpires", "Before the cache expires (beta)"),
            ("off", "Never"),
        ],
    ),
    launch_arguments("Additional CLI arguments passed on session start.", "e.g. --chrome"),
];

const OPENCODE: &[Field] = &[
    field("binaryPath", "Binary path", "Path to the OpenCode binary.", "opencode"),
    field(
        "serverUrl",
        "Server URL",
        "Leave blank to let T3 Code spawn the server when needed.",
        "http://127.0.0.1:4096",
    ),
    Field {
        kind: FieldKind::Secret,
        ..field("serverPassword", "Server password", "Stored separately on the host.", "Optional")
    },
];

const ANTIGRAVITY: &[Field] = &[
    choice(
        "authMethod",
        "Sign-in method",
        "Google account and Gemini Enterprise use your existing plan. Gemini API key and Agent \
         Platform charge per use to your key or Google Cloud project.",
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
        ..field(
            "apiKey",
            "API key",
            "Gemini or Vertex AI express key. Stored separately on the host.",
            "Optional",
        )
    },
    Field {
        when: Some(("authMethod", ON_GOOGLE_CLOUD)),
        ..field(
            "gcpProject",
            "GCP project",
            "Required for Gemini Enterprise. Agent Platform uses it when no API key is set.",
            "my-project-id",
        )
    },
    Field {
        when: Some(("authMethod", ON_GOOGLE_CLOUD)),
        ..field(
            "gcpLocation",
            "GCP location",
            "Region for Gemini Enterprise or Agent Platform.",
            "us-central1",
        )
    },
    Field {
        keep_empty: true,
        ..field(
            "binaryPath",
            "Binary path",
            "Custom ACP executable. Leave empty to select automatically.",
            "Automatic",
        )
    },
];

const ACP: &[Field] = &[
    choice("source", "ACP source", "", &[("registry", "ACP Registry"), ("local", "Local command")]),
    Field {
        keep_empty: true,
        when: Some(("source", &["registry"])),
        ..field(
            "agentId",
            "Registry agent ID",
            "Agent identifier from the official ACP Registry, for example 'devin'.",
            "devin",
        )
    },
    Field {
        when: Some(("source", &["registry"])),
        ..field(
            "commandPath",
            "Executable override",
            "Executable on this environment. For registry agents, this overrides the distribution \
             executable while keeping its arguments and environment.",
            "Registry default",
        )
    },
    Field {
        when: Some(("source", &["local"])),
        ..field(
            "commandPath",
            "Executable",
            "Executable name or path on this environment.",
            "e.g. dsh",
        )
    },
    Field {
        when: Some(("source", &["registry"])),
        ..field(
            "authMethodId",
            "Authentication method",
            "Optional ACP authentication method ID. By default, the first agent-managed method is \
             selected.",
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
            description: "Optional. Overrides browser sign-in for this provider.",
            placeholder: "Paste API key",
        }],
        ..driver("cursor", "Grok Build")
    },
    Driver {
        featured: false,
        fields: &[field(
            "binaryPath",
            "Binary path",
            "Path to the fx binary. All fx instances on this machine share its fx login.",
            "fx",
        )],
        ..driver("fx", "fx")
    },
    Driver { fields: OPENCODE, ..driver("opencode", "OpenCode") },
    Driver { fields: ANTIGRAVITY, ..driver("antigravity", "Antigravity") },
    Driver {
        featured: false,
        badge: Some("Early Access"),
        fields: &[field("binaryPath", "Binary path", "Path to the Kiro CLI binary.", "kiro-cli")],
        environment: &[EnvironmentField {
            name: "KIRO_API_KEY",
            title: "Kiro API key",
            description: "Optional. Signs in without `kiro-cli login` (Kiro Pro and above).",
            placeholder: "Paste API key",
        }],
        ..driver("kiro", "Kiro")
    },
    Driver {
        fields: &[field(
            "binaryPath",
            "Binary path",
            "Path to the Muse Code binary on this environment. Sign in with muse login on that host.",
            "muse",
        )],
        ..driver("muse", "Muse Code")
    },
    Driver {
        fields: &[
            field("binaryPath", "Binary path", "Path to the Pi coding agent binary.", "pi"),
            launch_arguments(
                "Additional CLI arguments passed to pi --mode rpc on session start.",
                "",
            ),
        ],
        ..driver("pi", "Pi")
    },
    Driver { fields: ACP, ..driver(ACP_REGISTRY, "ACP Registry") },
];

pub const ACP_REGISTRY: &str = "acpRegistry";

const fn driver(id: &'static str, label: &'static str) -> Driver {
    Driver { id, label, featured: true, badge: None, fields: &[], environment: &[] }
}

pub fn find(id: &str) -> Option<&'static Driver> {
    DRIVERS.iter().find(|driver| driver.id == id)
}

/// Registry agents that already have a driver of their own.
pub fn is_built_in_agent(agent: &str) -> bool {
    ["cursor", "grok-build", "opencode", "opencode-v2", "pi-acp"].contains(&agent)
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
