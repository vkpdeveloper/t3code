//! Model services that write short text without an agent: what is saved, and checking one.

use std::collections::{BTreeMap, HashMap};

use rune::{TextEdit, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_ui::{Brand, Toast, open, toast};

use crate::address;
use crate::catalog::DRIVERS;
use crate::instances::unused;
use crate::secret::{SecretEdit, Typed};

pub struct Preset {
    pub id: &'static str,
    pub label: &'static str,
    kind: &'static str,
    /// Empty for a server of one's own.
    base_url: &'static str,
    pub mark: Option<Brand>,
}

const COMPATIBLE: &str = "openaiCompatible";
pub const PRESETS: [Preset; 4] = [
    Preset {
        id: "openai",
        label: "OpenAI",
        kind: COMPATIBLE,
        base_url: "https://api.openai.com/v1",
        mark: Some(Brand::OpenAi),
    },
    Preset {
        id: "openrouter",
        label: "OpenRouter",
        kind: COMPATIBLE,
        base_url: "https://openrouter.ai/api/v1",
        mark: Some(Brand::OpenRouter),
    },
    Preset {
        id: "anthropic",
        label: "Anthropic",
        kind: "anthropic",
        base_url: "https://api.anthropic.com/v1",
        mark: Some(Brand::Anthropic),
    },
    Preset {
        id: "custom",
        label: "Custom (OpenAI-compatible)",
        kind: COMPATIBLE,
        base_url: "",
        mark: None,
    },
];

/// A saved service, with its key masked.
#[derive(Clone, Copy)]
pub struct Saved<'a>(pub &'a Value);

impl<'a> Saved<'a> {
    fn text(self, key: &str) -> &'a str {
        self.0.get(key).and_then(Value::as_str).unwrap_or_default()
    }

    pub fn base_url(self) -> &'a str {
        self.text("baseUrl")
    }

    pub fn is_on(self) -> bool {
        self.0["enabled"] != false
    }

    pub fn name(self, app: &App) -> String {
        name(app, self.text("label"), self.text("kind"), self.base_url())
    }

    pub fn mark(self) -> Option<Brand> {
        mark(self.text("kind"), self.base_url())
    }
}

fn name(app: &App, label: &str, kind: &str, base_url: &str) -> String {
    let known = PRESETS.iter().find(|preset| preset.base_url == base_url && preset.kind == kind);
    match known {
        _ if !label.is_empty() => label.to_owned(),
        Some(preset) => t!(app, preset.label),
        None => address::parse(base_url).map_or_else(|| base_url.to_owned(), |url| url.host),
    }
}

/// The service behind an address; `None` for a server without a logo here.
fn mark(kind: &str, base_url: &str) -> Option<Brand> {
    if kind == "anthropic" {
        return Some(Brand::Anthropic);
    }
    let url = address::parse(base_url)?;
    match url.name.as_str() {
        "openrouter.ai" => Some(Brand::OpenRouter),
        name if name.ends_with(".openrouter.ai") => Some(Brand::OpenRouter),
        "api.openai.com" => Some(Brand::OpenAi),
        name if url.port == Some("11434") || name.contains("ollama") => Some(Brand::Ollama),
        _ => None,
    }
}

fn is_base_url(url: &str) -> bool {
    url.len() <= 2048 && address::parse(url).is_some_and(|url| !url.has_login && !url.has_query)
}

pub fn saved<'a>(app: &'a App, env: &str) -> &'a Map<String, Value> {
    &server::settings(app, env).text_generators
}

#[derive(Default)]
pub struct Generators {
    pub wizard: Option<Wizard>,
    pub viewing: Option<Viewing>,
    /// Drops the answers to a dialog that has been closed since.
    opened: u64,
}

pub struct Wizard {
    pub env: EnvironmentId,
    /// Set once saved, so changing it after Back changes the same one.
    pub id: Option<String>,
    /// What was saved when the dialog opened.
    pub editing: Option<Value>,
    pub preset: usize,
    pub base_url: TextEdit,
    pub label: TextEdit,
    pub key: SecretEdit,
    pub is_connected: bool,
    pub checking: bool,
    pub problem: Option<String>,
    /// How many models it answered with.
    pub models: usize,
    number: u64,
    /// The answer to "Test", by the model that was asked. `None` while it is on its way.
    pub tests: HashMap<String, Option<Result<(), String>>>,
}

pub struct Viewing {
    pub env: EnvironmentId,
    pub id: String,
    pub models: Option<Result<Vec<Model>, String>>,
    pub refreshing: bool,
    pub filter: TextEdit,
    number: u64,
}

#[derive(Clone)]
pub struct Model {
    pub id: String,
    pub name: String,
}

pub const WIZARD: &str = "text-generator";
pub const MODELS: &str = "text-generator-models";

pub fn edit(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: Option<&str>) {
    let editing = id.and_then(|id| saved(app, env).get(id).cloned());
    let text = |key: &str| {
        let value = editing.as_ref().and_then(|saved| saved[key].as_str());
        TextEdit::new(value.unwrap_or_default())
    };
    let state = app.get_mut::<Generators>();
    state.opened += 1;
    state.wizard = Some(Wizard {
        env: env.clone(),
        id: id.map(str::to_owned),
        preset: 0,
        base_url: text("baseUrl"),
        label: text("label"),
        key: SecretEdit::of(editing.as_ref().map_or(&Value::Null, |saved| &saved["apiKey"])),
        editing,
        is_connected: false,
        checking: false,
        problem: None,
        models: 0,
        number: state.opened,
        tests: HashMap::new(),
    });
    open(app, tx, WIZARD);
}

impl Wizard {
    fn preset(&self) -> &'static Preset {
        &PRESETS[self.preset]
    }

    /// The known services have a fixed address.
    pub fn asks_address(&self) -> bool {
        match &self.editing {
            Some(saved) => matches!(Saved(saved).mark(), None | Some(Brand::Ollama)),
            None => self.preset().id == "custom",
        }
    }

    pub fn needs_key(&self) -> bool {
        self.editing.is_none() && self.preset().id != "custom"
    }

    fn address(&self) -> &str {
        if self.editing.is_some() || self.asks_address() {
            self.base_url.text.trim()
        } else {
            self.preset().base_url
        }
    }

    fn kind(&self) -> &str {
        self.editing.as_ref().map_or(self.preset().kind, |saved| Saved(saved).text("kind"))
    }

    pub fn name(&self, app: &App) -> String {
        name(app, self.label.text.trim(), self.kind(), self.address())
    }

    pub fn is_ready(&self) -> bool {
        is_base_url(self.address())
            && self.key.typed() != Typed::InvalidReference
            && (!self.needs_key() || !self.key.is_empty())
    }

    /// Someone else removed it; saving would bring it back.
    pub fn is_gone(&self, app: &App) -> bool {
        self.id.as_ref().is_some_and(|id| !saved(app, &self.env).contains_key(id))
    }

    fn wire(&self) -> Value {
        let key = self.key.value();
        let enabled = self.editing.as_ref().is_none_or(|saved| Saved(saved).is_on());
        let mut entry = json!({
            "kind": self.kind(),
            "baseUrl": self.address(),
            "apiKey": if key.is_null() { "".into() } else { key },
            "enabled": enabled,
        });
        let label = self.label.text.trim();
        if !label.is_empty() {
            entry["label"] = label.into();
        }
        entry
    }
}

pub fn wizard(app: &mut App) -> Option<&mut Wizard> {
    app.get_mut::<Generators>().wizard.as_mut()
}

/// The settings patch for one entry. Servers that know `update` refuse to bring back an entry that
/// was removed meanwhile.
fn entry_patch(app: &App, env: &str, id: &str, entry: Value, is_new: bool) -> Map<String, Value> {
    let updates = !is_new && server::capability(app, env, "textGeneratorUpdates");
    let entry = if updates { json!({ "update": entry }) } else { entry };
    let entries = Map::from_iter([(id.to_owned(), entry)]);
    Map::from_iter([("textGenerators".to_owned(), entries.into())])
}

pub fn set_on(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: &str, on: bool) {
    let Some(mut entry) = saved(app, env).get(id).cloned() else { return };
    entry["enabled"] = on.into();
    let patch = entry_patch(app, env, id, entry, false);
    server::patch(app, tx, env, patch);
}

pub fn remove(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: &str) {
    let patch = Map::from_iter([("textGenerators".to_owned(), json!({ id: null }))]);
    server::patch(app, tx, env, patch);
}

fn new_id(app: &App, env: &str, base: &str) -> String {
    let settings = server::settings(app, env);
    let taken = settings.provider_instances.keys().chain(settings.text_generators.keys()).cloned();
    let reported = server::providers(app, env).iter().map(|provider| provider.instance_id.clone());
    let drivers = DRIVERS.iter().map(|driver| driver.id.to_owned());
    unused(base, "-", &taken.chain(reported).chain(drivers).collect())
}

/// Asks the service for its models, and saves it once it answers.
pub fn connect(app: &mut App, _: &mut Tx) {
    let Some(now) = app.get::<Generators>().wizard.as_ref() else { return };
    if !now.is_ready() || now.checking || now.is_gone(app) {
        return;
    }
    let is_new = now.id.is_none();
    let id = now.id.clone().unwrap_or_else(|| new_id(app, &now.env, now.preset().id));
    let (env, number, entry) = (now.env.clone(), now.number, now.wire());
    if let Some(wizard) = wizard(app) {
        wizard.checking = true;
        wizard.problem = None;
    }
    let payload = json!({ "id": id, "config": entry });
    app.call(&env.clone(), "server.listTextGeneratorModels", payload, move |app, tx, reply| {
        let Some(now) = wizard(app).filter(|wizard| wizard.number == number) else { return };
        now.checking = false;
        let found = match reply {
            Ok(found) => found["models"].as_array().map_or(0, Vec::len),
            Err(why) => {
                now.problem = Some(why.to_string());
                return;
            }
        };
        // It may have been removed while the service answered.
        if !is_new && !saved(app, &env).contains_key(&id) {
            return;
        }
        let patch = entry_patch(app, &env, &id, entry, is_new);
        server::patch(app, tx, &env, patch);
        if let Some(wizard) = wizard(app) {
            wizard.id = Some(id);
            wizard.models = found;
            wizard.is_connected = true;
        }
        tx.animated();
    });
}

pub fn test_key(id: &str, model: &str) -> String {
    format!("{id}:{model}")
}

pub fn test(app: &mut App, id: &str, model: &str) {
    let key = test_key(id, model);
    let Some(now) = wizard(app) else { return };
    now.tests.insert(key.clone(), None);
    let (env, number) = (now.env.clone(), now.number);
    let payload = json!({ "id": id, "test": true, "model": model });
    app.call(&env, "server.listTextGeneratorModels", payload, move |app, _, reply| {
        if let Some(now) = wizard(app).filter(|wizard| wizard.number == number) {
            now.tests.insert(key, Some(reply.map(|_| ()).map_err(|why| why.to_string())));
        }
    });
}

pub fn show_models(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: &str) {
    let state = app.get_mut::<Generators>();
    state.opened += 1;
    state.viewing = Some(Viewing {
        env: env.clone(),
        id: id.to_owned(),
        models: None,
        refreshing: false,
        filter: TextEdit::default(),
        number: state.opened,
    });
    open(app, tx, MODELS);
    load_models(app, false);
}

pub fn load_models(app: &mut App, refresh: bool) {
    let Some(now) = app.get_mut::<Generators>().viewing.as_mut() else { return };
    now.refreshing = refresh;
    let (env, id, number) = (now.env.clone(), now.id.clone(), now.number);
    let payload = if refresh { json!({ "id": id, "refresh": true }) } else { json!({ "id": id }) };
    app.call(&env.clone(), "server.listTextGeneratorModels", payload, move |app, tx, reply| {
        let viewing = app.get_mut::<Generators>().viewing.as_mut();
        let Some(now) = viewing.filter(|now| now.number == number) else { return };
        now.refreshing = false;
        let read = |model: &Value| {
            let id = model["id"].as_str()?.to_owned();
            Some(Model { name: model["name"].as_str().unwrap_or(&id).to_owned(), id })
        };
        match reply {
            Ok(value) => {
                let models = value["models"].as_array().into_iter().flatten().filter_map(read);
                now.models = Some(Ok(models.collect()));
            }
            // A failed refresh leaves the list that is there.
            Err(why) if matches!(now.models, Some(Ok(_))) => {
                let name = saved(app, &env).get(&id).map(|saved| Saved(saved).name(app));
                let title = t!(app, "Couldn't load {name} models", name = name.unwrap_or(id));
                toast(app, tx, Toast::error(title).description(why.to_string()));
            }
            Err(why) => now.models = Some(Err(why.to_string())),
        }
    });
}

/// The entries by name, for a list that does not jump when one is renamed on the server.
pub fn sorted<'a>(app: &'a App, env: &str) -> BTreeMap<&'a str, Saved<'a>> {
    saved(app, env).iter().map(|(id, entry)| (id.as_str(), Saved(entry))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_is_known_by_its_address() {
        assert!(mark(COMPATIBLE, "https://api.openai.com/v1") == Some(Brand::OpenAi));
        assert!(mark(COMPATIBLE, "http://localhost:11434/v1") == Some(Brand::Ollama));
        assert!(mark("anthropic", "https://proxy.example") == Some(Brand::Anthropic));
        assert!(mark(COMPATIBLE, "https://llm.example/v1").is_none());
    }

    #[test]
    fn a_base_url_has_no_login_or_query() {
        assert!(is_base_url("https://api.example.com/v1"));
        assert!(!is_base_url("https://me@api.example.com/v1"));
        assert!(!is_base_url("https://api.example.com/v1?key=x"));
        assert!(!is_base_url(""));
    }
}
