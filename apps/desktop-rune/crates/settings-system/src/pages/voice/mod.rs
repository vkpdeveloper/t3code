//! Voice: where speech becomes text, the models that do it, the person's words, and the voice
//! that reads replies.

mod catalog;
mod cleanup;
mod destination;
mod dictionary;
mod engine;
mod keys;
mod microphones;
mod models;
mod playback;
mod read_aloud;
mod recognition;
mod sign_in;
mod trial;

use std::collections::HashMap;

use rune::{Cx, El, TextEdit, Tx, col, el, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::client;
use t3_prefs::{server, t};
use t3_ui::{SettingsSection, font};

use super::controls::advanced;
use super::scoped::{device_locked, device_row, device_switch};
use super::{on_open, page};
use crate::voice::consent::{self, Destination};

/// What the page remembers while the app runs.
#[derive(Default)]
struct VoicePage {
    catalogs: HashMap<EnvironmentId, catalog::Catalog>,
    filter: models::Filter,
    /// OpenRouter's transcription models, by server.
    router: HashMap<EnvironmentId, destination::Listed>,
    alias: Option<dictionary::Alias>,
    dragging: Option<microphones::Held>,
    take: microphones::Take,
    trial: trial::Trial,
    key: Option<keys::KeyDialog>,
    speech: read_aloud::Speech,
}

fn state(app: &mut App) -> &mut VoicePage {
    app.get_mut::<VoicePage>()
}

pub fn register(app: &mut App) {
    app.insert(VoicePage::default());
}

/// The server whose own model transcribes, also before the first dictation picks it.
fn local_server(app: &App) -> Option<EnvironmentId> {
    let destination = match consent::choice(app) {
        Some(chosen) => chosen,
        None => consent::local_default(app),
    };
    let Some(Destination::Environment { environment_id }) = destination else { return None };
    let id = EnvironmentId::from(environment_id);
    let able =
        app.environments.contains_key(&id) && server::capability(app, &id, "voiceTranscription");
    able.then_some(id)
}

const ADVANCED: [&str; 14] = [
    "voice-input",
    "voice-microphone",
    "microphone-test",
    "dictation-shortcut-mode",
    "speech-silence-filtering",
    "remove-filler-words",
    "speech-streaming",
    "speech-hardware",
    "speech-models",
    "transcription-test",
    "voice-dictionary",
    "speech-project-dictionary",
    "speech-post-processing-model",
    "speech-correction-word",
];

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    keys::view(app);
    let settings = client::settings(app);
    let server = local_server(app);
    let choice = consent::choice(app);
    let cloud = choice.flatten().filter(|to| to.provider().is_some());

    let mut section = SettingsSection::new(t(app, "Transcription", &[]))
        .row(destination::row(app))
        .rows(destination::router_model(app));
    if let Some(server) = &server {
        section = section.rows(engine::summary(app, server));
    }
    let dictionary = dictionary::editor(
        app,
        "own-words",
        "dictionary",
        &settings.speech_custom_words,
        device_locked(app).is_some(),
        |app, words, tx| client::update(app, tx, |settings| settings.speech_custom_words = words),
    );
    let section = section
        .rows(recognition::language(app, server.as_ref(), cloud.is_some()))
        .row(
            device_row(
                app,
                "speech-dictionary",
                "Your dictionary",
                "Names and terms to spell your way, saved on this device.",
                !settings.speech_custom_words.is_empty(),
                |settings| settings.speech_custom_words.clear(),
            )
            .below(dictionary)
            .build(app),
        )
        .row(cleanup::switch(app))
        .row(raw_audio(app));

    let mut inside = vec![group(app, "Microphone", microphones::rows(app))];
    inside.push(group(app, "Recognition", recognition::rows(app, server.as_ref(), cloud.as_ref())));
    if let Some(server) = &server {
        inside.extend(engine::browser(app, server).map(|rows| group(app, "Models", vec![rows])));
    }
    inside.push(group(app, "Dictionary", vec![dictionary::shared(app)]));
    if consent::cleanup(app) {
        inside.push(group(app, "Cleanup", cleanup::rows(app)));
    }
    let section = section.row(advanced(app, "voice-advanced", &ADVANCED, inside)).build(app);

    let servers = server.as_deref().unwrap_or_default().to_owned();
    let refreshed = server.clone();
    let mut all = page([section, read_aloud::section(app)]).child(
        on_open(format!("voice:{servers}"), move |app, tx| {
            if let Some(server) = &refreshed {
                catalog::refresh(app, server, false);
            }
            microphones::look(app, tx);
        })
        .on_unmount(leave),
    );
    all = all.children(destination::load(app)).child(read_aloud::load(app));
    if cx.window_focused() {
        all = all.child(on_open("voice-focused", sign_in::check));
    }
    all
}

/// The microphone closes and the sample voice stops with the page.
fn leave(app: &mut App, _: &mut Tx) {
    if app.shows(&t3_core::Route::Settings("voice")) {
        return;
    }
    let page = state(app);
    page.take = microphones::Take::default();
    page.alias = None;
    trial::leave(app);
    read_aloud::leave(app);
}

/// A titled run of rows inside Advanced.
fn group(app: &App, title: &str, rows: Vec<El>) -> El {
    let title = text(t(app, title, &[])).font(font::SMALL_MEDIUM).color(app.colors.text_muted);
    let head = el().w_full().px(16.0).pt(16.0).pb(4.0).child(title);
    let mut group = col().w_full().child(head);
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            group = group.child(t3_ui::settings_line(app));
        }
        group = group.child(row);
    }
    group
}

fn raw_audio(app: &App) -> El {
    let on = consent::raw_audio(app) == Some(true);
    let about = "Attach a recording instead of transcribing it when the model supports audio.";
    let toggle = t3_ui::Toggle::new("voice-raw-audio-switch", t(app, "Raw audio", &[]), on)
        .hide_label()
        .on_change(|app, on, _| consent::set_raw_audio(app, on))
        .switch(app);
    device_row(app, "voice-raw-audio", "Raw audio", about, false, |_| {}).control(toggle).build(app)
}

/// A switch for a setting on this device, and whether it can be used now.
fn switch_row(
    app: &App,
    id: &str,
    title: &str,
    about: &str,
    on: bool,
    usable: bool,
    set: fn(&mut client::ClientSettings, bool),
    reset: fn(&mut client::ClientSettings),
    default: bool,
) -> El {
    let switch = device_switch(app, id, title, on, set).disabled(!usable);
    device_row(app, id, title, about, on != default, reset).control(switch).build(app)
}

/// Text in a field cut to what the server takes.
fn within(edit: &mut TextEdit, most: usize) {
    if edit.text.chars().count() > most {
        *edit = TextEdit::new(edit.text.chars().take(most).collect::<String>());
    }
}
