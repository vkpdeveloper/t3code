//! A model and its options as a setting, over the models a server offers.

use std::rc::Rc;

use rune::{El, Tx, row};
use t3_core::App;
use t3_prefs::server::{self, AuthStatus, ModelOptionDescriptor, ServerProvider};
use t3_prefs::t;
use t3_prefs::types::{ModelOption, ModelSelection, OptionValue};
use t3_ui::{ComboboxOption, SearchSelect, Select, Toggle};

type Change = Rc<dyn Fn(&mut App, ModelSelection, &mut Tx)>;

/// ```ignore
/// ModelSelect::new("writer-model", &environment, settings.writer.as_ref())
///     .only(|provider| provider.rest["supportsTextGeneration"] == true)
///     .on_change(|app, model, tx| save(app, model, tx))
///     .build(app)
/// ```
#[must_use]
pub struct ModelSelect<'a> {
    key: String,
    environment: &'a str,
    current: Option<&'a ModelSelection>,
    wanted: fn(&ServerProvider) -> bool,
    disabled: bool,
    change: Option<Change>,
}

/// Providers a run can use now.
pub fn runnable(provider: &ServerProvider) -> bool {
    provider.enabled
        && provider.installed
        && provider.auth.status != AuthStatus::Unauthenticated
        && provider.availability.as_deref() != Some("unavailable")
}

pub fn provider_name(provider: &ServerProvider) -> String {
    provider.display_name.clone().unwrap_or_else(|| provider.driver.clone())
}

/// The first model the picker would list, its provider's default first.
pub fn first_model(
    app: &App,
    environment: &str,
    wanted: fn(&ServerProvider) -> bool,
) -> Option<ModelSelection> {
    let preferences = server::model_preferences(app, environment);
    let providers = server::providers(app, environment).iter();
    providers.filter(|p| wanted(p) && runnable(p)).find_map(|provider| {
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

impl<'a> ModelSelect<'a> {
    pub fn new(
        key: impl Into<String>,
        environment: &'a str,
        current: Option<&'a ModelSelection>,
    ) -> Self {
        Self {
            key: key.into(),
            environment,
            current,
            wanted: |_| true,
            disabled: false,
            change: None,
        }
    }

    pub fn only(mut self, wanted: fn(&ServerProvider) -> bool) -> Self {
        self.wanted = wanted;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_change(mut self, run: impl Fn(&mut App, ModelSelection, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(run));
        self
    }

    pub fn build(self, app: &App) -> El {
        let providers = server::providers(app, self.environment);
        let preferences = server::model_preferences(app, self.environment);
        let is_current = |instance: &str, slug: &str| {
            self.current.is_some_and(|c| c.instance_id == instance && c.model == slug)
        };
        let mut options = Vec::new();
        for provider in providers {
            let usable = runnable(provider) && (self.wanted)(provider);
            let hidden = preferences.get(&provider.instance_id).map(|p| &p.hidden_models[..]);
            for model in &provider.models {
                let listed = !model.is_legacy && !hidden.unwrap_or_default().contains(&model.slug);
                if usable && listed || is_current(&provider.instance_id, &model.slug) {
                    let id = format!("{}\n{}", provider.instance_id, model.slug);
                    let option = ComboboxOption::new(id, &model.name);
                    options.push(option.detail(provider_name(provider)));
                }
            }
        }
        let mut select = SearchSelect::new(format!("{}-model", self.key), t(app, "Model", &[]))
            .placeholder(t(app, "Select a model", &[]))
            .search_placeholder(t(app, "Search models...", &[]))
            .empty(t(app, "No models found", &[]))
            .width(t3_ui::CONTROL_WIDTH)
            .list_width(300.0)
            .disabled(self.disabled);
        if let Some(current) = self.current {
            let id = format!("{}\n{}", current.instance_id, current.model);
            // A model the server no longer lists still shows by name.
            if !options.iter().any(|option| option.id == id) {
                options.push(ComboboxOption::new(&id, server::readable_slug(&current.model)));
            }
            select = select.current(id);
        }
        select = select.options(options);
        if let Some(change) = self.change.clone() {
            select = select.on_change(move |app, id, tx| {
                if let Some((instance, model)) = id.split_once('\n') {
                    let chosen = ModelSelection {
                        instance_id: instance.into(),
                        model: model.into(),
                        options: None,
                    };
                    change(app, chosen, tx);
                }
            });
        }
        row()
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .child(select.build(app).h(t3_ui::CONTROL_HEIGHT))
            .children(self.traits(app))
    }

    fn traits(&self, app: &App) -> Vec<El> {
        let Some(current) = self.current else { return Vec::new() };
        let provider = server::provider(app, self.environment, &current.instance_id);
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
                if let Some(change) = &change {
                    change(app, chosen, tx);
                }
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
                    .size(t3_ui::FieldSize::Sm)
                    .width(120.0)
                    .disabled(self.disabled)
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
                    .disabled(self.disabled)
                    .on_change(move |app, on, tx| set(app, OptionValue::Bool(on), tx))
                    .checkbox(app)
            }
        };
        descriptors.iter().map(control).collect()
    }
}
