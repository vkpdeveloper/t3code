//! The provider accounts a project can use: whether each is on, ready or hidden, and what it is
//! called.

use serde_json::Value;
use t3_prefs::server::{AuthStatus, ProviderStatus, ServerProvider, ServerSettings};

/// Written on a thread that has no provider at all.
pub const NO_PROVIDER: &str = "t3code_no_provider";

/// Drivers whose models are listed by the agent itself while it runs. A saved model can be missing
/// from the list for a while without being wrong.
const RUNTIME_CATALOG: [&str; 7] =
    ["codex", "opencode", "antigravity", "cursor", "githubCopilot", "pi", "acpRegistry"];

/// Drivers that are off until the user turns them on.
const OFF_BY_DEFAULT: [&str; 8] =
    ["cursor", "githubCopilot", "fx", "kiro", "muse", "pi", "opencode", "antigravity"];

/// One provider account.
#[derive(Clone, Debug)]
pub struct Entry<'a> {
    pub it: &'a ServerProvider,
    pub name: String,
    /// Turned on in the settings of the project, or of the server.
    pub enabled: bool,
}

impl<'a> Entry<'a> {
    pub fn id(&self) -> &'a str {
        &self.it.instance_id
    }

    pub fn driver(&self) -> &'a str {
        &self.it.driver
    }

    pub fn is_default(&self) -> bool {
        self.it.instance_id == self.it.driver
    }

    /// The server can run it at all.
    pub fn is_available(&self) -> bool {
        self.it.availability.as_deref() != Some("unavailable")
    }

    pub fn is_usable(&self) -> bool {
        self.enabled && self.is_available()
    }

    /// Accounts of one group can carry on each other's conversations.
    pub fn group(&self) -> Option<&'a str> {
        self.it.rest.get("continuation")?.get("groupKey")?.as_str()
    }

    pub fn lists_at_runtime(&self) -> bool {
        lists_at_runtime(self.driver())
    }

    fn sub_providers(&self) -> impl Iterator<Item = SubProvider<'a>> {
        let listed = self.it.rest.get("subProviders").and_then(Value::as_array);
        listed.into_iter().flatten().filter_map(|it| {
            Some(SubProvider {
                name: it.get("name")?.as_str()?,
                unavailable: it.get("unavailableReason").and_then(Value::as_str),
            })
        })
    }

    /// The services behind an agent that offers several, as OpenCode does.
    pub fn services(&self) -> Vec<SubProvider<'a>> {
        self.sub_providers().collect()
    }

    pub fn is_healthy(&self) -> bool {
        let works = |name: &str| {
            self.sub_providers().any(|sub| sub.name == name && sub.unavailable.is_none())
        };
        self.is_usable()
            && match self.it.status {
                ProviderStatus::Ready => true,
                ProviderStatus::Warning => {
                    self.it.models.iter().any(|it| it.sub_provider.as_deref().is_some_and(works))
                }
                ProviderStatus::Error | ProviderStatus::Disabled => false,
            }
    }

    /// Its models can be picked now, perhaps from a list kept from before a hiccup.
    pub fn is_ready(&self) -> bool {
        if self.is_healthy() {
            return true;
        }
        if !self.is_usable() || self.sub_providers().next().is_some() {
            return false;
        }
        self.it.rest.get("modelsRetained").and_then(Value::as_bool) == Some(true)
            || self.it.status == ProviderStatus::Warning
                && self.it.installed
                && self.it.auth.status == AuthStatus::Authenticated
                && !self.it.models.is_empty()
    }

    /// The settings page can install it or sign it in.
    pub fn has_setup(&self) -> bool {
        let can = |what: &str| {
            let setup = self.it.rest.get("setup");
            setup.and_then(|setup| setup.get(what)).and_then(Value::as_bool) == Some(true)
        };
        self.driver() == "antigravity" || can("canAuthenticate") || can("canInstall")
    }

    /// The account's colour as `0xRRGGBB`.
    pub fn accent(&self) -> Option<u32> {
        let hex = self.it.accent_color.as_deref()?.trim().strip_prefix('#')?;
        (hex.len() == 6).then(|| u32::from_str_radix(hex, 16).ok())?
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SubProvider<'a> {
    pub name: &'a str,
    pub unavailable: Option<&'a str>,
}

pub fn lists_at_runtime(driver: &str) -> bool {
    RUNTIME_CATALOG.contains(&driver)
}

/// Accounts of one driver together, its main one first.
pub fn entries<'a>(
    settings: &ServerSettings,
    project: Option<&str>,
    providers: &'a [ServerProvider],
) -> Vec<Entry<'a>> {
    let mut drivers: Vec<&str> = Vec::new();
    for provider in providers {
        if !drivers.contains(&provider.driver.as_str()) {
            drivers.push(&provider.driver);
        }
    }
    let mut entries: Vec<Entry> = providers
        .iter()
        .map(|it| Entry { name: name(it), enabled: is_enabled(settings, project, it), it })
        .collect();
    entries.sort_by_key(|entry| {
        (drivers.iter().position(|driver| *driver == entry.driver()), !entry.is_default())
    });
    entries
}

pub fn is_enabled(
    settings: &ServerSettings,
    project: Option<&str>,
    provider: &ServerProvider,
) -> bool {
    let id = provider.instance_id.as_str();
    let configured = settings.provider_instances.get(id);
    let in_project = || {
        let overrides = settings.project_settings_overrides.get(project?)?;
        overrides.get("providerInstances")?.get(id)?.get("enabled")?.as_bool()
    };
    let in_config =
        configured.and_then(|it| it.config.as_ref()?.get("enabled").and_then(Value::as_bool));
    let own = configured.and_then(|it| it.enabled);
    let is_off = own == Some(false) || in_config == Some(false);

    // The old Grok driver is retired, except on a server that still runs it.
    let old_grok_runs = provider.driver == "grok"
        && provider.enabled
        && provider.installed
        && provider.availability.as_deref() != Some("unavailable")
        && provider.auth.status != AuthStatus::Unauthenticated;
    if old_grok_runs {
        return in_project().unwrap_or(!is_off);
    }
    if configured.is_some_and(|it| it.driver == "grok") {
        return false;
    }
    in_project().unwrap_or_else(|| match configured {
        Some(it) => {
            let default = !OFF_BY_DEFAULT.contains(&it.driver.as_str());
            !is_off && own.or(in_config).unwrap_or(default)
        }
        None => matches!(id, "codex" | "claudeAgent"),
    })
}

fn name(provider: &ServerProvider) -> String {
    let kind = kind_label(&provider.driver);
    let given = provider.display_name.as_deref().map(str::trim).filter(|name| !name.is_empty());
    match given {
        Some(name) if name != kind => name.to_owned(),
        _ if provider.instance_id != provider.driver => humanize(&provider.instance_id),
        _ => kind,
    }
}

/// What an agent is called, by its driver kind.
pub fn kind_label(driver: &str) -> String {
    let known = match driver {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "cursor" => "Grok Build",
        "grok" => "Grok Build (legacy ACP)",
        "fx" => "fx",
        "githubCopilot" => "GitHub Copilot",
        "kiro" => "Kiro",
        "muse" => "Muse Code",
        "acpRegistry" => "ACP Registry",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        _ => return humanize(driver),
    };
    known.to_owned()
}

/// `codex_personal` and `codexPersonal` both read "Codex Personal".
fn humanize(id: &str) -> String {
    words(id)
        .iter()
        .map(|word| {
            let mut letters = word.chars();
            let first = letters.next().into_iter().flat_map(char::to_uppercase);
            first.chain(letters).collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Splits at punctuation, spaces and the humps of camel case.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut after_lower = false;
    let mut open = false;
    for letter in text.chars() {
        if !letter.is_alphanumeric() {
            open = false;
            continue;
        }
        if !open || after_lower && letter.is_uppercase() {
            words.push(String::new());
            open = true;
        }
        words.last_mut().expect("just pushed").push(letter);
        after_lower = letter.is_lowercase() || letter.is_ascii_digit();
    }
    words
}

/// Two letters that tell accounts of one agent apart, or none when the icon says enough.
pub fn badge(entries: &[Entry], entry: &Entry) -> Option<String> {
    let siblings: Vec<&Entry> = entries
        .iter()
        .filter(|it| it.driver() == entry.driver() && (it.enabled || !entry.enabled))
        .collect();
    if entry.accent().is_none() && siblings.len() < 2 {
        return None;
    }
    let names: Vec<Vec<String>> = siblings.iter().map(|it| words(&it.name)).collect();
    let mut taken: Vec<String> = Vec::new();
    for (index, sibling) in siblings.iter().enumerate() {
        let picked = initials(&names, index, &taken);
        if sibling.id() == entry.id() {
            return Some(picked);
        }
        taken.push(picked);
    }
    Some(initials(&[words(&entry.name)], 0, &[]))
}

/// The usual initials, or ones from the words only this name has when another has the same.
fn initials(names: &[Vec<String>], index: usize, taken: &[String]) -> String {
    let own = &names[index];
    let plain = letters(own);
    let clashes = names.iter().enumerate().any(|(at, it)| at != index && letters(it) == plain);
    if !clashes && !taken.contains(&plain) {
        return plain;
    }
    let shared = own
        .iter()
        .enumerate()
        .take_while(|(at, word)| names.iter().all(|name| name.get(*at) == Some(word)))
        .count();
    let rest = &own[shared.min(own.len())..];
    let first = |word: Option<&String>| word.and_then(|word| word.chars().next());
    let mixed: String = first(own.first())
        .into_iter()
        .chain(first(rest.first()))
        .flat_map(char::to_uppercase)
        .collect();
    let choices = [letters(rest), mixed];
    choices
        .into_iter()
        .find(|it| !it.is_empty() && !taken.contains(it) && *it != plain)
        .unwrap_or(plain)
}

fn letters(words: &[String]) -> String {
    let picked: String = match words {
        [] => String::new(),
        [word] => word.chars().take(2).collect(),
        [first, second, ..] => first.chars().take(1).chain(second.chars().take(1)).collect(),
    };
    picked.to_uppercase()
}
