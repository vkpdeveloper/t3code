//! What providers and models are called.

use rune::El;
use serde_json::Value;
use t3_core::App;
use t3_prefs::server::{self, ModelOptionDescriptor, ProviderModel, ServerProvider};
use t3_store::ModelSelection;
use t3_ui::agent_icon;

/// Options that set how hard a model thinks, for a provider that does not mark one.
const EFFORT_IDS: [&str; 6] =
    ["reasoningEffort", "effort", "reasoning", "variant", "reasoning_effort", "thinking_level"];
const DEFAULT_VARIANT: &str = "t3:default";

fn listed<'a>(provider: Option<&'a ServerProvider>, model: &str) -> Option<&'a ProviderModel> {
    let same = |known: &&ProviderModel| {
        known.slug == model || known.aliases.iter().any(|alias| alias == model)
    };
    provider?.models.iter().find(same)
}

/// A model's short name, or its id made readable when the provider does not list it.
pub(crate) fn model(app: &App, environment: &str, instance: &str, model: &str) -> String {
    let Some(known) = listed(server::provider(app, environment, instance), model) else {
        return readable_slug(model);
    };
    let name = known.short_name.as_ref().unwrap_or(&known.name);
    // The provider's mark says the maker already: "Anthropic: Sonnet" is "Sonnet".
    let maker = known.sub_provider.as_deref().map(str::trim).filter(|maker| !maker.is_empty());
    let rest = maker.and_then(|maker| {
        let head = name.get(..maker.len())?;
        let rest = &name[maker.len()..];
        let cut = rest.trim_start().trim_start_matches(['.', ':', '/', '-']).trim_start();
        (head.eq_ignore_ascii_case(maker) && cut.len() < rest.len()).then_some(cut)
    });
    rest.filter(|rest| !rest.is_empty()).unwrap_or(name).to_owned()
}

/// `gpt-5-mini` as `GPT-5-Mini`, `claude-opus-4-1` as `Claude Opus 4.1`. Others stay as they are.
fn readable_slug(slug: &str) -> String {
    let (maker, name) = slug.rsplit_once('/').map_or(("", slug), |(maker, name)| (maker, name));
    let parts: Vec<&str> = name.split('-').collect();
    let number =
        |part: Option<&&str>| part.is_some_and(|p| p.starts_with(|c: char| c.is_ascii_digit()));
    let family = parts[0].to_ascii_lowercase();
    let capital = |part: &&str| {
        let mut letters = part.chars();
        let first = letters.next().map(|first| first.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    };
    let name = match family.as_str() {
        "gpt" if number(parts.get(1)) => {
            let rest: Vec<String> = parts[1..].iter().map(capital).collect();
            format!("GPT-{}", rest.join("-"))
        }
        "gemini" | "grok" | "composer" if number(parts.get(1)) => {
            parts.iter().map(capital).collect::<Vec<_>>().join(" ")
        }
        "claude" if number(parts.get(2)) => {
            let mut words: Vec<String> = parts.iter().map(capital).collect();
            let minor = parts.get(3).is_some_and(|part| {
                part.len() <= 2 && part.chars().all(|c| c.is_ascii_digit()) && !part.is_empty()
            });
            if minor {
                let minor = words.remove(3);
                words[2] = format!("{}.{minor}", words[2]);
            }
            words.join(" ")
        }
        _ => return slug.to_owned(),
    };
    if maker.is_empty() { name } else { format!("{maker}/{name}") }
}

/// A provider's model, or its own name when nothing says which model.
pub(crate) fn endpoint(app: &App, environment: &str, instance: &str, slug: Option<&str>) -> String {
    match slug.filter(|slug| !slug.is_empty()) {
        Some(slug) => model(app, environment, instance, slug),
        None => {
            let known = server::provider(app, environment, instance);
            let name = known.and_then(|provider| provider.display_name.clone());
            name.unwrap_or_else(|| instance.to_owned())
        }
    }
}

pub(crate) fn driver<'a>(
    app: &'a App,
    environment: &str,
    instance: &str,
    known: Option<&'a str>,
) -> &'a str {
    let provider = server::provider(app, environment, instance);
    provider.map(|provider| provider.driver.as_str()).or(known).unwrap_or_default()
}

pub(crate) fn mark(
    app: &App,
    environment: &str,
    instance: &str,
    known: Option<&str>,
    size: f32,
) -> El {
    // An instance is named after its driver unless the user added a second one.
    agent_icon(app, driver(app, environment, instance, known.or(Some(instance))), size)
}

fn stated<'a>(selection: &'a ModelSelection, id: &str) -> Option<&'a str> {
    match &selection.options {
        Value::Array(options) => options
            .iter()
            .find(|option| option["id"] == id)
            .and_then(|option| option["value"].as_str()),
        options => options.get(id)?.as_str(),
    }
}

/// The effort a selection asks for, by id and by name.
fn effort_of(app: &App, environment: &str, selection: &ModelSelection) -> Option<(String, String)> {
    let provider = server::provider(app, environment, &selection.instance_id);
    let known = listed(provider, &selection.model);
    let name =
        |value: &str| if value == DEFAULT_VARIANT { "Default".into() } else { value.to_owned() };
    let Some(known) = known else {
        let value = EFFORT_IDS.iter().find_map(|id| stated(selection, id))?;
        return Some((value.to_owned(), name(value)));
    };
    let options = known.capabilities.as_ref().map_or(&[][..], |can| &can.option_descriptors);
    let select = |by_role: bool| {
        options.iter().find_map(|option| match option {
            ModelOptionDescriptor::Select { id, options, current_value, role, .. } => {
                let is_effort = match by_role {
                    true => role.as_deref() == Some("reasoning"),
                    false => EFFORT_IDS.contains(&id.as_str()),
                };
                is_effort.then_some((id, options, current_value))
            }
            ModelOptionDescriptor::Boolean { .. } => None,
        })
    };
    let (id, choices, current) = select(true).or_else(|| select(false))?;
    let preset = choices.iter().find(|choice| choice.is_default).map(|choice| choice.id.as_str());
    let value = stated(selection, id).or(current.as_deref()).or(preset)?;
    let label = choices.iter().find(|choice| choice.id == value).map(|choice| choice.label.clone());
    Some((value.to_owned(), label.unwrap_or_else(|| name(value))))
}

/// The effort someone picked, none when the model runs with its default.
pub(crate) fn picked_effort(
    app: &App,
    environment: &str,
    selection: &ModelSelection,
) -> Option<String> {
    let stated =
        EFFORT_IDS.iter().any(|id| stated(selection, id).is_some_and(|v| v != DEFAULT_VARIANT));
    stated.then(|| effort_of(app, environment, selection)).flatten().map(|(_, label)| label)
}

/// `Opus → Sonnet` or `Medium → High`: only what a switch changed, none when nothing shows.
pub(crate) fn switch(
    app: &App,
    environment: &str,
    from: &ModelSelection,
    to: &ModelSelection,
) -> Option<String> {
    let changed = from.model != to.model;
    let efforts = effort_of(app, environment, from).zip(effort_of(app, environment, to));
    let efforts = efforts.filter(|(from, to)| from.0 != to.0);
    if !changed && efforts.is_none() {
        return None;
    }
    let (before, after) = efforts.map_or((None, None), |(from, to)| (Some(from.1), Some(to.1)));
    let side = |selection: &ModelSelection, effort: Option<String>| {
        let name =
            changed.then(|| model(app, environment, &selection.instance_id, &selection.model));
        name.into_iter().chain(effort).collect::<Vec<_>>().join(" ")
    };
    Some(format!("{} \u{2192} {}", side(from, before), side(to, after)))
}

#[cfg(test)]
mod tests {
    use super::readable_slug;

    #[test]
    fn unlisted_models_read_as_names() {
        assert_eq!(readable_slug("gpt-5-mini"), "GPT-5-Mini");
        assert_eq!(readable_slug("claude-opus-4-1"), "Claude Opus 4.1");
        assert_eq!(readable_slug("claude-sonnet-4-20250514"), "Claude Sonnet 4 20250514");
        assert_eq!(readable_slug("x/grok-4"), "x/Grok 4");
        assert_eq!(readable_slug("my-model"), "my-model");
    }
}
