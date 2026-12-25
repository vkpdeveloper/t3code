//! The voice that reads replies aloud.

mod options;

use std::collections::HashMap;

use rune::{El, Tx, col, el, row};
use serde::Deserialize;
use serde_json::json;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::client::{self, ReadAloudProvider};
use t3_prefs::{t, t_in};
use t3_ui::{
    CONTROL_WIDTH, ComboboxOption, Icon, MenuItem, Placement, SearchSelect, SettingsRow,
    SettingsSection, after, menu,
};

use super::destination::{Trigger, brand_of, manage, servers};
use super::keys::{self, Purpose};
use super::models::{self, Act, Card, Filter, Sort, fact};
use super::{VoicePage, engine, state};
use crate::http::{self, Body, Failure, LONG, SHORT, provider_name};
use crate::pages::controls::take_draft;
use crate::pages::on_open;
use crate::pages::scoped::{device_locked, device_row};
use crate::read_aloud::{self as reader};

const PROVIDERS: [&str; 3] = ["xai", "openrouter", "elevenlabs"];

#[derive(Default)]
pub struct Speech {
    /// What `catalog` belongs to.
    source: Option<(EnvironmentId, String)>,
    catalog: Catalog,
    failed: bool,
    loaded: bool,
    /// The server has no key for the chosen service.
    keyless: bool,
    filter: Filter,
    /// What a model could not do, by its id. The field for own files uses an empty one.
    errors: HashMap<String, String>,
    requested: Option<String>,
    busy: bool,
    following: bool,
    revision: u64,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Catalog {
    default_model: String,
    supports_model_selection: bool,
    supports_voice_selection: bool,
    error: Option<String>,
    models: Vec<Model>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Model {
    id: String,
    name: String,
    description: String,
    voices: Vec<String>,
    voice_names: HashMap<String, String>,
    languages: Vec<String>,
    recommended: bool,
    /// Only for models that run on the server.
    install: Option<Install>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Install {
    state: String,
    size: f64,
    downloaded: f64,
    linked_from: Option<String>,
}

impl Install {
    fn working(&self) -> bool {
        matches!(self.state.as_str(), "downloading" | "verifying")
    }

    fn percent(&self) -> u64 {
        if self.size > 0.0 {
            (self.downloaded / self.size * 100.0).clamp(0.0, 100.0) as u64
        } else {
            0
        }
    }
}

pub fn label(provider: &str) -> &'static str {
    if provider == "xai" { "Grok TTS" } else { provider_name(provider) }
}

/// The server and service that read now, unless that is off or this device's own.
fn source(app: &App) -> Option<(EnvironmentId, String)> {
    let settings = &client::settings(app).read_aloud;
    if matches!(settings.provider, ReadAloudProvider::Off | ReadAloudProvider::System) {
        return None;
    }
    let server = EnvironmentId::from(settings.environment_id.as_deref()?);
    Some((server, settings.provider.as_str().to_owned()))
}

fn speech(app: &mut App) -> &mut Speech {
    &mut state(app).speech
}

fn change(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut client::ReadAloud)) {
    reader::stop(app);
    client::update(app, tx, |settings| change(&mut settings.read_aloud));
    tx.animated();
}

pub fn choose(app: &mut App, tx: &mut Tx, provider: ReadAloudProvider, server: Option<String>) {
    take_draft(app, options::VOICE);
    change(app, tx, |settings| {
        settings.provider = provider;
        settings.environment_id = server;
        settings.model.clear();
        settings.voice.clear();
    });
}

pub fn leave(app: &mut App) {
    if reader::status(app, options::SAMPLE).is_some() {
        reader::stop(app);
    }
}

/// Reads the models and voices again each time another service is chosen.
pub fn load(app: &App) -> El {
    match source(app).filter(|(server, _)| app.environments.contains_key(server)) {
        Some((server, provider)) => {
            on_open(format!("read-aloud:{server}:{provider}"), |app, _| refresh(app))
        }
        None => el(),
    }
}

pub fn refresh(app: &mut App) {
    let from = source(app);
    let speech = speech(app);
    if speech.source != from {
        let filter = std::mem::take(&mut speech.filter);
        let revision = speech.revision;
        *speech = Speech { source: from.clone(), filter, revision, ..Speech::default() };
    }
    let Some((server, provider)) = from else { return };
    speech.revision += 1;
    let revision = speech.revision;
    let path = format!("/api/voice/synthesis/{provider}/models");
    let on = server.clone();
    http::call(app, &server, "GET", path, Body::Empty, SHORT, move |app, tx, result| {
        let speech = self::speech(app);
        if speech.revision == revision {
            let read = result.ok().and_then(|answer| serde_json::from_value(answer).ok());
            speech.failed = read.is_none();
            speech.loaded = true;
            speech.catalog = read.unwrap_or_default();
            tx.animated();
        }
        follow(app);
    });
    if provider == "local" {
        return;
    }
    let path = "/api/voice/cloud/keys";
    http::call(app, &on, "GET", path, Body::Empty, SHORT, move |app, _, result| {
        let speech = self::speech(app);
        if speech.revision == revision
            && let Ok(answer) = result
        {
            speech.keyless = answer[&*provider] == false;
        }
    });
}

/// Asks again each second while a model downloads.
fn follow(app: &mut App) {
    let shown = app.shows(&Route::Settings("voice"));
    let speech = speech(app);
    let mut installs = speech.catalog.models.iter().filter_map(|model| model.install.as_ref());
    let working = speech.requested.is_some() || installs.any(Install::working);
    if speech.following || !shown || !working {
        return;
    }
    speech.following = true;
    after(app, std::time::Duration::from_secs(1), |app, _| {
        self::speech(app).following = false;
        refresh(app);
    });
}

const LOCAL: &str = "/api/voice/synthesis/local/models";

fn why(app: &App, failure: Failure, usual: &str) -> String {
    match failure.reason.as_str() {
        "speech_busy" => super::catalog::words(app, &failure),
        _ => failure.detail.unwrap_or_else(|| t(app, usual, &[])),
    }
}

fn act(app: &mut App, server: &EnvironmentId, model: &str, act: Act) {
    let (path, usual) = match act {
        Act::Download => {
            let why =
                "Could not download the model. Check the environment’s connection and disk space.";
            ("download", why)
        }
        Act::Cancel => ("cancel", "Could not change the model. Try again."),
        Act::Remove => ("remove", "Could not change the model. Try again."),
        Act::Use => return,
    };
    let downloads = matches!(act, Act::Download);
    let speech = speech(app);
    speech.errors.remove(model);
    speech.busy = !downloads;
    if downloads {
        speech.requested = Some(model.to_owned());
        follow(app);
    }
    let (id, on) = (model.to_owned(), server.clone());
    let body = Body::Json(json!({"modelId": model}));
    http::call(app, server, "POST", format!("{LOCAL}/{path}"), body, LONG, move |app, tx, r| {
        let speech = self::speech(app);
        speech.busy = false;
        if downloads {
            speech.requested = None;
        }
        match r {
            // A cancelled download answers too, with the model still not there.
            Ok(answer) if downloads => {
                let catalog: Catalog = serde_json::from_value(answer).unwrap_or_default();
                let mut models = catalog.models.iter();
                let ready = models.any(|it| {
                    it.id == id && it.install.as_ref().is_some_and(|it| it.state == "installed")
                });
                let still = source(app).is_some_and(|now| now == (on, "local".to_owned()));
                if ready && still && device_locked(app).is_none() {
                    pick(app, tx, id);
                }
            }
            Ok(_) => {}
            Err(failure) => {
                let failure = Failure { detail: failure.detail.filter(|_| downloads), ..failure };
                let why = why(app, failure, usual);
                self::speech(app).errors.insert(id, why);
            }
        }
        refresh(app);
    });
}

fn pick(app: &mut App, tx: &mut Tx, model: String) {
    take_draft(app, options::VOICE);
    change(app, tx, |settings| {
        settings.model = model;
        settings.voice.clear();
    });
}

pub fn section(app: &App) -> El {
    let settings = &client::settings(app).read_aloud;
    let speech = &app.get::<VoicePage>().speech;
    let mut section = SettingsSection::new(t(app, "Read aloud", &[])).row(provider(app));
    if settings.provider == ReadAloudProvider::Off {
        return section.build(app);
    }
    let from = source(app);
    let none = Catalog::default();
    let catalog = if speech.source == from { &speech.catalog } else { &none };
    let model = match settings.model.as_str() {
        "" => catalog.default_model.as_str(),
        model => model,
    };
    if let Some((server, provider)) = &from {
        if provider == "local" {
            section = section.rows(browser(app, server, catalog, model));
        } else if catalog.supports_model_selection && !catalog.models.is_empty() {
            section = section.row(model_row(app, provider, catalog, model));
        }
    }
    if catalog.supports_voice_selection && !catalog.models.is_empty() {
        let own = catalog.models.iter().find(|it| it.id == model);
        section = section.row(options::voice(app, own));
    }
    section
        .row(options::speed(app))
        .row(options::code_blocks(app))
        .row(options::sample(app))
        .build(app)
}

fn provider(app: &App) -> El {
    let settings = &client::settings(app).read_aloud;
    let speech = &app.get::<VoicePage>().speech;
    let from = source(app);
    let place = from.as_ref().and_then(|(server, _)| app.environments.get(server));
    let place = place.map(|found| found.label.clone());
    let cloud = from.as_ref().and_then(|(server, provider)| {
        let provider = PROVIDERS.into_iter().find(|known| known == provider)?;
        Some((server.clone(), provider))
    });
    let current = speech.source == from;

    let mut wrong = true;
    let about = match (&cloud, &speech.catalog.error) {
        (Some((_, provider)), _) if current && speech.keyless => {
            let here = t(app, "This environment", &[]);
            let named = [
                ("environment", place.clone().unwrap_or(here).into()),
                ("company", provider_name(provider).into()),
            ];
            let words = "{environment} has no {company} API key. Add one with the key button.";
            t(app, words, &named)
        }
        _ if from.is_some() && current && speech.failed => t(
            app,
            "Could not load speech models. Check the selected environment and provider configuration.",
            &[],
        ),
        (_, Some(error)) if from.is_some() && current && !error.is_empty() => error.clone(),
        _ => {
            wrong = false;
            t(
                app,
                "Read completed replies with the play button beside Copy. Hosted providers receive the response text through the selected environment; a local model runs on it.",
                &[],
            )
        }
    };

    let off = t_in(app, "read aloud disabled", "Off", &[]);
    let gone = || t(app, "Chosen environment (unavailable)", &[]);
    let mut trigger = Trigger {
        key: "read-aloud-provider-button",
        label: t(app, "Read-aloud provider", &[]),
        name: off.clone(),
        via: None,
        icon: Some(Icon::VolumeX),
        brand: None,
    };
    match (&cloud, &from) {
        (Some((_, provider)), _) => {
            trigger.name = label(provider).to_owned();
            let server = place.clone().unwrap_or_else(|| t(app, "unavailable environment", &[]));
            trigger.via = Some(server);
            trigger.icon = None;
            trigger.brand = Some(brand_of(provider));
        }
        (None, Some(_)) => {
            trigger.name = place.clone().unwrap_or_else(gone);
            trigger.icon = Some(Icon::Monitor);
        }
        (None, None) => {}
    }
    let picker = menu(app, "read-aloud-provider", trigger.build(app), |menu| {
        let mut menu = menu.placement(Placement::BottomEnd).item(
            MenuItem::new(off)
                .key("off")
                .icon(Icon::VolumeX)
                .radio(settings.provider == ReadAloudProvider::Off)
                .on_select(|app, tx| choose(app, tx, ReadAloudProvider::Off, None)),
        );
        let servers = servers(app);
        if !servers.is_empty() {
            menu = menu.separator().label(t(app, "On an environment", &[]));
        }
        let is = |id: &EnvironmentId, provider: &str| {
            from.as_ref().is_some_and(|(server, now)| server == id && now == provider)
        };
        for (id, label) in &servers {
            let on = id.to_string();
            let item = MenuItem::new(label).key(format!("on:{id}")).icon(Icon::Monitor);
            menu = menu.item(item.radio(is(id, "local")).on_select(move |app, tx| {
                choose(app, tx, ReadAloudProvider::Local, Some(on.clone()));
            }));
        }
        for (id, name) in &servers {
            let via = t(app, "Cloud via {environment}", &[("environment", name.as_str().into())]);
            menu = menu.separator().label(via);
            for provider in PROVIDERS {
                let on = id.clone();
                let item = MenuItem::new(label(provider))
                    .key(format!("{provider}:{id}"))
                    .brand(brand_of(provider))
                    .radio(is(id, provider))
                    .on_select(move |app, tx| {
                        keys::open(app, tx, Purpose::ReadAloud, on.clone(), provider);
                    });
                menu = menu.item(item);
            }
        }
        if from.is_some() && place.is_none() {
            menu = menu.separator().item(MenuItem::new(gone()).key("gone").radio(true));
        }
        menu
    });
    let key = cloud.filter(|_| place.is_some()).map(|(server, provider)| {
        manage(app, "read-aloud-manage-key", move |app, tx| {
            keys::open(app, tx, Purpose::ReadAloud, server.clone(), provider);
        })
    });
    let row_ = device_row(app, "read-aloud", "Speech provider", "", false, |_| {});
    let row_ = if wrong {
        let words = rune::text(about).font(t3_ui::font::SMALL).color(app.colors.error);
        row_.status(words.wrap().role("alert"))
    } else {
        row_.description(about)
    };
    row_.control(row().gap(4.0).items_center().child(picker).children(key)).build(app)
}

const LINK: &str = "read-aloud-model-path";

/// The models that run on the server.
fn browser(app: &App, server: &EnvironmentId, catalog: &Catalog, model: &str) -> Option<El> {
    let speech = &app.get::<VoicePage>().speech;
    let local: Vec<&Model> = catalog.models.iter().filter(|it| it.install.is_some()).collect();
    if local.is_empty() {
        return None;
    }
    let filter = &speech.filter;
    let spoken: Vec<String> = local.iter().flat_map(|it| it.languages.iter().cloned()).collect();
    let chosen = filter.languages(&spoken);
    let mut found = narrowed(&local, filter, &chosen, model);
    let none = found.is_empty();
    // The one in use stays in view, whatever the list is narrowed to.
    if let Some(own) = local.iter().find(|it| it.id == model)
        && !found.iter().any(|it| it.id == own.id)
    {
        found.insert(0, own);
    }
    let cards = found.into_iter().map(|it| card(app, server, it, it.id == model)).collect();
    let list = models::list(app, "read-aloud-models", "Read-aloud models", cards, none);
    let toolbar = models::toolbar(
        app,
        "read-aloud-models",
        "Search speech models",
        filter,
        &spoken,
        &[Sort::Recommended, Sort::Size],
        |app| &mut self::speech(app).filter,
    );
    let on = server.clone();
    let error = speech.errors.get("").map(String::as_str);
    let link = models::link_field(app, LINK, speech.busy, error, move |app, path, _| {
        link(app, &on, &path);
    });
    let about = "Downloaded once to the selected environment, which reads replies without the text leaving it.";
    let below = col().w_full().gap(8.0).child(toolbar).child(list).child(link);
    let row = SettingsRow::new("read-aloud-models", t(app, "Models", &[]));
    Some(row.description(t(app, about, &[])).below(below).build(app))
}

fn link(app: &mut App, server: &EnvironmentId, path: &str) {
    speech(app).busy = true;
    speech(app).errors.remove("");
    let (url, body) = (format!("{LOCAL}/link"), Body::Json(json!({"path": path})));
    http::call(app, server, "POST", url, body, LONG, |app, _, result| {
        speech(app).busy = false;
        match result {
            Ok(_) => _ = take_draft(app, LINK),
            Err(failure) => {
                let usual = "No speech model file was found at that path.";
                let why = why(app, failure, usual);
                speech(app).errors.insert(String::new(), why);
            }
        }
        refresh(app);
    });
}

fn narrowed<'a>(
    models: &[&'a Model],
    filter: &Filter,
    languages: &[String],
    selected: &str,
) -> Vec<&'a Model> {
    let state =
        |model: &Model| model.install.as_ref().map_or("", |it| it.state.as_str()).to_owned();
    let mut found: Vec<&Model> = models
        .iter()
        .copied()
        .filter(|model| {
            let speaks = |code| model.languages.is_empty() || model.languages.contains(code);
            languages.iter().all(speaks)
                && (!filter.downloaded_only || state(model) == "installed")
                && filter.finds(&format!("{} {}", model.name, model.description))
        })
        .collect();
    let size = |model: &Model| model.install.as_ref().map_or(0.0, |it| it.size);
    let standing = |model: &Model| match state(model).as_str() {
        _ if model.id == selected => 0,
        "installed" => 1,
        "downloading" | "verifying" => 2,
        _ => 3,
    };
    match filter.sort {
        Sort::Size => found.sort_by(|a, b| size(a).total_cmp(&size(b))),
        _ => found.sort_by_key(|model| (standing(model), !model.recommended)),
    }
    found
}

fn card(app: &App, server: &EnvironmentId, model: &Model, selected: bool) -> El {
    let speech = &app.get::<VoicePage>().speech;
    let install = model.install.clone().unwrap_or_default();
    let asked = speech.requested.as_ref() == Some(&model.id) && install.state == "downloadable";
    let now = if asked { "downloading" } else { &install.state };
    let locked = speech.busy || speech.requested.is_some();
    let facts = models::language_fact(app, &model.languages);
    let facts = facts.into_iter().chain([models::size(install.size)]);
    let (on, id) = (server.clone(), model.id.clone());
    let key = format!("read-aloud-model-{}", model.id);
    let controls = models::controls(
        app,
        &key,
        &model.name,
        now,
        selected,
        install.linked_from.is_some(),
        [locked, !speech.busy],
        move |app, tx, what| match what {
            Act::Use if device_locked(app).is_none() => pick(app, tx, id.clone()),
            Act::Use => {}
            what => act(app, &on, &id, what),
        },
    );
    Card {
        name: &model.name,
        about: &model.description,
        linked: install.linked_from.as_deref(),
        badges: model.recommended.then(|| engine::recommended(app)).into_iter().collect(),
        facts: facts.map(|words| fact(app, words)).collect(),
        progress: matches!(now, "downloading" | "verifying")
            .then(|| (install.percent(), now == "verifying")),
        error: speech.errors.get(&model.id).map(String::as_str),
        controls,
        below: None,
    }
    .build(app)
}

fn model_row(app: &App, provider: &str, catalog: &Catalog, model: &str) -> El {
    let models = catalog.models.iter().map(|it| ComboboxOption::new(&it.id, &it.name));
    let now = model.to_owned();
    let picker = SearchSelect::new("read-aloud-model-select", t(app, "Read-aloud model", &[]))
        .options(models.collect())
        .current(model)
        .placeholder(model)
        .search_placeholder(t(app, "Search speech models", &[]))
        .empty(t(app, "No speech model matches.", &[]))
        .width(CONTROL_WIDTH)
        .on_change(move |app, model, tx| {
            if model != now {
                pick(app, tx, model.to_owned());
            }
        });
    let about = "The {company} model that reads replies aloud.";
    let about = t(app, about, &[("company", provider_name(provider).into())]);
    SettingsRow::new("read-aloud-model", t_in(app, "text-to-speech model setting", "Model", &[]))
        .description(about)
        .locked(device_locked(app))
        .control(picker.build(app).h(t3_ui::CONTROL_HEIGHT))
        .build(app)
}
