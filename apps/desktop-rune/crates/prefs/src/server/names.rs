//! What models are called wherever the person reads one: its name, never its identifier.

use t3_core::App;

use super::{ProviderModel, ServerProvider, Servers, provider};

impl ServerProvider {
    /// The model an identifier or one of its aliases stands for.
    pub fn model(&self, slug: &str) -> Option<&ProviderModel> {
        let same = |known: &&ProviderModel| {
            known.slug == slug || known.aliases.iter().any(|alias| alias == slug)
        };
        self.models.iter().find(same)
    }
}

/// A model's name as its account lists it, or its identifier made readable.
pub fn model_name(app: &App, environment: &str, instance: &str, slug: &str) -> String {
    let known = provider(app, environment, instance).and_then(|it| it.model(slug));
    known.map_or_else(|| readable_slug(slug), |known| known.name.clone())
}

/// The name of a model that usage was counted for, on whichever machine lists it. Usage leaves out
/// the maker that some providers put before the identifier.
pub fn used_model_name(app: &App, driver: &str, slug: &str) -> String {
    let servers = app.try_get::<Servers>().into_iter().flat_map(|it| it.by_id.values());
    let accounts: Vec<&ServerProvider> = servers
        .flat_map(|server| server.providers.iter())
        .filter(|provider| provider.driver == driver)
        .collect();
    let without_maker = |it: &&ProviderModel| it.slug.rsplit('/').next() == Some(slug);
    let known = accounts
        .iter()
        .find_map(|it| it.model(slug))
        .or_else(|| accounts.iter().find_map(|it| it.models.iter().find(without_maker)));
    known.map_or_else(|| readable_slug(slug), |known| known.name.clone())
}

/// The name an identifier spells: `gpt-5-mini` is `GPT-5-Mini`, `claude-opus-4-1` is
/// `Claude Opus 4.1` and `moonshot/kimi-k3` is `Kimi K3`.
pub fn readable_slug(slug: &str) -> String {
    let name = slug.rsplit('/').next().unwrap_or(slug);
    // `claude-opus-5-6[1m]` is the same model with more room.
    let (name, variant) = match name.strip_suffix(']').and_then(|name| name.split_once('[')) {
        Some((name, variant)) => (name, format!(" ({})", variant.to_uppercase())),
        None => (name, String::new()),
    };
    let is_number = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit());
    let mut words: Vec<String> = Vec::new();
    let mut before = "";
    for part in name.split('-').filter(|part| !part.is_empty()) {
        // The day a version came out: `claude-haiku-4-5-20251001`.
        if !words.is_empty() && part.len() == 8 && is_number(part) {
            continue;
        }
        match words.last_mut() {
            Some(major) if part.len() <= 2 && is_number(part) && is_number(before) => {
                major.push('.');
                major.push_str(part);
            }
            _ => words.push(capital(part)),
        }
        before = part;
    }
    let is_gpt = words.first().is_some_and(|word| word == "GPT");
    let numbered = words.get(1).is_some_and(|word| word.starts_with(|c: char| c.is_ascii_digit()));
    let name = words.join(if is_gpt && numbered { "-" } else { " " });
    if name.is_empty() { slug.to_owned() } else { name + &variant }
}

/// `opus` as `Opus`, and what cannot be read as a word, such as `glm`, as `GLM`.
fn capital(part: &str) -> String {
    let is_short = part.len() <= 3 && part.chars().all(|c| c.is_ascii_alphabetic());
    if is_short && !part.contains(|c: char| "aeiouyAEIOUY".contains(c)) {
        return part.to_ascii_uppercase();
    }
    let mut letters = part.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

#[cfg(test)]
mod tests {
    use super::readable_slug;

    #[test]
    fn unlisted_models_read_as_names() {
        for (slug, name) in [
            ("gpt-5-mini", "GPT-5-Mini"),
            ("gpt-5.3-codex", "GPT-5.3-Codex"),
            ("claude-opus-4-1", "Claude Opus 4.1"),
            ("claude-3-5-sonnet-20241022", "Claude 3.5 Sonnet"),
            ("claude-sonnet-4-20250514", "Claude Sonnet 4"),
            ("claude-opus-5-6[1m]", "Claude Opus 5.6 (1M)"),
            ("moonshot/kimi-k3", "Kimi K3"),
            ("grok-code-fast-1", "Grok Code Fast 1"),
            ("glm-5", "GLM 5"),
            ("", ""),
        ] {
            assert_eq!(readable_slug(slug), name);
        }
    }
}
