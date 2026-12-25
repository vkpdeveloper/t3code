//! The first time a server has no speech model: offer the right one, download it, pick a
//! microphone, start.

use std::time::Duration;

use rune::{Cx, El, Tx, col, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId, Route, intent};
use t3_prefs::client::VoiceMicrophone;
use t3_prefs::{client, t};
use t3_ui::{Button, Dialog, Icon, Select, Toast, font, icon, toast};

use super::speech::{SetupChoice, SpeechModel, SpeechStatus, setup_model};
use super::{Target, Voice, languages, microphone};
use crate::http::{self, Body, LONG, SHORT};

const DIALOG: &str = "voice-setup";

#[derive(Default)]
pub struct Setup {
    environment: Option<EnvironmentId>,
    target: Option<Target>,
    status: SpeechStatus,
    ready: bool,
    model: Option<SpeechModel>,
    language: Option<String>,
    recommended: bool,
    downloading: bool,
    catalog_failed: bool,
    error: Option<String>,
    /// Late answers from an earlier attempt are dropped.
    attempt: u64,
}

impl Setup {
    pub fn downloading(&self) -> bool {
        self.downloading
    }

    pub fn progress(&self) -> Option<f32> {
        let model = self.model.as_ref().filter(|_| self.downloading)?;
        Some(model.percent() as f32 / 100.0)
    }
}

fn setup(app: &mut App) -> &mut Setup {
    &mut app.get_mut::<Voice>().setup
}

/// Whether `attempt` is still the one on screen.
fn current(app: &mut App, attempt: u64) -> bool {
    setup(app).attempt == attempt
}

pub fn open(app: &mut App, tx: &mut Tx) {
    t3_ui::open(app, tx, DIALOG);
}

pub fn begin(
    app: &mut App,
    tx: &mut Tx,
    environment: EnvironmentId,
    status: &SpeechStatus,
    target: Option<Target>,
) {
    let attempt = setup(app).attempt + 1;
    *setup(app) = Setup {
        environment: Some(environment),
        target,
        status: status.clone(),
        attempt,
        ..Setup::default()
    };
    open(app, tx);
    load(app);
}

fn load(app: &mut App) {
    let state = setup(app);
    state.error = None;
    state.catalog_failed = false;
    let (attempt, environment) = (state.attempt, state.environment.clone());
    let Some(environment) = environment else {
        return;
    };
    let path = "/api/voice/models?benchmarks=1";
    http::call(app, &environment, "GET", path, Body::Empty, SHORT, move |app, _, result| {
        if !current(app, attempt) {
            return;
        }
        let models = result.ok().and_then(|value| {
            serde_json::from_value::<Vec<SpeechModel>>(value["models"].clone()).ok()
        });
        let asked = client::settings(app).speech_language.clone();
        let state = &app.get::<Voice>().setup;
        let choice = models.as_ref().and_then(|models| {
            let (selected, tier) = (&state.status.model_id, state.status.tier());
            setup_model(models, selected, &asked, &languages::preferred(), tier)
        });
        let error = match (&choice, &models) {
            (Some(_), _) => None,
            (None, Some(_)) => Some(
                "No model matches your language. Choose a model or change the language in Voice settings.",
            ),
            (None, None) => {
                Some("Could not load transcription models. Check the connection and try again.")
            }
        };
        let error = error.map(|error| t(app, error, &[]));
        let state = setup(app);
        state.error = error;
        state.catalog_failed = models.is_none();
        if let Some(SetupChoice { model, language, recommended }) = choice {
            state.model = Some(model);
            state.language = language;
            state.recommended = recommended;
        }
    });
}

fn download(app: &mut App, _: &mut Tx) {
    let state = setup(app);
    let (Some(environment), Some(model)) = (state.environment.clone(), &state.model) else {
        return;
    };
    let id = model.id.clone();
    state.attempt += 1;
    state.downloading = true;
    state.error = None;
    let attempt = state.attempt;
    follow(app, attempt);
    let body = Body::Json(json!({ "modelId": id }));
    let path = "/api/voice/models/download";
    let on = environment.clone();
    http::call(app, &on, "POST", path, body, LONG, move |app, tx, result| {
        if !current(app, attempt) {
            return;
        }
        let models = match result {
            Ok(value) => serde_json::from_value::<Vec<SpeechModel>>(value["models"].clone())
                .unwrap_or_default(),
            Err(why) => {
                let usual = "Could not download the model. Check this environment's connection and try again.";
                let why = why.detail.unwrap_or_else(|| t(app, usual, &[]));
                return failed(app, tx, why);
            }
        };
        match models.iter().find(|model| model.id == id && model.installed()) {
            None => {
                let why = t(app, "The model is not ready. Try downloading it again.", &[]);
                failed(app, tx, why);
            }
            Some(model) if model.active => check(app, attempt, &environment),
            Some(_) => {
                let body = Body::Json(json!({ "modelId": id }));
                let path = "/api/voice/models/select";
                let on = environment.clone();
                http::call(app, &on, "POST", path, body, SHORT, move |app, tx, result| {
                    if !current(app, attempt) {
                        return;
                    }
                    if result.is_err() {
                        let why = "The model downloaded, but this environment could not select it. Try again.";
                        let why = t(app, why, &[]);
                        return failed(app, tx, why);
                    }
                    check(app, attempt, &environment);
                });
            }
        }
    });
}

fn check(app: &App, attempt: u64, environment: &EnvironmentId) {
    let on = environment.clone();
    http::call(
        app,
        &on.clone(),
        "GET",
        "/api/voice/status",
        Body::Empty,
        SHORT,
        move |app, tx, r| {
            if !current(app, attempt) {
                return;
            }
            let status =
                r.ok().and_then(|value| serde_json::from_value::<SpeechStatus>(value).ok());
            let Some(status) = status.filter(|status| status.supported && !status.missing_model())
            else {
                let why = t(app, "The model is not ready. Try downloading it again.", &[]);
                return failed(app, tx, why);
            };
            super::remember_status(app, &on, status);
            let state = setup(app);
            state.downloading = false;
            state.ready = true;
            super::refresh_microphones(app);
            if t3_ui::is_open(app, DIALOG) {
                return;
            }
            let title = t(app, "Voice input is ready", &[]);
            let body = t(app, "Press the microphone to start dictating.", &[]);
            toast(app, tx, Toast::success(title).description(body));
        },
    );
}

fn failed(app: &mut App, tx: &mut Tx, why: String) {
    let state = setup(app);
    state.downloading = false;
    state.error = Some(why);
    open(app, tx);
}

/// Asks how the download is going once a second for as long as it runs.
fn follow(app: &App, attempt: u64) {
    t3_ui::after(app, Duration::from_secs(1), move |app, _| {
        let state = setup(app);
        let Some(environment) = state.environment.clone() else {
            return;
        };
        if state.attempt != attempt || !state.downloading {
            return;
        }
        let path = "/api/voice/models";
        http::call(app, &environment, "GET", path, Body::Empty, SHORT, move |app, _, result| {
            let state = setup(app);
            if state.attempt != attempt || !state.downloading {
                return;
            }
            let models = result.ok().and_then(|value| {
                serde_json::from_value::<Vec<SpeechModel>>(value["models"].clone()).ok()
            });
            let own = state.model.as_mut();
            if let (Some(own), Some(models)) = (own, models)
                && let Some(latest) = models.into_iter().find(|model| model.id == own.id)
            {
                *own = latest;
            }
            follow(app, attempt);
        });
    });
}

fn cancel(app: &mut App, tx: &mut Tx) {
    let state = setup(app);
    state.attempt += 1;
    state.downloading = false;
    let (environment, model) = (state.environment.clone(), state.model.clone());
    t3_ui::close(app, tx, DIALOG);
    if let (Some(environment), Some(model)) = (environment, model) {
        let body = Body::Json(json!({ "modelId": model.id }));
        let path = "/api/voice/models/cancel";
        http::call(app, &environment, "POST", path, body, SHORT, |app, _, result| {
            if let Err(why) = result {
                setup(app).error = Some(why.message);
            }
        });
    }
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    let state = &app.get::<Voice>().setup;
    let settings = |label: &str| {
        Button::new(t(app, label, &[])).key("voice-setup-settings").ghost().on_press(
            |app: &mut App, tx: &mut Tx| {
                t3_ui::close(app, tx, DIALOG);
                app.emit(tx, intent::Navigate(Route::Settings("voice")));
            },
        )
    };
    if state.ready {
        Dialog::new(DIALOG, t(app, "Voice input is ready", &[]))
            .description(t(app, "Pick a microphone, then start talking.", &[]))
            .build(app, |dialog| {
                dialog
                    .child(microphone_picker(app))
                    .footer_lead(settings("Voice settings").build(app))
                    .action(
                        Button::new(t(app, "Start dictating", &[]))
                            .key("voice-setup-start")
                            .primary()
                            .lead(Icon::Mic)
                            .on_press(|app: &mut App, tx: &mut Tx| {
                                t3_ui::close(app, tx, DIALOG);
                                if let Some(target) = setup(app).target.clone() {
                                    super::start(app, tx, target);
                                }
                            }),
                    )
            });
        return rune::el();
    }
    let environment = state.environment.as_ref().and_then(|id| app.environments.get(id));
    let label = environment.map(|environment| environment.label.clone()).unwrap_or_default();
    Dialog::new(DIALOG, t(app, "Set up voice input", &[]))
        .description(t(
            app,
            "Download a speech model once. Your audio is transcribed on {destination}.",
            &[("destination", label.into())],
        ))
        .build(app, |mut dialog| {
            dialog = dialog.child(offer(app, state)).footer_lead(
                settings(if state.model.is_some() { "Other models" } else { "Choose a model" })
                    .build(app),
            );
            if state.catalog_failed {
                let retry = Button::new(t(app, "Retry loading models", &[]));
                dialog = dialog.action(
                    retry.key("voice-setup-retry").on_press(|app: &mut App, _: &mut Tx| load(app)),
                );
            }
            if state.downloading {
                let stop = Button::new(t(app, "Cancel download", &[]));
                dialog = dialog.action(stop.key("voice-setup-cancel").on_press(cancel));
            }
            if state.model.is_some() {
                let label = match (state.downloading, state.error.is_some()) {
                    (true, _) => "Downloading…",
                    (false, true) => "Try again",
                    (false, false) => "Download model",
                };
                dialog = dialog.action(
                    Button::new(t(app, label, &[]))
                        .key("voice-setup-download")
                        .primary()
                        .disabled(state.downloading)
                        .on_press(download),
                );
            }
            dialog
        });
    rune::el()
}

fn offer(app: &App, state: &Setup) -> El {
    let c = &app.colors;
    let mut body = col().w_full().gap(12.0);
    if let Some(model) = &state.model {
        let size = format!("{} MB", model.size / 1024 / 1024);
        let detector = match (&state.language, state.recommended) {
            (Some(language), true) => t(
                app,
                "Recommended for {language}. Includes a 1.2 MB silence detector.",
                &[("language", languages::name(language).into())],
            ),
            _ => t(app, "Includes a 1.2 MB silence detector.", &[]),
        };
        let title = row()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(text(&model.name).font(font::BODY_MEDIUM).color(c.text).grow(1.0))
            .child(text(size).font(font::SMALL).color(c.text_muted));
        let about = text(detector).font(font::SMALL).color(c.text_muted).wrap().w_full();
        body = body.child(col().w_full().gap(4.0).child(title).child(about));
        if state.downloading {
            let note = match model.downloaded {
                _ if model.state == "verifying" => t(app, "Verifying…", &[]),
                None => t(app, "Starting download…", &[]),
                Some(_) => {
                    t(app, "{progress}% downloaded", &[("progress", model.percent().into())])
                }
            };
            let label = t(app, "Speech model download progress", &[]);
            let amount = model.percent() as f32 / 100.0;
            let note = text(note).font(font::SMALL).color(c.text_muted);
            let bar = t3_ui::progress(app, &label, amount);
            body = body.child(col().w_full().gap(8.0).child(bar).child(note));
        }
    } else if state.error.is_none() {
        let loading = t(app, "Loading transcription models…", &[]);
        body = body.child(text(loading).font(font::SMALL).color(c.text_muted));
    }
    if let Some(error) = &state.error {
        let mark = icon(Icon::CircleAlert, 14.0).color(c.error);
        let why = text(error).font(font::SMALL).color(c.error).wrap().grow(1.0).min_w(0.0);
        body = body.child(row().w_full().gap(8.0).child(mark).child(why));
    }
    body
}

/// Chooses the microphone tried first, used by the setup and the settings page.
pub fn microphone_picker(app: &App) -> El {
    let microphones = &app.get::<Voice>().microphones;
    let order = microphone::order(client::settings(app));
    let current = microphone::preferred(&order, &microphones.found);
    let current = current.map_or("default", microphone::key).to_owned();
    let options = microphones.found.iter().map(|found| (found.id.clone(), found.label.clone()));
    let mut select = Select::new("voice-microphone", t(app, "Microphone", &[]))
        .option("default", t(app, "System default", &[]));
    for (id, label) in options {
        select = select.option(id, label);
    }
    let select = select
        .current(current)
        .fill_width()
        .on_change(|app, id, tx| {
            let found = app.get::<Voice>().microphones.found.iter().find(|found| found.id == id);
            let entry = found.map_or(VoiceMicrophone::Default, |found| VoiceMicrophone::Device {
                device_id: found.id.clone(),
                label: found.label.clone(),
            });
            client::update(app, tx, |settings| {
                let mut order = microphone::order(settings);
                order.retain(|known| microphone::key(known) != microphone::key(&entry));
                order.insert(0, entry);
                settings.voice_microphones = order;
            });
        })
        .build(app);
    row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(select))
        .child(refresh_button(app))
}

pub fn refresh_button(app: &App) -> El {
    Button::icon(Icon::RefreshCw, t(app, "Refresh microphones", &[]))
        .key("voice-refresh-microphones")
        .ghost()
        .disabled(app.get::<Voice>().microphones.loading)
        .on_press(|app: &mut App, _: &mut Tx| super::refresh_microphones(app))
        .build(app)
}
