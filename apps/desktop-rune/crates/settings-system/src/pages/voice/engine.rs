//! The model a server transcribes with, the ones it could use, and what it runs on.

use std::time::Duration;

use rune::{El, Tx};
use serde_json::json;
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::client;
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, Select, SettingsRow, after, outline_badge,
};

use super::catalog::{self, Catalog};
use super::models::{self, Act, Card, Sort, fact, mark};
use super::recognition::unsupported;
use super::{VoicePage, state, switch_row, trial};
use crate::pages::controls::take_draft;
use crate::pages::{Pages, on_open};
use crate::voice::languages;
use crate::voice::speech::{Role, SpeechModel, SpeechStatus, recommend, setup_model};

fn known<'a>(app: &'a App, server: &EnvironmentId) -> Option<(&'a Catalog, &'a SpeechStatus)> {
    let catalog = app.get::<VoicePage>().catalogs.get(server)?;
    Some((catalog, catalog.status.as_ref()?))
}

/// One line on the model in use, so most people never need the list.
pub fn summary(app: &App, server: &EnvironmentId) -> Option<El> {
    let (catalog, status) = known(app, server)?;
    let title = t_in(app, "speech-to-text model setting", "Model", &[]);
    let row = SettingsRow::new("voice-model-summary", title);
    if !status.supported {
        return Some(row.status(unsupported(app, status)).build(app));
    }
    let asked = &client::settings(app).speech_language;
    let models = &catalog.models;
    let (preferred, tier) = (languages::preferred(), status.tier());
    let offered = status
        .missing_model()
        .then(|| setup_model(models, &status.model_id, asked, &preferred, tier))
        .flatten()
        .map(|choice| choice.model);
    let listed = models
        .iter()
        .find(|model| model.active)
        .or(offered.as_ref())
        .or_else(|| models.iter().find(|model| model.id == status.model_id));
    let missing = SpeechModel {
        id: status.model_id.clone(),
        name: status.model.clone(),
        size: status.size,
        active: !status.missing_model(),
        state: if status.missing_model() { "downloadable" } else { "installed" }.into(),
        ..SpeechModel::default()
    };
    let model = listed.unwrap_or(&missing);
    let now = catalog.state(model);
    let selectable = now == "installed" && !model.active;
    let state = match now {
        "verifying" => Some(t(app, "Verifying download…", &[])),
        "downloading" => {
            Some(t(app, "{percent}% downloaded", &[("percent", model.percent().into())]))
        }
        "downloadable" => Some(t(app, "Not downloaded", &[])),
        _ if selectable => None,
        _ => Some(t(app, "Ready", &[])),
    };
    let mut about = format!("{} · {}", model.name, models::size(model.size as f64));
    if let Some(state) = state {
        about = format!("{about} · {state}");
    }
    let (id, on) = (model.id.clone(), server.clone());
    let button = if now == "downloadable" {
        let button = Button::new(t(app, "Download", &[])).lead(Icon::Download);
        Some(button.on_press(move |app, _| catalog::download(app, &on, &id, true)))
    } else if selectable {
        let button = Button::new(t(app, "Use model", &[]));
        Some(button.on_press(move |app, _| catalog::select(app, &on, &id)))
    } else {
        None
    };
    let mut row = row.description(about);
    if let Some(button) = button {
        let button = button.key("voice-model-get").size(ButtonSize::Sm);
        row = row.control(button.disabled(catalog.locked()).build(app));
    }
    Some(row.build(app))
}

const LINK: &str = "voice-model-path";

/// Every model of the server.
pub fn browser(app: &App, server: &EnvironmentId) -> Option<El> {
    let (catalog, status) = known(app, server)?;
    let row = SettingsRow::new("speech-models", t(app, "Models", &[]));
    if !status.supported {
        return Some(row.status(unsupported(app, status)).build(app));
    }
    let tier = status.tier();
    let filter = &app.get::<VoicePage>().filter;
    let spoken: Vec<String> =
        catalog.models.iter().flat_map(|model| model.languages.iter().cloned()).collect();
    let chosen = filter.languages(&spoken);
    let compared: Vec<&str> = chosen.iter().map(String::as_str).collect();
    let roles = recommend(&catalog.models, &compared, tier);
    let found = models::matching(&catalog.models, filter, &chosen, &roles, tier);
    let none = found.is_empty();
    // The one in use stays in view, whatever the list is narrowed to.
    let active = catalog.models.iter().find(|model| model.active);
    let hidden = active.filter(|active| !found.iter().any(|model| model.id == active.id));
    let cards = hidden.into_iter().chain(found);
    let cards = cards.map(|model| {
        card(app, server, catalog, model, roles.get(&model.id).copied(), &chosen, tier)
    });
    let list = models::list(app, "voice-models", "Transcription models", cards.collect(), none);
    let sorts = [Sort::Recommended, Sort::Size, Sort::Accuracy, Sort::Speed];
    let toolbar = models::toolbar(
        app,
        "voice-models",
        "Search transcription models",
        filter,
        &spoken,
        &sorts,
        |app| &mut state(app).filter,
    );
    let link = status.supports_model_linking.then(|| {
        let on = server.clone();
        models::link_field(app, LINK, catalog.locked(), None, move |app, path, _| {
            take_draft(app, LINK);
            let failed = "Could not use a model from that path";
            catalog::change(app, &on, failed, "/api/voice/models/link", json!({"path": path}));
        })
    });
    let words = "Grades and seconds per 30 s use Handy’s reference {tier}, not your hardware. Select languages for balanced recommendations.";
    let tier = if tier == "cpu" { "CPU" } else { "GPU" };
    let below = rune::col().w_full().gap(8.0).child(toolbar).child(list).children(link);
    Some(row.description(t(app, words, &[("tier", tier.into())])).below(below).build(app))
}

fn card(
    app: &App,
    server: &EnvironmentId,
    catalog: &Catalog,
    model: &SpeechModel,
    role: Option<Role>,
    compared: &[String],
    tier: &str,
) -> El {
    let now = catalog.state(model);
    let mut badges: Vec<El> = role.map(|role| role_mark(app, role)).into_iter().collect();
    if model.supports_streaming {
        badges.push(mark(
            app,
            Icon::AudioLines,
            t_in(app, "speech model capability", "Streaming", &[]),
            t(app, "This model can transcribe speech while you record.", &[]),
        ));
    }
    if model.supports_translation {
        let about = "Can write English text from speech in another language. Turn on Translate to English to use it.";
        let label = t(app, "Translate", &[]);
        badges.push(mark(app, Icon::Languages, label, t(app, about, &[])));
    }
    let mut controls = Vec::new();
    let mut below = None;
    if model.active {
        controls.extend(trial::button(app, server));
        below = trial::transcript(app);
    }
    let (on, id) = (server.clone(), model.id.clone());
    controls.extend(models::controls(
        app,
        &format!("voice-model-{}", model.id),
        &model.name,
        now,
        [model.active, model.linked_from.is_some()],
        [catalog.locked(), catalog.can_cancel()],
        move |app, _, act| {
            let body = json!({"modelId": id});
            match act {
                Act::Download => catalog::download(app, &on, &id, false),
                Act::Use => catalog::select(app, &on, &id),
                Act::Cancel => {
                    let failed = "Could not cancel the download";
                    catalog::change(app, &on, failed, "/api/voice/models/cancel", body);
                }
                Act::Remove => {
                    let failed = "Could not delete the model";
                    catalog::change(app, &on, failed, "/api/voice/models/remove", body);
                }
            }
        },
    ));
    Card {
        name: &model.name,
        about: &model.description,
        linked: model.linked_from.as_deref(),
        badges,
        facts: facts(app, model, compared, tier),
        progress: matches!(now, "downloading" | "verifying")
            .then(|| (model.percent(), now == "verifying")),
        error: None,
        controls,
        below,
    }
    .build(app)
}

fn role_mark(app: &App, role: Role) -> El {
    let (label, about) = match role {
        Role::Recommended => (
            t(app, "Recommended", &[]),
            "Balanced accuracy and speed for your selected languages on Handy’s reference benchmarks.",
        ),
        Role::Faster => (
            t_in(app, "speech model badge, quicker than Recommended", "Faster", &[]),
            "Quicker than Recommended on this reference tier, with useful accuracy.",
        ),
        Role::Accurate => (
            t(app, "More accurate", &[]),
            "Higher accuracy with a longer reference processing budget for your selected languages.",
        ),
    };
    mark(app, Icon::Star, label, t(app, about, &[]))
}

/// Measured accuracy per compared language, speed, languages and size.
fn facts(app: &App, model: &SpeechModel, compared: &[String], tier: &str) -> Vec<El> {
    let mut facts = Vec::new();
    // At most two decimals, and none that are zero.
    let number = |value: f64| {
        let hundredths = (value * 100.0).round();
        let digits = match (hundredths % 100.0, hundredths % 10.0) {
            (0.0, _) => 0,
            (_, 0.0) => 1,
            _ => 2,
        };
        t3_prefs::tr(app).decimal(hundredths / 100.0, digits)
    };
    if let Some(benchmark) = &model.benchmark {
        let mut own = model.languages.iter();
        let own = own.find(|code| benchmark.accuracy.contains_key(*code));
        let own: Vec<String> = own.or(model.languages.first()).cloned().into_iter().collect();
        let compared = if compared.is_empty() { &own } else { compared };
        for language in compared {
            let name = languages::name(language);
            facts.push(match benchmark.accuracy.get(language) {
                Some(score) => {
                    format!("{name}: {} ({}% error)", score.grade, number(score.error_percent))
                }
                None => t(app, "{language}: not benchmarked", &[("language", name.into())]),
            });
        }
        facts.push(match benchmark.seconds(tier) {
            Some(seconds) => format!("Speed: {} s / 30 s", number(seconds)),
            None => t(app, "Speed: not benchmarked", &[]),
        });
    }
    if model.languages.len() > 1 || model.benchmark.is_none() {
        facts.extend(models::language_fact(app, &model.languages));
    }
    facts.push(models::size(model.size as f64));
    facts.into_iter().map(|words| fact(app, words)).collect()
}

fn unload_label(app: &App, id: &str) -> String {
    match id {
        "never" => t_in(app, "unload the speech model", "Never", &[]),
        "immediately" => t(app, "Immediately", &[]),
        "min_2" => t(app, "After 2 minutes", &[]),
        "min_5" => t(app, "After 5 minutes", &[]),
        "min_10" => t(app, "After 10 minutes", &[]),
        "min_15" => t(app, "After 15 minutes", &[]),
        _ => t(app, "After 1 hour", &[]),
    }
}

const UNLOADS: [&str; 7] = ["never", "immediately", "min_2", "min_5", "min_10", "min_15", "hour_1"];

/// What the model runs on and how long it stays in memory.
pub fn rows(app: &App, server: &EnvironmentId, status: &SpeechStatus) -> Vec<El> {
    let locked = app.get::<VoicePage>().catalogs.get(server).is_none_or(Catalog::locked);
    let settings = client::settings(app);
    let streaming = switch_row(
        app,
        [
            "speech-streaming",
            "Streaming transcription",
            if status.supports_streaming {
                "Transcribe while recording. Either way, the draft updates after you stop. Turn off to transcribe after stopping, which may help when transcription falls behind."
            } else {
                "This model doesn’t support native streaming."
            },
        ],
        settings.speech_streaming,
        status.supports_streaming,
        |settings, on| settings.speech_streaming = on,
        |settings| settings.speech_streaming = true,
        true,
    );

    let on = server.clone();
    let mut hardware = Select::new("speech-hardware-select", t(app, "Transcription hardware", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .disabled(locked)
        .placeholder(t(app, "Selected GPU", &[]))
        .option("auto", t(app, "Auto", &[]))
        .option("cpu", t(app, "CPU", &[]));
    for gpu in &status.gpu_devices {
        hardware = hardware.option(format!("gpu:{}", gpu.id), &gpu.name);
    }
    let hardware = hardware.current(&status.acceleration).on_change(move |app, id, _| {
        let failed = "Could not change transcription hardware";
        let body = json!({"acceleration": id});
        catalog::change(app, &on, failed, "/api/voice/acceleration", body);
    });
    let hardware = SettingsRow::new("speech-hardware", t(app, "Hardware", &[]))
        .description(t(app, "Auto uses the environment’s GPU when it has one.", &[]))
        .control(hardware.build(app));

    let on = server.clone();
    let mut unload = Select::new("speech-unload-select", t(app, "Unload model", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .disabled(locked)
        .current(&status.model_unload_timeout);
    for id in UNLOADS {
        unload = unload.option(id, unload_label(app, id));
    }
    let unload = unload.on_change(move |app, id, _| {
        let failed = "Could not change when the model unloads";
        let body = json!({"timeout": id});
        catalog::change(app, &on, failed, "/api/voice/model-unload-timeout", body);
    });
    let about = "Release the model’s memory on the environment after it sits idle.";
    let unload = SettingsRow::new("speech-unload", t(app, "Unload model", &[]))
        .description(t(app, about, &[]))
        .control(unload.build(app));

    let mut rows = vec![streaming, hardware.build(app), unload.build(app)];
    rows.extend(memory(app, server, locked));
    rows
}

fn memory(app: &App, server: &EnvironmentId, locked: bool) -> Option<El> {
    let now = app.get::<VoicePage>().catalogs.get(server)?.load_state()?;
    let about = match now {
        "busy" => "The speech engine is busy.",
        "unloaded" => "No speech model is loaded.",
        "loaded" => "The model reloads the next time you transcribe.",
        _ => "Model memory status is unavailable.",
    };
    let (on, watched) = (server.clone(), server.clone());
    let button = Button::new(t(app, "Unload now", &[]))
        .key("speech-unload-now")
        .size(ButtonSize::Sm)
        .disabled(locked || now != "loaded")
        .on_press(move |app, _| {
            let failed = "Could not unload the model";
            catalog::change(app, &on, failed, "/api/voice/models/unload", json!({}));
        });
    let row = SettingsRow::new("speech-memory", t(app, "Model memory", &[]))
        .description(t(app, about, &[]))
        .control(button.build(app))
        .build(app);
    let watch = on_open(format!("voice-memory:{server}"), move |app, _| watch(app, &watched));
    Some(rune::col().w_full().child(row).child(watch))
}

/// The model leaves memory by itself, so the row asks each second while it can be seen.
fn watch(app: &App, server: &EnvironmentId) {
    let on = server.clone();
    after(app, Duration::from_secs(1), move |app: &mut App, tx: &mut Tx| {
        let open = app.get::<Pages>().unfolded.contains("voice-advanced");
        if !open || !app.shows(&Route::Settings("voice")) {
            return tx.live_only();
        }
        if !state(app).catalogs.get(&on).is_none_or(Catalog::locked) {
            catalog::check_memory(app, &on);
        }
        watch(app, &on);
        tx.live_only();
    });
}

/// "Recommended" on a card of the voices that read aloud.
pub fn recommended(app: &App) -> El {
    outline_badge(app, t(app, "Recommended", &[]))
}
