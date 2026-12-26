//! A model and its options as a setting, over the models the chosen servers offer.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{El, Tx, row};
use serde_json::{Value, json};
use t3_core::intent::ModalChanged;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::server::{self, AuthStatus, ModelOptionDescriptor, ServerProvider, ServerSettings};
use t3_prefs::t;
use t3_prefs::types::{ModelOption, ModelSelection, OptionValue};
use t3_ui::{
    CONTROL_HEIGHT, CONTROL_WIDTH, ComboboxOption, FieldSize, SearchSelect, Select, Toggle,
};

use crate::scope::ScopeChanged;

const TRAIT_WIDTH: f32 = 120.0;

type Change = Rc<dyn Fn(&mut App, ModelSelection, &mut Tx)>;

#[must_use]
pub struct ModelSelect<'a> {
    key: &'static str,
    /// A model is offered when all of these have it. The first says what it is called.
    environments: &'a [EnvironmentId],
    current: Option<ModelSelection>,
    /// Shown in place of the current model.
    instead: Option<String>,
    for_text: bool,
    change: Change,
}

/// Providers a run can use now.
fn runnable(provider: &ServerProvider) -> bool {
    provider.enabled
        && provider.installed
        && provider.auth.status != AuthStatus::Unauthenticated
        && provider.availability.as_deref() != Some("unavailable")
}

fn writes_text(provider: &ServerProvider) -> bool {
    provider.rest.get("supportsTextGeneration") != Some(&false.into())
}

/// The model a new thread gets when no default is set.
pub fn automatic(app: &App, environment: &str) -> Option<ModelSelection> {
    let preferences = server::model_preferences(app, environment);
    server::providers(app, environment).iter().filter(|p| runnable(p)).find_map(|provider| {
        let hidden = preferences.get(&provider.instance_id).map(|p| &p.hidden_models[..]);
        let listed = |slug: &String| !hidden.unwrap_or_default().contains(slug);
        let mut listed = provider.models.iter().filter(|m| !m.is_legacy && listed(&m.slug));
        let first = listed.clone().find(|model| model.is_default).or_else(|| listed.next())?;
        Some(ModelSelection {
            instance_id: provider.instance_id.clone(),
            model: first.slug.clone(),
            options: None,
        })
    })
}

/// What a new thread uses with these settings.
pub fn effective(
    app: &App,
    environment: &str,
    settings: &ServerSettings,
) -> Option<ModelSelection> {
    settings.default_model_selection.clone().or_else(|| automatic(app, environment))
}

/// What each text generator on the Providers page offers, by server and generator.
#[derive(Default)]
struct Generators(HashMap<(EnvironmentId, String), Vec<(String, String)>>);

pub fn register(app: &mut App) {
    app.insert(Generators::default());
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        if *route == Some(Route::Settings("threads")) {
            load_generators(app);
        }
    });
    app.on::<ScopeChanged>(|app, _, _| {
        if app.shows(&Route::Settings("threads")) {
            load_generators(app);
        }
    });
}

fn load_generators(app: &mut App) {
    #[derive(serde::Deserialize)]
    struct Model {
        id: String,
        name: String,
    }
    let connected: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    for environment in connected {
        for (id, config) in &server::settings(app, &environment).text_generators {
            if config["enabled"] == false {
                continue;
            }
            let key = (environment.clone(), id.clone());
            let payload = json!({ "id": id });
            app.call(
                &environment,
                "server.listTextGeneratorModels",
                payload,
                move |app, _, reply| {
                    // The Providers page says why a generator does not answer.
                    let Ok(mut reply) = reply else { return };
                    let models = serde_json::from_value::<Vec<Model>>(reply["models"].take());
                    let models = models.unwrap_or_default().into_iter().map(|m| (m.id, m.name));
                    app.get_mut::<Generators>().0.insert(key, models.collect());
                },
            );
        }
    }
}

fn generator_name(id: &str, config: &Value) -> String {
    let url = config["baseUrl"].as_str().unwrap_or(id);
    let host = url.split("//").last().and_then(|rest| rest.split('/').next()).unwrap_or(url);
    config["label"].as_str().unwrap_or(host).to_owned()
}

impl<'a> ModelSelect<'a> {
    pub fn new(
        key: &'static str,
        environments: &'a [EnvironmentId],
        current: Option<ModelSelection>,
        change: impl Fn(&mut App, ModelSelection, &mut Tx) + 'static,
    ) -> Self {
        let change = Rc::new(change);
        Self { key, environments, current, instead: None, for_text: false, change }
    }

    /// Only models that can write titles, and the text generators.
    pub fn for_text(mut self) -> Self {
        self.for_text = true;
        self
    }

    /// Words such as "Mixed" or "None" where no single model applies.
    pub fn instead(mut self, words: Option<String>) -> Self {
        self.instead = words;
        self
    }

    fn offered(&self, app: &App, environment: &str, instance: &str, model: &str) -> bool {
        let provider = server::provider(app, environment, instance);
        let hidden = server::model_preferences(app, environment).get(instance);
        provider.is_some_and(|provider| {
            runnable(provider)
                && (!self.for_text || writes_text(provider))
                && provider.models.iter().any(|m| m.slug == model && !m.is_legacy)
                && !hidden.is_some_and(|h| h.hidden_models.iter().any(|slug| slug == model))
        })
    }

    fn options(&self, app: &App) -> Vec<ComboboxOption> {
        let Some((first, rest)) = self.environments.split_first() else { return Vec::new() };
        let mut options = Vec::new();
        for provider in server::providers(app, first) {
            let instance = &provider.instance_id;
            for model in &provider.models {
                let everywhere = std::iter::once(first)
                    .chain(rest)
                    .all(|environment| self.offered(app, environment, instance, &model.slug));
                if everywhere || self.is_current(instance, &model.slug) {
                    let name = provider.display_name.as_ref().unwrap_or(&provider.driver);
                    options.push(
                        ComboboxOption::new(id(instance, &model.slug), &model.name).detail(name),
                    );
                }
            }
        }
        if self.for_text && rest.is_empty() {
            let known = &app.get::<Generators>().0;
            for (instance, config) in &server::settings(app, first).text_generators {
                let models = known.get(&(first.clone(), instance.clone()));
                let name = generator_name(instance, config);
                options.extend(models.into_iter().flatten().map(|(model, label)| {
                    ComboboxOption::new(id(instance, model), label).detail(&name)
                }));
            }
        }
        options
    }

    fn is_current(&self, instance: &str, model: &str) -> bool {
        self.current.as_ref().is_some_and(|c| c.instance_id == instance && c.model == model)
    }

    /// Whether there is anything to choose from.
    pub fn is_empty(&self, app: &App) -> bool {
        self.current.is_none() && !self.has_options(app)
    }

    pub fn has_options(&self, app: &App) -> bool {
        !self.options(app).is_empty()
    }

    pub fn build(self, app: &App) -> El {
        let mut options = self.options(app);
        let single = self.instead.is_none();
        let placeholder = self.instead.clone().unwrap_or_else(|| t(app, "Select a model", &[]));
        let mut select = SearchSelect::new(format!("{}-picker", self.key), t(app, "Model", &[]))
            .placeholder(placeholder)
            .search_placeholder(t(app, "Search models...", &[]))
            .empty(t(app, "No models found", &[]))
            .width(CONTROL_WIDTH)
            .list_width(300.0);
        if let Some(current) = self.current.as_ref().filter(|_| single) {
            let id = id(&current.instance_id, &current.model);
            // A model the server no longer lists still shows by name.
            if !options.iter().any(|option| option.id == id) {
                options.push(ComboboxOption::new(&id, server::readable_slug(&current.model)));
            }
            select = select.current(id);
        }
        let change = self.change.clone();
        let select = select.options(options).on_change(move |app, id, tx| {
            if let Some((instance, model)) = id.split_once('\n') {
                let chosen = ModelSelection {
                    instance_id: instance.into(),
                    model: model.into(),
                    options: None,
                };
                change(app, chosen, tx);
            }
        });
        let traits = if single { self.traits(app) } else { Vec::new() };
        // Beside a short description the menus take a second line instead of squeezing the words.
        let tight = rune::memo::layout_with(crate::frame::CONTENT, |rect| rect[2] < 640.0);
        let menus = row().gap(6.0).items_center().justify_end().flex_wrap().shrink();
        let menus = if tight == Some(true) {
            menus.max_w(CONTROL_WIDTH + 6.0 + TRAIT_WIDTH)
        } else {
            menus
        };
        menus.child(select.build(app).h(CONTROL_HEIGHT)).children(traits)
    }

    /// Effort and the like, for the current model.
    fn traits(&self, app: &App) -> Vec<El> {
        let Some((current, first)) = self.current.as_ref().zip(self.environments.first()) else {
            return Vec::new();
        };
        let provider = server::provider(app, first, &current.instance_id);
        let model = provider.and_then(|p| p.models.iter().find(|m| m.slug == current.model));
        let capabilities = model.and_then(|model| model.capabilities.as_ref());
        let descriptors = capabilities.map_or(&[][..], |found| &found.option_descriptors);
        let set = |id: &str| {
            let (id, current, change) = (id.to_owned(), current.clone(), self.change.clone());
            move |app: &mut App, value: OptionValue, tx: &mut Tx| {
                let mut chosen = current.clone();
                let options = chosen.options.get_or_insert_default();
                options.retain(|option| option.id != id);
                options.push(ModelOption { id: id.clone(), value });
                change(app, chosen, tx);
            }
        };
        let control = |descriptor: &ModelOptionDescriptor| match descriptor {
            ModelOptionDescriptor::Select { id, label, options, current_value, .. } => {
                let chosen = match current.option(id) {
                    Some(OptionValue::Text(chosen)) => Some(chosen.clone()),
                    _ => current_value.clone().or_else(|| {
                        options.iter().find(|choice| choice.is_default).map(|c| c.id.clone())
                    }),
                };
                let set = set(id);
                let select = Select::new(format!("{}-{id}", self.key), label)
                    .size(FieldSize::Sm)
                    .width(TRAIT_WIDTH)
                    .placeholder(label)
                    .on_change(move |app, choice, tx| {
                        set(app, OptionValue::Text(choice.to_owned()), tx);
                    });
                let select = match chosen {
                    Some(chosen) => select.current(chosen),
                    None => select,
                };
                options
                    .iter()
                    .fold(select, |s, choice| s.option(&choice.id, &choice.label))
                    .build(app)
            }
            ModelOptionDescriptor::Boolean { id, label, current_value, .. } => {
                let on = match current.option(id) {
                    Some(OptionValue::Bool(on)) => *on,
                    _ => current_value.unwrap_or(false),
                };
                let set = set(id);
                Toggle::new(format!("{}-{id}", self.key), label, on)
                    .on_change(move |app, on, tx| set(app, OptionValue::Bool(on), tx))
                    .checkbox(app)
            }
        };
        descriptors.iter().map(control).collect()
    }
}

fn id(instance: &str, model: &str) -> String {
    format!("{instance}\n{model}")
}
