//! Search over every setting in the app.

mod data;

use std::collections::HashSet;
use std::sync::LazyLock;

use t3_core::App;
use t3_prefs::{keys, server, t};

use crate::scope::Kind;
use crate::sections;

pub use data::ENTRIES;

/// The target a setting can be changed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Environment,
    EnvironmentDefaults,
    ProjectDefaults,
    Project,
    Connections,
}

impl Scope {
    /// Whether the setting can be changed while `kind` is selected.
    pub fn allows(self, kind: Kind) -> bool {
        match self {
            Scope::Connections => true,
            Scope::Environment => kind == Kind::Environment,
            Scope::Project => matches!(kind, Kind::Project | Kind::Checkout),
            Scope::EnvironmentDefaults => matches!(kind, Kind::Environment | Kind::All),
            Scope::ProjectDefaults => kind != Kind::Unavailable,
        }
    }
}

/// What has to exist for a setting to have a row.
pub mod needs {
    pub const ENVIRONMENT: u32 = 1;
    pub const PRIMARY: u32 = 1 << 1;
    pub const SECRETS: u32 = 1 << 2;
    pub const FAST_CHECKOUT: u32 = 1 << 3;
    pub const DELETE_TOOL_CALLS: u32 = 1 << 4;
    pub const AGENT_FEEDBACK: u32 = 1 << 5;
    pub const TEXT_GENERATORS: u32 = 1 << 6;
    pub const CONNECTED: u32 = 1 << 7;
    pub const LOCAL_BACKEND: u32 = 1 << 8;
    pub const PEER_LINKS: u32 = 1 << 9;
    pub const CLOUD: u32 = 1 << 10;
    pub const TUNNEL: u32 = 1 << 11;
    pub const WSL: u32 = 1 << 12;
    pub const MAC: u32 = 1 << 13;
    pub const WINDOWS: u32 = 1 << 14;
    pub const SEVERAL_MACHINES: u32 = 1 << 15;
    /// A server that can have bots, and one where they are on.
    pub const BOTS: u32 = 1 << 16;
    pub const BOTS_ON: u32 = 1 << 17;
    pub const BROWSER_USE: u32 = 1 << 18;
    pub const COMPUTER_USE: u32 = 1 << 19;
    pub const DRIFT: u32 = 1 << 20;
    /// A server that can save shortcuts only this app has.
    pub const OWN_KEYS: u32 = 1 << 21;
}

pub struct Entry {
    pub id: &'static str,
    pub title: &'static str,
    pub section: &'static str,
    /// The row to show, which for a nested setting is the one around it.
    pub target: &'static str,
    pub scope: Option<Scope>,
    pub needs: u32,
    /// Listed after everything else.
    pub secondary: bool,
    pub terms: &'static [&'static str],
}

impl Entry {
    pub fn scope(&self) -> Option<Scope> {
        self.scope.or(match self.section {
            "diagnostics" => Some(Scope::Environment),
            "projects" => Some(Scope::Project),
            "source-control" => Some(Scope::EnvironmentDefaults),
            "worktrees" | "archived" => Some(Scope::ProjectDefaults),
            "connections" | "access" => Some(Scope::Connections),
            _ => None,
        })
    }
}

pub fn find(id: &str) -> Option<&'static Entry> {
    ENTRIES
        .iter()
        .find(|entry| entry.id == id)
        .or_else(|| ENTRIES.iter().find(|entry| entry.target == id))
}

/// The title search shows for a setting, which is also its row's title.
pub fn title(app: &App, id: &str) -> String {
    find(id).map(|entry| entry.label(app)).unwrap_or_default()
}

impl Entry {
    pub fn label(&self, app: &App) -> String {
        match self.id.strip_prefix("keybinding-") {
            Some(command) => keys::command_label(app, command),
            None => t(app, self.title, &[]),
        }
    }
}

fn has_secrets(app: &App) -> bool {
    let enabled = |environment: &str| {
        let flags = server::config(app, environment)?.get("featureFlags")?;
        flags.get("secretProviders")?.as_bool()
    };
    app.environments.keys().any(|environment| enabled(environment) == Some(true))
}

/// Whether some server lets a page do anything.
pub fn has_section(app: &App, id: &str) -> bool {
    match id {
        "secrets" => has_secrets(app),
        "pet" => app
            .environments
            .keys()
            .any(|environment| server::settings(app, environment).bots_enabled),
        "drift" => server::primary_environment(app)
            .is_some_and(|primary| server::has_setting(app, &primary, "enableAgentComputerUse")),
        _ => true,
    }
}

fn available(app: &App) -> u32 {
    let mut have = needs::LOCAL_BACKEND;
    for (id, bit) in [("secrets", needs::SECRETS), ("pet", needs::BOTS_ON), ("drift", needs::DRIFT)]
    {
        if has_section(app, id) {
            have |= bit;
        }
    }
    for (key, bit) in [
        ("botsEnabled", needs::BOTS),
        ("enableBrowserUse", needs::BROWSER_USE),
        ("enableAgentComputerUse", needs::COMPUTER_USE),
    ] {
        if server::any_has_setting(app, key) {
            have |= bit;
        }
    }
    if keys::can_change(app, "composer.attach") {
        have |= needs::OWN_KEYS;
    }
    if t3_cloud::is_configured(app) {
        have |= needs::CLOUD;
    }
    if app.environments.keys().any(|environment| t3_cloud::has_active_tunnel(app, environment)) {
        have |= needs::TUNNEL;
    }
    if cfg!(target_os = "macos") {
        have |= needs::MAC;
    }
    if cfg!(target_os = "windows") {
        have |= needs::WINDOWS;
    }
    if app.environments.len() > 1 {
        have |= needs::SEVERAL_MACHINES;
    }
    if server::primary_environment(app).is_some() {
        have |= needs::PRIMARY;
    }
    for environment in app.environments.keys() {
        if !server::is_loaded(app, environment) {
            continue;
        }
        have |= needs::ENVIRONMENT | needs::CONNECTED;
        for (name, bit) in [
            ("fastWorktreeCheckout", needs::FAST_CHECKOUT),
            ("deleteOldToolCalls", needs::DELETE_TOOL_CALLS),
            ("agentFeedback", needs::AGENT_FEEDBACK),
            ("peerLinks", needs::PEER_LINKS),
        ] {
            if server::capability(app, environment, name) {
                have |= bit;
            }
        }
        let limited = server::config(app, environment)
            .and_then(|config| config.get("managedPolicy")?.get("allowedDrivers"))
            .is_some_and(|drivers| !drivers.is_null());
        if !limited {
            have |= needs::TEXT_GENERATORS;
        }
    }
    have
}

/// The same settings as the settings window, for the command palette's fuzzy search.
pub fn available_settings(app: &App) -> impl Iterator<Item = (&'static Entry, &'static str)> {
    let have = available(app);
    ENTRIES
        .iter()
        .filter(move |entry| entry.needs & !have == 0)
        .filter_map(|entry| Some((entry, sections::find(entry.section)?.label)))
}

/// Lower case without accents, so "resume" finds "Résumé".
pub fn folded(text: &str) -> String {
    let plain = |letter: char| match letter {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'į' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ō' | 'ő' => 'o',
        'ś' | 'š' | 'ş' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        // Combining marks, for text that spells an accent as its own character.
        '\u{300}'..='\u{36f}' => '\u{300}',
        letter => letter,
    };
    text.chars().flat_map(char::to_lowercase).map(plain).filter(|c| *c != '\u{300}').collect()
}

fn normalized(text: &str) -> String {
    folded(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Folded English titles and terms, in the order of [`ENTRIES`].
static ENGLISH: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| {
    let fields = |entry: &Entry| {
        let label = sections::find(entry.section).map_or("", |section| section.label);
        [entry.title, label].iter().chain(entry.terms).map(|field| normalized(field)).collect()
    };
    ENTRIES.iter().map(fields).collect()
});

fn title_rank(title: &str, query: &str, tokens: &[&str]) -> u8 {
    if title == query {
        5
    } else if title.starts_with(query) {
        4
    } else if title.contains(query) {
        3
    } else if tokens.iter().all(|token| title.contains(token)) {
        2
    } else {
        0
    }
}

/// How well `fields` match, the title first. `None` when a word is nowhere.
fn rank(fields: &[String], query: &str, titles: &[&str]) -> Option<u8> {
    let tokens: Vec<&str> = query.split(' ').collect();
    if !tokens.iter().all(|token| fields.iter().any(|field| field.contains(token))) {
        return None;
    }
    let titled = titles.iter().map(|title| title_rank(title, query, &tokens)).max().unwrap_or(0);
    let whole = u8::from(fields.iter().any(|field| field.contains(query)));
    Some(titled.max(whole))
}

/// Settings matching `query`, best first, in English and in the app's language.
pub fn search(app: &App, query: &str) -> Vec<&'static Entry> {
    let translated = t3_prefs::client::settings(app).language != "en";
    search_with(query, available(app), |source| translated.then(|| t(app, source, &[])))
}

fn search_with(
    query: &str,
    have: u32,
    translate: impl Fn(&str) -> Option<String>,
) -> Vec<&'static Entry> {
    let query = normalized(query);
    if query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(bool, u8, usize)> = Vec::new();
    for (at, (entry, english)) in ENTRIES.iter().zip(&*ENGLISH).enumerate() {
        if entry.needs & !have != 0 {
            continue;
        }
        let mut titles = vec![english[0].as_str()];
        let local: Vec<String>;
        let rank = match translate(entry.title) {
            None => rank(english, &query, &titles),
            Some(title) => {
                let label = sections::find(entry.section).map_or("", |section| section.label);
                let more = [label].into_iter().chain(entry.terms.iter().copied());
                let more = more.filter_map(&translate).map(|field| normalized(&field));
                let own = std::iter::once(normalized(&title)).chain(more);
                local = english.iter().cloned().chain(own).collect();
                titles.push(&local[english.len()]);
                rank(&local, &query, &titles)
            }
        };
        if let Some(rank) = rank {
            found.push((entry.secondary, rank, at));
        }
    }
    found.sort_by_key(|&(secondary, rank, at)| (secondary, std::cmp::Reverse(rank), at));
    let mut seen = HashSet::new();
    found.iter().map(|&(.., at)| &ENTRIES[at]).filter(|entry| seen.insert(entry.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(query: &str, have: u32) -> Vec<&'static str> {
        search_with(query, have, |_| None).iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn titles_come_before_terms_and_keybindings_last() {
        let found = ids("archive", u32::MAX);
        let at = |id: &str| found.iter().position(|other| *other == id).unwrap();
        assert!(at("archive") < at("storage-worktrees"));
        let found = ids("chat", u32::MAX);
        let first_key = found.iter().position(|id| id.starts_with("keybinding-")).unwrap();
        assert!(found[first_key..].iter().all(|id| id.starts_with("keybinding-")));
        assert_eq!(ids("  Diff   LAYOUT ", 0)[0], "diff-layout");
    }

    #[test]
    fn every_word_has_to_match_somewhere() {
        assert!(ids("deutsch", 0).contains(&"language"));
        assert!(ids("diff zebra", u32::MAX).is_empty());
        assert!(ids("   ", u32::MAX).is_empty());
    }

    #[test]
    fn settings_that_are_not_here_are_left_out() {
        assert!(!ids("fast worktree checkout", 0).contains(&"worktree-fast-checkout"));
        let have = needs::FAST_CHECKOUT | needs::ENVIRONMENT;
        assert!(ids("fast worktree checkout", have).contains(&"worktree-fast-checkout"));
    }

    #[test]
    fn a_shortcut_is_found_by_its_words_and_by_its_name_in_the_file() {
        for query in
            ["open the command palette", "command palette: toggle", "commandPalette.toggle"]
        {
            assert_eq!(ids(query, 0)[0], "keybinding-commandPalette.toggle", "{query}");
        }
        for entry in ENTRIES {
            if let Some(command) = entry.id.strip_prefix("keybinding-") {
                assert_eq!(keys::plain_command(command).as_deref(), Some(entry.title));
            }
        }
    }

    #[test]
    fn every_entry_opens_a_known_page() {
        for entry in ENTRIES {
            assert!(sections::find(entry.section).is_some(), "{}", entry.id);
        }
    }
}
