//! Each connected server's settings, providers and config, followed live.
//!
//! ```ignore
//! let auto_pull = server::settings(app, &env).default_auto_pull;
//! server::update(app, tx, &env, |settings| settings.default_auto_pull = true);
//! app.on::<server::ServerSettingsChanged>(|app, tx, changed| ..);
//! ```
//!
//! A change shows at once and goes to the server through `server.updateSettings`. If the server
//! refuses it, the old value comes back and [`SaveFailed`](crate::SaveFailed) is emitted.

mod names;
mod patch;
mod provider;
mod settings;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

use rune::Tx;
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription, intent};

pub use names::*;
pub use provider::*;
pub use settings::*;

use crate::SaveFailed;
use crate::decode::{lenient, list, to_map};
use crate::keys::{Binding, bindings_from_wire};
use crate::types::{FavoriteModel, ModelPreferencesByProvider};

type Json = Map<String, Value>;

/// [`settings`] of this environment differ, whether from here or another client.
#[derive(Clone, Debug)]
pub struct ServerSettingsChanged {
    pub environment: EnvironmentId,
}

/// The result of the last queued edit to one provider.
#[derive(Clone, Debug)]
pub struct ProviderSave {
    pub environment: EnvironmentId,
    pub instance: String,
    pub saved: bool,
}

/// [`providers`] of this environment differ.
#[derive(Clone, Debug)]
pub struct ProvidersChanged {
    pub environment: EnvironmentId,
}

/// [`config`] of this environment differs.
#[derive(Clone, Debug)]
pub struct ServerConfigChanged {
    pub environment: EnvironmentId,
}

#[derive(Default)]
struct Servers {
    by_id: HashMap<EnvironmentId, Server>,
    primary: Option<EnvironmentId>,
    next_patch: u64,
}

#[derive(Default)]
struct Server {
    config: Json,
    /// What the server last sent; `settings` is this with `unsent` on top.
    confirmed: Json,
    settings: ServerSettings,
    providers: Arc<[ServerProvider]>,
    bindings: Option<Arc<[Binding]>>,
    unsent: VecDeque<Patch>,
    subscription: Option<Subscription>,
    loaded: bool,
}

struct Patch {
    id: u64,
    patch: Json,
    /// One provider account to add, change or remove.
    instance: Option<Value>,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Servers::default());
    app.on::<intent::Connected>(|app, _, connected| follow(app, &connected.0));
    app.on::<intent::Disconnected>(|app, tx, gone| {
        let Some(server) = app.get_mut::<Servers>().by_id.get_mut(&gone.0) else {
            return;
        };
        server.subscription = None;
        let lost = !server.unsent.is_empty();
        server.unsent.clear();
        server.settings = lenient(&server.confirmed);
        if lost {
            app.emit(
                tx,
                SaveFailed {
                    message: "The server disconnected before the setting was saved.".into(),
                },
            );
            app.emit(tx, ServerSettingsChanged { environment: gone.0.clone() });
        }
    });
}

fn server<'a>(app: &'a App, environment: &str) -> Option<&'a Server> {
    app.try_get::<Servers>()?.by_id.get(environment)
}

/// Whether the server has sent its settings. Until then everything here reads as the defaults.
pub fn is_loaded(app: &App, environment: &str) -> bool {
    server(app, environment).is_some_and(|server| server.loaded)
}

/// Whether the server lets this person make guest links. It refuses them while the beta is off, and
/// guests arrive through T3 Connect.
pub fn can_share_with_guests(app: &App, environment: &str) -> bool {
    let policy = config(app, environment).and_then(|config| config.get("managedPolicy"));
    settings(app, environment).guest_sharing_enabled
        && policy.is_none_or(|policy| policy["limits"]["connect"] != false)
}

pub fn settings<'a>(app: &'a App, environment: &str) -> &'a ServerSettings {
    static DEFAULTS: OnceLock<ServerSettings> = OnceLock::new();
    match server(app, environment) {
        Some(server) => &server.settings,
        None => DEFAULTS.get_or_init(ServerSettings::default),
    }
}

/// The settings that apply in a project: the environment's with the project's overrides on top.
/// `mcp_servers` and `disabled_skills` stay the environment's; a project changes those per name,
/// in `project_settings_overrides`.
pub fn project_settings(app: &App, environment: &str, project: &str) -> ServerSettings {
    let settings = settings(app, environment);
    let Some(overrides) = settings.project_settings_overrides.get(project) else {
        return settings.clone();
    };
    let mut merged = to_map(settings);
    let scoped = overrides.iter().filter(|(key, _)| PROJECT_SETTINGS.contains(&key.as_str()));
    merged.extend(scoped.map(|(key, value)| (key.clone(), value.clone())));
    lenient(&merged)
}

pub fn providers<'a>(app: &'a App, environment: &str) -> &'a [ServerProvider] {
    server(app, environment).map_or(&[], |server| &server.providers)
}

pub fn provider<'a>(app: &'a App, environment: &str, instance: &str) -> Option<&'a ServerProvider> {
    providers(app, environment).iter().find(|provider| provider.instance_id == instance)
}

/// The rest of the server's config as it sent it: `environment`, `auth`, `cwd`, `issues`,
/// `availableEditors`, `environmentThemes`, `usageLimitSources`, `hostPressure` and so on, but not
/// `settings`, `providers` or `keybindings`.
pub fn config<'a>(app: &'a App, environment: &str) -> Option<&'a Map<String, Value>> {
    server(app, environment).filter(|server| server.loaded).map(|server| &server.config)
}

/// Whether a machine has a folder for threads without a project.
pub fn has_scratch(app: &App, environment: &str) -> bool {
    config(app, environment)
        .and_then(|config| config.get("scratchWorkspaceRoot"))
        .is_some_and(Value::is_string)
}

/// Whether a project is the folder for threads without a project.
pub fn is_scratch(app: &App, environment: &str, workspace_root: &str) -> bool {
    let plain = |path: &str| path.trim_end_matches(['/', '\\']).to_owned();
    let root = config(app, environment).and_then(|it| it.get("scratchWorkspaceRoot")?.as_str());
    root.is_some_and(|root| plain(root) == plain(workspace_root))
}

/// A flag in the server's `environment.capabilities`, false when it is older than the feature.
pub fn capability(app: &App, environment: &str, name: &str) -> bool {
    config(app, environment).is_some_and(|config| {
        config.get("environment").is_some_and(|e| e["capabilities"][name] == true)
    })
}

pub fn any_capability(app: &App, name: &str) -> bool {
    app.environments.keys().any(|id| capability(app, id, name))
}

/// Whether the server has a setting at all. T3 Code's own server lacks some that ours has, such as
/// `botsEnabled`, and with them everything they turn on.
pub fn has_setting(app: &App, environment: &str, key: &str) -> bool {
    server(app, environment).is_some_and(|server| server.confirmed.contains_key(key))
}

/// Whether any connected server has a setting.
pub fn any_has_setting(app: &App, key: &str) -> bool {
    app.environments.keys().any(|environment| has_setting(app, environment, key))
}

pub(crate) fn bindings(app: &App, environment: &str) -> Option<Arc<[Binding]>> {
    server(app, environment)?.bindings.clone()
}

pub(crate) fn set_bindings(app: &mut App, environment: &str, bindings: Arc<[Binding]>) {
    if let Some(server) = app.get_mut::<Servers>().by_id.get_mut(environment) {
        server.bindings = Some(bindings);
    }
}

/// The server whose shortcuts and app-wide choices this window follows: the one given to
/// [`set_primary_environment`], else one on this machine, else the first by id.
pub fn primary_environment(app: &App) -> Option<EnvironmentId> {
    let chosen = app.try_get::<Servers>().and_then(|servers| servers.primary.as_ref());
    if let Some(chosen) = chosen.filter(|id| app.environments.contains_key(*id)) {
        return Some(chosen.clone());
    }
    let local = |base: &str| {
        ["://127.0.0.1", "://localhost", "://[::1]"].iter().any(|host| base.contains(host))
    };
    let ranked = app.environments.iter().map(|(id, env)| (!local(&env.http_base), id));
    ranked.min().map(|(_, id)| id.clone())
}

/// Whether a server runs on this computer: then it and the app share a folder with its id in it.
pub fn is_local(environment: &str) -> bool {
    std::fs::read_to_string(crate::state_dir().join("environment-id"))
        .is_ok_and(|id| id.trim() == environment)
}

pub fn set_primary_environment(app: &mut App, tx: &mut Tx, environment: EnvironmentId) {
    app.get_mut::<Servers>().primary = Some(environment);
    app.emit(tx, crate::keys::KeybindingsChanged);
}

/// Changes a server's settings, sending only what differs. Themes, sidebar defaults and the
/// telemetry tier have their own server methods and are ignored here.
pub fn update(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    change: impl FnOnce(&mut ServerSettings),
) {
    let before = settings(app, environment);
    let mut after = before.clone();
    change(&mut after);
    let changes = patch::between(before, &after);
    patch(app, tx, environment, changes);
}

/// Changes settings for one project; what differs from [`project_settings`] becomes an override.
/// Settings outside [`PROJECT_SETTINGS`] are ignored.
pub fn update_project(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    project: &str,
    change: impl FnOnce(&mut ServerSettings),
) {
    let before = project_settings(app, environment, project);
    let mut after = before.clone();
    change(&mut after);
    let mut changes = patch::changed(&to_map(&before), &to_map(&after));
    changes.retain(|key, _| PROJECT_SETTINGS.contains(&key.as_str()));
    update(app, tx, environment, |settings| {
        if !changes.is_empty() {
            settings.project_settings_overrides.entry(project.into()).or_default().extend(changes);
        }
    });
}

/// Lets a project follow the environment again for one setting, by wire name.
pub fn clear_project_override(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    project: &str,
    key: &str,
) {
    update(app, tx, environment, |settings| {
        if let Some(overrides) = settings.project_settings_overrides.get_mut(project) {
            overrides.remove(key);
            if overrides.is_empty() {
                settings.project_settings_overrides.remove(project);
            }
        }
    });
}

/// Sends a `ServerSettingsPatch` as it is, for the actions [`update`] cannot express, such as
/// `setMcpServerEager`. Changes go one at a time, in order.
pub fn patch(app: &mut App, tx: &mut Tx, environment: &str, patch: Map<String, Value>) {
    if !patch.is_empty() {
        enqueue(app, tx, environment, patch, None);
    }
}

/// Adds or changes one provider account, or removes it with `None`, leaving the others alone.
pub fn set_provider_instance(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    id: &str,
    instance: Option<&ProviderInstance>,
) {
    let mutation = match instance {
        Some(instance) => json!({"operation": "upsert", "instanceId": id, "instance": instance}),
        None => json!({"operation": "remove", "instanceId": id}),
    };
    enqueue(app, tx, environment, Map::new(), Some(mutation));
}

/// The server's favorites, or this device's while the server has none.
pub fn favorite_models<'a>(app: &'a App, environment: &str) -> &'a [FavoriteModel] {
    let on_server = settings(app, environment).favorites.as_ref();
    on_server.unwrap_or(&crate::client::settings(app).favorites)
}

/// The server's hidden and ordered models, or this device's while the server has none.
pub fn model_preferences<'a>(app: &'a App, environment: &str) -> &'a ModelPreferencesByProvider {
    let on_server = settings(app, environment).provider_model_preferences.as_ref();
    on_server.unwrap_or(&crate::client::settings(app).provider_model_preferences)
}

pub fn set_favorite_model(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    model: &FavoriteModel,
    favorite: bool,
) {
    let change = json!({"provider": model.provider, "model": model.model, "favorite": favorite});
    model_action(app, tx, environment, "setModelFavorites", json!([change]));
}

pub fn set_model_hidden(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    model: &FavoriteModel,
    hidden: bool,
) {
    let change = json!({"provider": model.provider, "model": model.model, "hidden": hidden});
    model_action(app, tx, environment, "setModelsHidden", json!([change]));
}

pub fn set_model_order(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    provider: &str,
    order: &[String],
) {
    let change = json!({"provider": provider, "modelOrder": order});
    model_action(app, tx, environment, "setProviderModelOrder", change);
}

/// Carries this device's older choices along the first time, or the server would start empty.
fn model_action(app: &mut App, tx: &mut Tx, environment: &str, action: &str, change: Value) {
    let mut changes = Map::from_iter([(action.to_owned(), change)]);
    let on_server = settings(app, environment);
    if on_server.favorites.is_none() || on_server.provider_model_preferences.is_none() {
        let device = crate::client::settings(app);
        let choices = json!({
            "favorites": device.favorites,
            "providerModelPreferences": device.provider_model_preferences,
        });
        changes.insert("migrateModelPreferences".into(), choices);
    }
    patch(app, tx, environment, changes);
}

fn enqueue(app: &mut App, tx: &mut Tx, environment: &str, patch: Json, instance: Option<Value>) {
    let connected = app.environments.get_key_value(environment).map(|(id, _)| id.clone());
    let (Some(environment), true) = (connected, is_loaded(app, environment)) else {
        app.emit(tx, SaveFailed { message: "The server is not connected.".into() });
        return;
    };
    let servers = app.get_mut::<Servers>();
    servers.next_patch += 1;
    let id = servers.next_patch;
    let Some(server) = servers.by_id.get_mut(&environment) else {
        return;
    };
    let idle = server.unsent.is_empty();
    server.unsent.push_back(Patch { id, patch, instance });
    server.show();
    if idle {
        send_next(app, &environment);
    }
    app.emit(tx, ServerSettingsChanged { environment });
}

fn send_next(app: &App, environment: &EnvironmentId) {
    let Some(next) = server(app, environment).and_then(|server| server.unsent.front()) else {
        return;
    };
    let mut payload = json!({"patch": next.patch});
    if let Some(instance) = &next.instance {
        payload["providerInstanceMutation"] = instance.clone();
    }
    let (id, to) = (next.id, environment.clone());
    app.call(environment, "server.updateSettings", payload, move |app, tx, result| {
        settle(app, tx, to, id, result);
    });
}

fn settle(
    app: &mut App,
    tx: &mut Tx,
    environment: EnvironmentId,
    id: u64,
    result: Result<Value, RpcError>,
) {
    let Some(server) = app.get_mut::<Servers>().by_id.get_mut(&environment) else {
        return;
    };
    // Already given up on, when the connection closed.
    if server.unsent.front().is_none_or(|patch| patch.id != id) {
        return;
    }
    let instance = server
        .unsent
        .pop_front()
        .and_then(|patch| patch.instance)
        .and_then(|mutation| mutation["instanceId"].as_str().map(str::to_owned))
        .filter(|id| {
            !server
                .unsent
                .iter()
                .any(|patch| patch.instance.as_ref().is_some_and(|next| next["instanceId"] == *id))
        });
    let failed = match result {
        Ok(Value::Object(settings)) => {
            server.confirmed = settings;
            None
        }
        Ok(_) => None,
        Err(why) => Some(format!("Could not save the setting: {why}")),
    };
    server.show();
    send_next(app, &environment);
    if let Some(instance) = instance {
        app.emit(
            tx,
            ProviderSave { environment: environment.clone(), instance, saved: failed.is_none() },
        );
    }
    app.emit(tx, ServerSettingsChanged { environment });
    if let Some(message) = failed {
        app.emit(tx, SaveFailed { message });
    }
}

impl Server {
    fn show(&mut self) {
        let mut settings = self.confirmed.clone();
        for change in &self.unsent {
            patch::apply(&mut settings, &change.patch);
            if let Some(instance) = &change.instance {
                let id = instance["instanceId"].as_str().unwrap_or_default();
                let config = instance.get("instance").cloned().unwrap_or(Value::Null);
                if let Some(Value::Object(all)) = settings.get_mut("providerInstances") {
                    match config {
                        Value::Null => drop(all.remove(id)),
                        config => drop(all.insert(id.into(), config)),
                    }
                }
            }
        }
        self.settings = lenient(&settings);
    }
}

/// A config event, decoded away from the UI thread.
enum Update {
    Snapshot {
        config: Json,
        settings: Json,
        providers: Vec<ServerProvider>,
        bindings: Vec<Binding>,
    },
    Settings(Json),
    Providers(Vec<ServerProvider>),
    Keybindings {
        bindings: Vec<Binding>,
        issues: Value,
    },
    /// Fields that replace the ones in the config.
    Config(Json),
}

fn decode(mut event: Value) -> Option<Update> {
    let kind = event["type"].as_str()?.to_owned();
    if kind == "snapshot" {
        let Value::Object(mut config) = event["config"].take() else {
            return None;
        };
        let providers = list(config.remove("providers").as_ref());
        let bindings = bindings_from_wire(config.remove("keybindings").as_ref());
        let Some(Value::Object(settings)) = config.remove("settings") else {
            return None;
        };
        return Some(Update::Snapshot { config, settings: normal(settings), providers, bindings });
    }
    let Value::Object(mut payload) = event["payload"].take() else {
        return None;
    };
    let one = |name: &str, value: Option<Value>| {
        Some(Update::Config(Map::from_iter([(name.to_owned(), value?)])))
    };
    match kind.as_str() {
        "settingsUpdated" => match payload.remove("settings")? {
            Value::Object(settings) => Some(Update::Settings(normal(settings))),
            _ => None,
        },
        "providerStatuses" => Some(Update::Providers(list(payload.get("providers")))),
        "keybindingsUpdated" => Some(Update::Keybindings {
            bindings: bindings_from_wire(payload.get("keybindings")),
            issues: payload.remove("issues").unwrap_or_else(|| json!([])),
        }),
        "environmentThemesUpdated" => one("environmentThemes", payload.remove("themes")),
        "usageLimitSourcesUpdated" => one("usageLimitSources", payload.remove("sources")),
        "hostPressureUpdated" => one("hostPressure", Some(payload.into())),
        "discoveryUpdated" => Some(Update::Config(payload)),
        _ => None,
    }
}

/// Fills in what an older server leaves out where that means something other than the default.
fn normal(mut settings: Json) -> Json {
    settings.entry("promptSuggestionsEnabled").or_insert(false.into());
    if !settings.contains_key("idleCompaction") {
        let mode = match settings.get("compactIdleThreads") {
            Some(Value::String(mode)) => mode.clone(),
            Some(Value::Bool(true)) => "beforeCacheExpires".into(),
            _ => "onReturn".into(),
        };
        settings.insert("idleCompaction".into(), mode.into());
    }
    settings
}

fn follow(app: &mut App, environment: &EnvironmentId) {
    let (Some(connected), Some(handle)) = (app.environments.get(environment), app.handle.clone())
    else {
        return;
    };
    let id = environment.clone();
    let payload =
        json!({"environmentThemes": true, "usageLimitSources": true, "hostPressure": true});
    let on = move |event| {
        // The subscription ends with the connection, and the next one starts another.
        let StreamEvent::Values(events) = event else {
            return;
        };
        let updates: Vec<Update> = events.into_iter().filter_map(decode).collect();
        let id = id.clone();
        handle.update(move |app: &mut App, tx: &mut Tx| {
            for update in updates {
                receive(app, tx, &id, update);
            }
        });
    };
    let subscription = connected.client.subscribe("subscribeServerConfig", payload, on);
    let server = app.get_mut::<Servers>().by_id.entry(environment.clone()).or_default();
    server.subscription = Some(subscription);
}

fn receive(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, update: Update) {
    let Some(server) = app.get_mut::<Servers>().by_id.get_mut(environment) else {
        return;
    };
    let (mut settings, mut providers, mut config, mut bindings) = (false, false, false, false);
    match update {
        Update::Snapshot { config: new, settings: confirmed, providers: all, bindings: rules } => {
            // These arrive by their own events, and a new snapshot does not repeat them.
            let mut old = std::mem::replace(&mut server.config, new);
            for key in ["environmentThemes", "usageLimitSources"] {
                if let (Some(value), false) = (old.remove(key), server.config.contains_key(key)) {
                    server.config.insert(key.into(), value);
                }
            }
            server.confirmed = confirmed;
            server.providers = all.into();
            server.bindings = Some(rules.into());
            server.loaded = true;
            (settings, providers, config, bindings) = (true, true, true, true);
        }
        Update::Settings(confirmed) => {
            server.confirmed = confirmed;
            settings = true;
        }
        Update::Providers(all) => {
            server.providers = all.into();
            providers = true;
        }
        Update::Keybindings { bindings: rules, issues } => {
            server.bindings = Some(rules.into());
            server.config.insert("issues".into(), issues);
            (config, bindings) = (true, true);
        }
        Update::Config(fields) => {
            server.config.extend(fields);
            config = true;
        }
    }
    let environment = || environment.clone();
    if settings {
        server.show();
        app.emit(tx, ServerSettingsChanged { environment: environment() });
    }
    if providers {
        app.emit(tx, ProvidersChanged { environment: environment() });
    }
    if bindings {
        app.emit(tx, crate::keys::KeybindingsChanged);
    }
    if config {
        app.emit(tx, ServerConfigChanged { environment: environment() });
    }
}
