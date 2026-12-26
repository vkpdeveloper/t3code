//! Which models each provider offers here, in the user's order, and what a saved model name means
//! today.

use std::borrow::Cow;

use serde_json::Value;
use t3_core::App;
use t3_prefs::server::{self, ProviderModel, ServerProvider, ServerSettings};
use t3_prefs::types::{FavoriteModel, ModelPreferencesByProvider, ModelSelection};

use crate::options;
use crate::provider::{Entry, entries, lists_at_runtime};

/// Longer names are refused by the server.
const MAX_SLUG: usize = 256;

pub struct Catalog<'a> {
    pub settings: &'a ServerSettings,
    pub project: Option<&'a str>,
    pub entries: Vec<Entry<'a>>,
    pub preferences: &'a ModelPreferencesByProvider,
    pub favorites: &'a [FavoriteModel],
}

#[derive(Clone, Debug)]
pub struct Model<'a> {
    pub it: Cow<'a, ProviderModel>,
    /// Chosen before, and not in the agent's list now.
    pub is_unavailable: bool,
}

impl Model<'_> {
    pub fn slug(&self) -> &str {
        &self.it.slug
    }

    pub fn is_new(&self) -> bool {
        self.it.rest.get("badge").and_then(Value::as_str) == Some("new")
    }

    pub fn short_name(&self, driver: &str) -> String {
        match &self.it.short_name {
            Some(name) => name.clone(),
            None => short_name(&self.it.name, driver),
        }
    }
}

/// What to do with a saved model that is hidden or missing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keep {
    pub unavailable: bool,
    pub hidden: bool,
}

impl<'a> Catalog<'a> {
    pub fn of(app: &'a App, environment: &str, project: Option<&'a str>) -> Self {
        Self::new(
            server::settings(app, environment),
            project,
            server::providers(app, environment),
            server::model_preferences(app, environment),
            server::favorite_models(app, environment),
        )
    }

    pub fn new(
        settings: &'a ServerSettings,
        project: Option<&'a str>,
        providers: &'a [ServerProvider],
        preferences: &'a ModelPreferencesByProvider,
        favorites: &'a [FavoriteModel],
    ) -> Self {
        let entries = entries(settings, project, providers);
        Self { settings, project, entries, preferences, favorites }
    }

    /// Leaves only what can write short texts, such as titles and commit messages.
    pub fn for_text(mut self) -> Self {
        let cannot = |rest: &serde_json::Map<String, Value>| {
            rest.get("supportsTextGeneration").and_then(Value::as_bool) == Some(false)
        };
        self.entries.retain(|entry| !cannot(&entry.it.rest));
        self
    }

    pub fn entry(&self, instance: &str) -> Option<&Entry<'a>> {
        self.entries.iter().find(|entry| entry.id() == instance)
    }

    fn preference(&self, instance: &str) -> Option<&'a t3_prefs::types::ModelPreferences> {
        self.preferences.get(instance)
    }

    fn is_hidden(&self, instance: &str, model: &str) -> bool {
        self.preference(instance).is_some_and(|it| it.hidden_models.iter().any(|it| it == model))
    }

    pub fn is_favorite(&self, instance: &str, model: &str) -> bool {
        self.favorites.iter().any(|it| it.provider == instance && it.model == model)
    }

    /// The models to offer. `selected` stays in the list when `keep` says so.
    pub fn models(&self, entry: &Entry<'a>, selected: Option<&str>, keep: Keep) -> Vec<Model<'a>> {
        let id = entry.id();
        let all = self.all(entry);
        let missing = selected.filter(|slug| {
            keep.unavailable
                && self.may_return(entry, slug, &all)
                && !all.iter().any(|it| it.slug() == *slug)
        });
        let mut listed: Vec<Model> = all
            .into_iter()
            .filter(|model| {
                model.it.is_custom
                    || !self.is_hidden(id, model.slug())
                    || keep.hidden && selected == Some(model.slug())
            })
            .collect();
        if let Some(preference) = self.preference(id) {
            let rank = |model: &Model| {
                let at = preference.model_order.iter().position(|slug| slug == model.slug());
                at.unwrap_or(usize::MAX)
            };
            listed.sort_by_key(rank);
        }
        if let Some(slug) = missing {
            let it = ProviderModel { slug: slug.into(), name: slug.into(), ..Default::default() };
            listed.push(Model { it: Cow::Owned(it), is_unavailable: true });
        }
        listed
    }

    /// Built-in models, then the ones the user added in settings.
    fn all(&self, entry: &Entry<'a>) -> Vec<Model<'a>> {
        let known = |it| Model { it, is_unavailable: false };
        let built_in = entry.it.models.iter().filter(|model| !model.is_custom);
        let mut all: Vec<Model> = built_in.map(|it| known(Cow::Borrowed(it))).collect();
        let configured = self.settings.provider_instances.get(entry.id());
        let custom = configured
            .and_then(|it| it.config.as_ref()?.get("customModels")?.as_array())
            .filter(|_| entry.driver() != "antigravity");
        for custom in custom.into_iter().flatten() {
            let slug = custom.as_str().or_else(|| custom.get("slug")?.as_str());
            let slug = slug.map(str::trim).filter(|it| !it.is_empty() && it.len() <= MAX_SLUG);
            let Some(slug) = slug.filter(|slug| !all.iter().any(|it| it.slug() == *slug)) else {
                continue;
            };
            let reported = entry.it.models.iter().find(|it| it.is_custom && it.slug == slug);
            let name = custom.get("name").and_then(Value::as_str).unwrap_or(slug);
            let capabilities = custom
                .get("capabilities")
                .and_then(|it| serde_json::from_value(it.clone()).ok())
                .or_else(|| reported?.capabilities.clone());
            all.push(known(Cow::Owned(ProviderModel {
                slug: slug.into(),
                name: name.into(),
                is_custom: true,
                capabilities,
                ..Default::default()
            })));
        }
        all
    }

    /// A model the agent may list again, so it is kept rather than swapped for another.
    fn may_return(&self, entry: &Entry, slug: &str, all: &[Model]) -> bool {
        entry.lists_at_runtime()
            && !slug.is_empty()
            && !is_default_alias(entry.driver(), slug)
            && !self.is_hidden(entry.id(), slug)
            && find(entry.driver(), slug, all).is_none()
    }

    /// The model a saved name stands for now: itself, a newer name, or this provider's default.
    pub fn resolve(&self, entry: &Entry<'a>, wanted: Option<&str>, keep: Keep) -> Option<String> {
        let models = self.models(entry, wanted, Keep { unavailable: false, ..keep });
        if let Some(wanted) = wanted {
            if let Some(found) = find(entry.driver(), wanted, &models) {
                return Some(found.slug().to_owned());
            }
            if keep.unavailable && self.may_return(entry, wanted, &self.all(entry)) {
                return Some(wanted.to_owned());
            }
        }
        let default = models.iter().find(|it| it.it.is_default).or(models.first());
        default.map(|it| it.slug().to_owned())
    }

    /// A known model by its saved name, hidden or not.
    pub fn model(&self, entry: &Entry<'a>, wanted: &str) -> Option<Model<'a>> {
        find(entry.driver(), wanted, &self.all(entry)).cloned()
    }

    pub fn default_model(&self, entry: &Entry<'a>) -> String {
        let models = self.models(entry, None, Keep::default());
        let own = |it: &&Model| !it.it.is_custom;
        let picked = models
            .iter()
            .filter(own)
            .find(|it| it.it.is_default)
            .or_else(|| models.iter().find(own))
            .or(models.first());
        picked.map_or_else(|| fallback_model(entry.driver()).to_owned(), |it| it.slug().to_owned())
    }

    /// The account that was asked for when it can be used, else the best of `among`.
    pub fn selectable<'b>(
        &'b self,
        requested: Option<&str>,
        among: impl Fn(&Entry) -> bool,
    ) -> Option<&'b Entry<'a>> {
        use t3_prefs::server::ProviderStatus;
        let mut usable = self.entries.iter().filter(|it| among(it) && it.is_usable());
        let asked = usable.clone().find(|entry| Some(entry.id()) == requested);
        asked
            .or_else(|| usable.clone().find(|entry| entry.is_healthy()))
            .or_else(|| usable.find(|entry| entry.it.status != ProviderStatus::Error))
    }

    /// The options to send with a model.
    pub fn sendable(&self, selection: &ModelSelection) -> ModelSelection {
        let saved = selection.options.as_deref().unwrap_or_default();
        let options = match self.entry(&selection.instance_id) {
            None => saved.to_vec(),
            Some(entry) => match self.model(entry, &selection.model) {
                None if keeps_options(entry.driver(), &selection.model) => {
                    options::without_plan(saved)
                }
                model => {
                    let capabilities = model.as_ref().and_then(|it| it.it.capabilities.as_ref());
                    options::for_sending(entry.driver(), capabilities, saved)
                }
            },
        };
        ModelSelection { options: (!options.is_empty()).then_some(options), ..selection.clone() }
    }
}

/// Whether options of a model missing from the agent's list are kept as they were.
pub fn keeps_options(driver: &str, model: &str) -> bool {
    lists_at_runtime(driver) && driver != "antigravity" && !is_default_alias(driver, model)
}

fn is_default_alias(driver: &str, slug: &str) -> bool {
    matches!((driver, slug), ("antigravity", "antigravity-default") | ("acpRegistry", "default"))
}

fn find<'m, 'a>(driver: &str, wanted: &str, models: &'m [Model<'a>]) -> Option<&'m Model<'a>> {
    let wanted = wanted.trim();
    if wanted.is_empty() {
        return None;
    }
    let by_slug = |slug: &str| models.iter().find(|it| it.slug() == slug);
    by_slug(wanted)
        .or_else(|| models.iter().find(|it| it.it.name.eq_ignore_ascii_case(wanted)))
        .or_else(|| {
            let matches = |alias: &String| alias.eq_ignore_ascii_case(wanted);
            models.iter().find(|it| it.it.aliases.iter().any(matches))
        })
        .or_else(|| by_slug(renamed(driver, wanted)))
}

/// Two names for one model.
pub fn is_same_model(driver: &str, one: &str, other: &str) -> bool {
    renamed(driver, one) == renamed(driver, other)
}

/// Short and retired names people still have saved.
pub fn renamed<'s>(driver: &str, slug: &'s str) -> &'s str {
    match (driver, slug) {
        ("codex", "gpt-5-codex" | "5.4") => "gpt-5.4",
        ("codex", "5.3" | "gpt-5.3") => "gpt-5.3-codex",
        ("codex", "5.3-spark" | "gpt-5.3-spark") => "gpt-5.3-codex-spark",
        ("cursor", "composer") => "composer-2.5",
        ("cursor", "composer-1") => "composer-1.5",
        ("cursor", "opus-4.6" | "opus-4.6-thinking") => "claude-opus-4-6",
        ("cursor", "sonnet-4.6" | "sonnet-4.6-thinking") => "claude-sonnet-4-6",
        ("cursor", "opus-4.5" | "opus-4.5-thinking") => "claude-opus-4-5",
        _ => slug,
    }
}

/// For a provider that has not listed its models.
fn fallback_model(driver: &str) -> &'static str {
    match driver {
        "claudeAgent" => "claude-opus-5-6",
        "cursor" | "githubCopilot" => "auto",
        "fx" | "kiro" | "muse" | "acpRegistry" | "pi" => "default",
        "opencode" => "openai/gpt-5",
        "antigravity" => "antigravity-default",
        _ => "gpt-6.3-astra",
    }
}

/// The name without the family its provider's icon already tells: "Sonnet 4.5", "5.4 Codex".
pub fn short_name(name: &str, driver: &str) -> String {
    const FAMILIES: [&str; 6] = ["Claude ", "GPT-", "GPT ", "Gemini ", "Muse ", "Grok "];
    let native: &[&str] = match driver {
        "codex" => &["GPT-", "GPT "],
        "claudeAgent" => &["Claude "],
        "antigravity" => &["Gemini "],
        "cursor" => &["Grok "],
        "muse" => &["Muse "],
        _ => &[],
    };
    let unprefixed = without_vendor(name);
    let without_family = FAMILIES.iter().find(|it| unprefixed.starts_with(**it)).and_then(|it| {
        let rest = unprefixed[it.len()..].trim();
        let stands_alone = if native.contains(it) {
            words_beside_version(rest).next().is_some()
        } else {
            names_model(rest)
        };
        stands_alone.then(|| {
            if rest.contains(char::is_whitespace) { rest.into() } else { rest.replace('-', " ") }
        })
    });
    without_family.unwrap_or_else(|| {
        if names_model(unprefixed) { unprefixed.to_owned() } else { name.to_owned() }
    })
}

/// "Anthropic: Claude Opus" without its vendor.
fn without_vendor(name: &str) -> &str {
    match name.split_once(": ") {
        Some((vendor, rest))
            if vendor.len() <= 25
                && vendor.starts_with(|it: char| it.is_ascii_uppercase())
                && vendor.chars().all(|it| it.is_alphanumeric() || "_.&- ".contains(it))
                && rest.starts_with(|it: char| !it.is_whitespace()) =>
        {
            rest
        }
        _ => name,
    }
}

fn words_beside_version(text: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let split = text.split(move |it: char| {
        match it {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                return true;
            }
            _ => {}
        }
        depth > 0 || it.is_whitespace() || it == '-'
    });
    split.filter(|word| !word.is_empty() && !is_version(word))
}

fn is_version(word: &str) -> bool {
    let word = word.strip_prefix(['v', 'V']).unwrap_or(word);
    let word = word.strip_suffix(|it: char| it.is_ascii_alphabetic()).unwrap_or(word);
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|it| it.is_ascii_digit());
    word.split('.').all(is_number)
}

/// Whether any word names a model rather than a variant such as "Pro" or "Mini".
fn names_model(text: &str) -> bool {
    const VARIANTS: [&str; 29] = [
        "pro",
        "flash",
        "mini",
        "max",
        "lite",
        "nano",
        "ultra",
        "plus",
        "fast",
        "turbo",
        "preview",
        "latest",
        "thinking",
        "reasoning",
        "build",
        "code",
        "image",
        "vision",
        "audio",
        "live",
        "custom",
        "tools",
        "exp",
        "experimental",
        "chat",
        "tts",
        "stt",
        "non",
        "transcribe",
    ];
    words_beside_version(text).any(|word| !VARIANTS.contains(&word.to_lowercase().as_str()))
}
