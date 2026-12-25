//! The models of one instance in the order its page shows them, and the ones people added.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::server::{
    self, ModelCapabilities, ModelOptionDescriptor, ProviderInstance, ProviderModel, ServerProvider,
};
use t3_prefs::t;

use crate::instances::{Row, Target, config, config_mut};

const FILTER_FROM: usize = 9;
const MAX_SLUG: usize = 256;
/// Controls that set how hard a model thinks, by the names the providers give them.
const REASONING: [&str; 8] = [
    "reasoningEffort",
    "effort",
    "reasoning",
    "variant",
    "reasoning_effort",
    "thinking_level",
    "thought_level",
    "thinking",
];

/// A model someone added by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Custom {
    pub slug: String,
    pub name: String,
    pub options: Vec<ModelOptionDescriptor>,
}

impl Custom {
    fn read(value: &Value) -> Option<Self> {
        let text = |value: Option<&Value>| {
            let text = value.and_then(Value::as_str).map(str::trim);
            text.filter(|text| !text.is_empty()).map(str::to_owned)
        };
        let slug = text(if value.is_string() { Some(value) } else { value.get("slug") })?;
        let options = value.get("capabilities").and_then(|all| all.get("optionDescriptors"));
        let options = options.and_then(|options| serde_json::from_value(options.clone()).ok());
        Some(Self {
            name: text(value.get("name")).unwrap_or_else(|| slug.clone()),
            options: options.unwrap_or_default(),
            slug,
        })
    }

    fn wire(&self) -> Value {
        if self.name == self.slug && self.options.is_empty() {
            return self.slug.as_str().into();
        }
        let mut entry = json!({ "slug": self.slug });
        if self.name != self.slug {
            entry["name"] = self.name.as_str().into();
        }
        if !self.options.is_empty() {
            let options: Vec<Value> = self.options.iter().map(option_wire).collect();
            entry["capabilities"] = json!({ "optionDescriptors": options });
        }
        entry
    }
}

/// Without the empty fields, which the server does not take as null.
fn option_wire(option: &ModelOptionDescriptor) -> Value {
    fn clean(value: Value) -> Value {
        match value {
            Value::Object(fields) => {
                let fields = fields.into_iter().filter(|(_, value)| !value.is_null());
                fields.map(|(key, value)| (key, clean(value))).collect::<Map<_, _>>().into()
            }
            Value::Array(items) => items.into_iter().map(clean).collect(),
            value => value,
        }
    }
    clean(serde_json::to_value(option).unwrap_or_default())
}

/// Antigravity's models come from its own account only.
pub fn takes_custom(driver: &str) -> bool {
    driver != "antigravity"
}

pub fn custom(instance: &ProviderInstance) -> Vec<Custom> {
    let saved = config(instance).and_then(|config| config.get("customModels")?.as_array());
    let mut seen = HashSet::new();
    let read = saved.into_iter().flatten().filter_map(Custom::read);
    read.filter(|model| takes_custom(&instance.driver) && seen.insert(model.slug.clone())).collect()
}

/// An empty list is kept: clearing it differs from never having had one.
pub fn set_custom(instance: &mut ProviderInstance, models: &[Custom]) {
    let models: Vec<Value> = models.iter().map(Custom::wire).collect();
    config_mut(instance).insert("customModels".into(), models.into());
}

/// Why a model cannot be added under this name.
pub fn slug_problem(app: &App, typed: &str, lists: &Lists) -> Option<String> {
    let slug = typed.trim();
    if slug.is_empty() {
        Some(t!(app, "Enter a model slug."))
    } else if lists.models.iter().any(|model| !model.is_custom && model.slug == slug) {
        Some(t!(app, "That model is already built in."))
    } else if slug.encode_utf16().count() > MAX_SLUG {
        Some(t!(app, "Model slugs must be {max} characters or less.", max = MAX_SLUG))
    } else if lists.custom.iter().any(|model| model.slug == slug) {
        Some(t!(app, "That custom model is already saved."))
    } else {
        None
    }
}

/// What the server knows about the models of an instance.
#[derive(Clone, Default)]
pub struct Lists {
    pub models: Vec<ProviderModel>,
    pub custom: Vec<Custom>,
    pub hidden: Vec<String>,
    pub favorites: Vec<String>,
    pub order: Vec<String>,
}

impl Lists {
    pub fn of(app: &App, target: &Target, row: &Row, provider: Option<&ServerProvider>) -> Self {
        let custom = custom(&row.instance);
        let live = provider.map_or(&[][..], |provider| &provider.models);
        let saved = server::model_preferences(app, &target.env).get(&*target.id);
        let mut favorites = Vec::new();
        for favorite in server::favorite_models(app, &target.env) {
            let slug = resolve(live, &favorite.model);
            if favorite.provider == *target.id && !favorites.iter().any(|known| known == slug) {
                favorites.push(slug.to_owned());
            }
        }
        Self {
            models: shown(live, &custom),
            custom,
            hidden: saved.map(|saved| saved.hidden_models.clone()).unwrap_or_default(),
            order: saved.map(|saved| saved.model_order.clone()).unwrap_or_default(),
            favorites,
        }
    }
}

/// Older mobile builds saved a favourite under another name of its model.
pub fn resolve<'a>(live: &'a [ProviderModel], saved: &'a str) -> &'a str {
    if live.iter().any(|model| model.slug == saved) {
        return saved;
    }
    let alias = live.iter().find(|model| model.aliases.iter().any(|alias| alias == saved));
    alias.map_or(saved, |model| &model.slug)
}

/// The reported models, then the added ones, which the provider may not report yet.
fn shown(live: &[ProviderModel], custom: &[Custom]) -> Vec<ProviderModel> {
    let mut models: Vec<ProviderModel> =
        live.iter().filter(|model| !model.is_custom).cloned().collect();
    let reported = models.len();
    for entry in custom {
        if models[..reported].iter().any(|model| model.slug == entry.slug) {
            continue;
        }
        let capabilities = if entry.options.is_empty() {
            let live = live.iter().find(|model| model.is_custom && model.slug == entry.slug);
            live.and_then(|model| model.capabilities.clone())
        } else {
            let options = entry.options.clone();
            Some(ModelCapabilities { option_descriptors: options, ..Default::default() })
        };
        models.push(ProviderModel {
            slug: entry.slug.clone(),
            name: entry.name.clone(),
            is_custom: true,
            capabilities,
            ..ProviderModel::default()
        });
    }
    models
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Favorite,
    Visible,
    Hidden,
}

pub struct Listed {
    pub model: ProviderModel,
    pub group: Group,
    /// Left out of the model picker. An added model always shows there.
    pub hidden: bool,
}

pub struct Listing {
    pub rows: Vec<Listed>,
    /// The rows the filter leaves, by their place in `rows`.
    pub shown: Vec<usize>,
    pub filterable: bool,
    pub filtering: bool,
    pub names_missing_reasoning: bool,
}

impl Listing {
    /// `held` keeps a model that was just switched where it was: true for hidden.
    pub fn new(lists: &Lists, held: &HashMap<String, bool>, filter: &str) -> Self {
        let has = |list: &[String], slug: &str| list.iter().any(|known| known == slug);
        // A favourite that is no longer reported needs a row, or its star could never be cleared.
        let unreported = lists
            .favorites
            .iter()
            .filter(|slug| !lists.models.iter().any(|model| model.slug == **slug));
        let unreported = unreported.map(|slug| ProviderModel {
            slug: slug.clone(),
            name: slug.clone(),
            ..ProviderModel::default()
        });
        let mut rows: Vec<Listed> = lists
            .models
            .iter()
            .cloned()
            .chain(unreported)
            .map(|model| {
                let saved = has(&lists.hidden, &model.slug);
                let below = *held.get(&model.slug).unwrap_or(&saved);
                let group = if has(&lists.favorites, &model.slug) {
                    Group::Favorite
                } else if !model.is_custom && below {
                    Group::Hidden
                } else {
                    Group::Visible
                };
                Listed { hidden: !model.is_custom && saved, group, model }
            })
            .collect();
        let rank = |slug: &str| lists.order.iter().position(|known| known == slug);
        rows.sort_by_key(|row| (row.group as u8, rank(&row.model.slug).unwrap_or(usize::MAX)));

        let filterable = lists.models.len() >= FILTER_FROM;
        let needle = filter.trim().to_lowercase();
        let filtering = filterable && !needle.is_empty();
        let matches = |row: &Listed| {
            let model = &row.model;
            [&model.name, &model.slug].iter().any(|text| text.to_lowercase().contains(&needle))
        };
        let shown = (0..rows.len()).filter(|&index| !filtering || matches(&rows[index])).collect();
        let names_missing_reasoning = lists.models.iter().any(reasons);
        Self { rows, shown, filterable, filtering, names_missing_reasoning }
    }

    pub fn count(&self, group: Group) -> usize {
        self.rows.iter().filter(|row| row.group == group).count()
    }

    pub fn hidden(&self) -> usize {
        self.rows.iter().filter(|row| row.hidden).count()
    }

    pub fn can_move(&self, index: usize, by: isize) -> bool {
        let next = index.checked_add_signed(by).and_then(|next| self.rows.get(next));
        !self.filtering && next.is_some_and(|next| next.group == self.rows[index].group)
    }

    /// The order to save once the model at `index` has moved one place.
    pub fn moved(&self, index: usize, by: isize) -> Option<Vec<String>> {
        let to = index.checked_add_signed(by).filter(|_| self.can_move(index, by))?;
        let mut order: Vec<String> = self.rows.iter().map(|row| row.model.slug.clone()).collect();
        order.swap(index, to);
        Some(order)
    }
}

pub fn options(model: &ProviderModel) -> &[ModelOptionDescriptor] {
    model.capabilities.as_ref().map_or(&[], |all| &all.option_descriptors)
}

fn reasons(model: &ProviderModel) -> bool {
    options(model).iter().any(|option| match option {
        ModelOptionDescriptor::Select { id, role, .. } => {
            role.as_deref() == Some("reasoning") || REASONING.contains(&id.as_str())
        }
        ModelOptionDescriptor::Boolean { .. } => false,
    })
}

/// Reasoning is usual, so only its absence is named, and only where other models have it. "default"
/// and "auto" leave the choice to the provider, so nothing is known about them.
pub fn abilities(app: &App, model: &ProviderModel, names_missing_reasoning: bool) -> Vec<String> {
    let is_fast = options(model).iter().any(|option| match option {
        ModelOptionDescriptor::Boolean { id, .. } => id == "fastMode",
        ModelOptionDescriptor::Select { id, options, .. } => {
            let mut tiers = options.iter();
            id == "fastMode"
                || id == "serviceTier"
                    && tiers.any(|tier| tier.id == "fast" || tier.label == "Fast")
        }
    });
    let lacks_reasoning = names_missing_reasoning
        && !model.is_custom
        && model.capabilities.is_some()
        && !["default", "auto"].contains(&model.slug.as_str())
        && !reasons(model);
    let fast = is_fast.then(|| t!(app, "Fast mode"));
    fast.into_iter().chain(lacks_reasoning.then(|| t!(app, "No reasoning"))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(slug: &str) -> ProviderModel {
        ProviderModel { slug: slug.into(), name: slug.into(), ..ProviderModel::default() }
    }

    fn lists() -> Lists {
        Lists {
            models: ["a", "b", "c", "d"].map(model).into(),
            hidden: vec!["b".into()],
            favorites: vec!["gone".into(), "d".into()],
            order: vec!["c".into(), "a".into()],
            ..Lists::default()
        }
    }

    fn slugs(listing: &Listing) -> Vec<&str> {
        listing.rows.iter().map(|row| row.model.slug.as_str()).collect()
    }

    #[test]
    fn favourites_come_first_and_hidden_ones_last() {
        let listing = Listing::new(&lists(), &HashMap::new(), "");
        assert_eq!(slugs(&listing), ["d", "gone", "c", "a", "b"]);
        assert_eq!(listing.moved(2, 1).unwrap(), ["d", "gone", "a", "c", "b"]);
        assert_eq!(listing.moved(3, 1), None, "a move stays in its group");
    }

    #[test]
    fn a_switched_model_keeps_its_place() {
        let held = HashMap::from([("b".to_owned(), false)]);
        let listing = Listing::new(&lists(), &held, "");
        assert_eq!(slugs(&listing), ["d", "gone", "c", "a", "b"]);
        assert_eq!(listing.rows[4].group, Group::Visible);
        assert!(listing.rows[4].hidden);
    }

    #[test]
    fn added_models_are_saved_the_short_way() {
        let plain = Custom::read(&json!(" gpt-x ")).unwrap();
        assert_eq!(plain.wire(), json!("gpt-x"));
        let entry = json!({
            "slug": "m",
            "name": "Mine",
            "capabilities": { "optionDescriptors": [
                { "type": "boolean", "id": "fastMode", "label": "Fast Mode" },
            ] },
        });
        assert_eq!(Custom::read(&entry).unwrap().wire(), entry);
    }
}
