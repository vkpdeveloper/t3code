//! Drift: a global shortcut turns it on, it listens until turned off, and each thing the person
//! says goes to its own agent session on this computer's server. Port of
//! `apps/web/src/components/drift`.

mod listener;
mod placement;
mod segmenter;
mod view;
mod voice;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use rune::{Shortcut, ShortcutError, ShortcutId, Tx};
use serde::Deserialize;
use serde_json::json;
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route, RpcError, StreamEvent, Subscription};
use t3_prefs::client::{self, ClientSettingsChanged};
use t3_prefs::server::{self, ServerConfigChanged};
use t3_prefs::t;
use t3_prefs::types::{KeyShortcut, ModelSelection};
use t3_settings_system::voice::microphone::Recording;

use listener::Listener;
use segmenter::Segment;
use view::Look;
use voice::Transcriber;

const ERROR_SHOWN: Duration = Duration::from_secs(4);
/// A held shortcut repeats on X11, which would turn Drift on and off many times a second.
const KEY_REPEAT: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Phase {
    #[default]
    Off,
    Starting,
    Idle,
    Working,
}

/// Something Drift's agent put on the screen.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Screen {
    /// New each time something is shown.
    id: String,
    text: Option<String>,
    scale: f32,
    fill: bool,
    position: String,
    /// From the main display's top left.
    point: Option<Point>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
struct Point {
    x: f32,
    y: f32,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct Agent {
    phase: Phase,
    error: Option<String>,
    screen: Option<Screen>,
}

/// Drift while it is on.
struct Session {
    id: u64,
    environment: EnvironmentId,
    transcriber: Transcriber,
    microphone: Option<Recording>,
    listener: Listener,
    /// What was said waits here for the agent to open, then goes one after the other.
    said: VecDeque<String>,
    ready: bool,
    saying: bool,
}

#[derive(Default)]
struct Drift {
    /// The shortcut asked for, and the registration once the system gave it.
    wanted: Option<Shortcut>,
    held: Option<ShortcutId>,
    taken: bool,
    pressed: Option<Instant>,
    agent: Agent,
    following: Option<(EnvironmentId, Option<Subscription>)>,
    session: Option<Session>,
    /// Counts sessions, so what a closed one still sends is dropped.
    sessions: u64,
    error: Option<String>,
    errors: u64,
    windows: view::Windows,
}

impl Drift {
    fn session(&mut self, id: u64) -> Option<&mut Session> {
        self.session.as_mut().filter(|session| session.id == id)
    }
}

pub fn register(app: &mut App) {
    app.insert(Drift::default());
    app.on::<ClientSettingsChanged>(|app, tx, _| follow(app, tx));
    app.on::<ServerConfigChanged>(|app, tx, _| follow(app, tx));
    app.on::<Connected>(|app, tx, Connected(environment)| {
        // A new connection starts the stream over.
        let drift = app.get_mut::<Drift>();
        if drift.following.as_ref().is_some_and(|(followed, _)| followed == environment) {
            drift.following = None;
        }
        follow(app, tx);
    });
    app.on::<Disconnected>(|app, tx, _| follow(app, tx));
}

/// Whether another app holds Drift's shortcut, so pressing it does nothing here.
pub fn shortcut_taken(app: &App) -> bool {
    app.get::<Drift>().taken
}

/// Holds the shortcut and follows the agent while Drift is on in Settings, and lets go of both,
/// the microphone and the session when it is not.
fn follow(app: &mut App, tx: &mut Tx) {
    let settings = client::settings(app);
    let home = server::primary_environment(app).filter(|home| {
        settings.drift_enabled && server::has_setting(app, home, "enableAgentComputerUse")
    });
    let shortcut = home.as_ref().and_then(|_| accelerator(&settings.drift_shortcut));
    hold(app, shortcut);

    let drift = app.get::<Drift>();
    if drift.following.as_ref().map(|(followed, _)| followed) == home.as_ref() {
        return;
    }
    let moved = drift.session.as_ref().is_some_and(|it| Some(&it.environment) != home.as_ref());
    if moved {
        turn_off(app, tx);
    }
    let stream = home.as_ref().and_then(|home| {
        app.subscribe(home, "drift.subscribe", json!({}), |app, tx, event| {
            let StreamEvent::Values(mut values) = event else { return };
            let agent = values.pop().and_then(|value| serde_json::from_value(value).ok());
            if let Some(agent) = agent {
                app.get_mut::<Drift>().agent = agent;
                show(app, tx);
            }
        })
    });
    let drift = app.get_mut::<Drift>();
    drift.agent = Agent::default();
    drift.following = home.map(|home| (home, stream));
}

fn accelerator(shortcut: &KeyShortcut) -> Option<Shortcut> {
    let held = [
        (shortcut.mod_key, "mod"),
        (shortcut.ctrl_key, "ctrl"),
        (shortcut.meta_key, "super"),
        (shortcut.alt_key, "alt"),
        (shortcut.shift_key, "shift"),
    ];
    let key = match shortcut.key.as_str() {
        " " => "space",
        "+" => "plus",
        key => key.strip_prefix("arrow").unwrap_or(key),
    };
    let held = held.into_iter().filter(|(held, _)| *held).map(|(_, name)| name);
    held.chain([key]).collect::<Vec<_>>().join("+").parse().ok()
}

fn hold(app: &mut App, shortcut: Option<Shortcut>) {
    let Some(handle) = app.handle.clone() else { return };
    let drift = app.get_mut::<Drift>();
    if drift.wanted == shortcut {
        return;
    }
    if let Some(held) = drift.held.take() {
        _ = handle.unregister_shortcut(held);
    }
    drift.taken = false;
    drift.wanted = shortcut.clone();
    let Some(shortcut) = shortcut else { return };
    // On Wayland the person is asked first, which can take minutes.
    std::thread::spawn(move || {
        let result = handle.register_shortcut_named(shortcut.clone(), "drift", "Drift", pressed);
        let updates = handle.clone();
        updates.update(move |app: &mut App, tx| {
            tx.live_only();
            let drift = app.get_mut::<Drift>();
            match result {
                Ok(id) if drift.wanted.as_ref() == Some(&shortcut) => drift.held = Some(id),
                // Changed again while the system was deciding.
                Ok(id) => _ = handle.unregister_shortcut(id),
                Err(why) => drift.taken = matches!(why, ShortcutError::Conflict),
            }
        });
    });
}

fn pressed(app: &mut App, tx: &mut Tx) {
    let now = Instant::now();
    let before = app.get_mut::<Drift>().pressed.replace(now);
    if before.is_some_and(|before| now - before < KEY_REPEAT) {
        return;
    }
    if app.get::<Drift>().session.is_some() { turn_off(app, tx) } else { turn_on(app, tx) }
}

/// Lets go of the microphone and the agent. Nothing said is sent any more.
fn turn_off(app: &mut App, tx: &mut Tx) {
    let Some(session) = app.get_mut::<Drift>().session.take() else { return };
    if let Some(microphone) = session.microphone {
        microphone.finish();
    }
    app.call(&session.environment, "drift.end", json!({}), |_, _, _| {});
    show(app, tx);
}

fn model(app: &App, home: &EnvironmentId) -> Option<ModelSelection> {
    let providers = server::providers(app, home);
    let preferences = server::model_preferences(app, home);
    let hidden = |instance: &str, model: &str| {
        preferences.get(instance).is_some_and(|it| it.hidden_models.iter().any(|it| it == model))
    };
    let runs = |provider: &&server::ServerProvider| {
        provider.enabled
            && provider.installed
            && provider.auth.status != server::AuthStatus::Unauthenticated
            && provider.availability.as_deref() != Some("unavailable")
    };
    let chosen = client::settings(app).drift_model_selection.clone();
    chosen
        .or_else(|| {
            let usual = server::settings(app, home).default_model_selection.clone()?;
            let provider =
                providers.iter().filter(runs).find(|it| it.instance_id == usual.instance_id);
            provider.filter(|_| !hidden(&usual.instance_id, &usual.model)).map(|_| usual)
        })
        .or_else(|| {
            providers.iter().filter(runs).find_map(|provider| {
                let instance = &provider.instance_id;
                let models = provider.models.iter();
                let mut listed = models.filter(|it| !it.is_legacy && !hidden(instance, &it.slug));
                let model = listed.clone().find(|it| it.is_default).or_else(|| listed.next())?;
                Some(ModelSelection {
                    instance_id: instance.clone(),
                    model: model.slug.clone(),
                    options: None,
                })
            })
        })
}

fn turn_on(app: &mut App, tx: &mut Tx) {
    let Some(home) = server::primary_environment(app) else { return };
    let Some(model) = model(app, &home) else {
        let message = t(app, "Choose a model for Drift in Settings", &[]);
        return fail(app, tx, message);
    };
    let Some(transcriber) = Transcriber::new(app, &home) else {
        let message = t(app, "Set up voice input first", &[]);
        fail(app, tx, message);
        app.emit(tx, Navigate(Route::Settings("voice")));
        return tx.focus_window("main");
    };
    let start = json!({
        "modelSelection": model,
        "openAIRealtime": transcriber.realtime().then_some(&transcriber.options),
    });
    let drift = app.get_mut::<Drift>();
    drift.sessions += 1;
    drift.error = None;
    let id = drift.sessions;
    drift.session = Some(Session {
        id,
        environment: home.clone(),
        transcriber,
        microphone: None,
        listener: Listener::default(),
        said: VecDeque::new(),
        ready: false,
        saying: false,
    });
    app.call(&home, "drift.start", start, move |app, tx, result| {
        let Some(session) = app.get_mut::<Drift>().session(id) else { return };
        match result {
            Ok(_) => {
                session.ready = true;
                say(app, id);
            }
            Err(why) => fail(app, tx, reason(&why)),
        }
    });
    let microphone = voice::open(app, id);
    if let Some(session) = app.get_mut::<Drift>().session(id) {
        session.microphone = microphone;
    }
    show(app, tx);
}

/// Drift's own errors say why in `detail`, where others have a message.
fn reason(why: &RpcError) -> String {
    let detail = match why {
        RpcError::Failed(why) => why["detail"].as_str(),
        _ => None,
    };
    detail.map_or_else(|| why.to_string(), str::to_owned)
}

/// Shows what went wrong in the pill for a moment.
fn fail(app: &mut App, tx: &mut Tx, message: String) {
    let drift = app.get_mut::<Drift>();
    drift.error = Some(message);
    drift.errors += 1;
    let error = drift.errors;
    t3_ui::after(app, ERROR_SHOWN, move |app, tx| {
        let drift = app.get_mut::<Drift>();
        if drift.errors == error {
            drift.error = None;
            show(app, tx);
        }
    });
    show(app, tx);
}

fn microphone_lost(app: &mut App, tx: &mut Tx, id: u64, why: String) {
    if app.get_mut::<Drift>().session(id).is_none() {
        return;
    }
    let message = match why.is_empty() {
        true => t(app, "Drift could not use the microphone", &[]),
        false => why,
    };
    turn_off(app, tx);
    fail(app, tx, message);
}

fn heard(app: &mut App, tx: &mut Tx, id: u64, segment: Segment) {
    let Some(session) = app.get_mut::<Drift>().session(id) else { return };
    match segment {
        Segment::Start => session.listener.start(),
        Segment::Piece(sound) => {
            let piece = session.listener.piece(sound.len());
            let (home, transcriber) = (session.environment.clone(), session.transcriber.clone());
            transcriber.transcribe(app, &home, sound, move |app, tx, text| {
                if let Some(session) = app.get_mut::<Drift>().session(id) {
                    session.listener.text(piece, &text);
                    deliver(app, tx, id);
                }
            });
        }
        Segment::End => {
            session.listener.end();
            deliver(app, tx, id);
        }
    }
}

fn deliver(app: &mut App, tx: &mut Tx, id: u64) {
    if let Some(session) = app.get_mut::<Drift>().session(id) {
        let said = session.listener.finished();
        session.said.extend(said);
    }
    say(app, id);
    show(app, tx);
}

/// Sends the next thing that was said, once the one before it arrived.
fn say(app: &mut App, id: u64) {
    let Some(session) = app.get_mut::<Drift>().session(id) else { return };
    if !session.ready || session.saying {
        return;
    }
    let Some(text) = session.said.pop_front() else { return };
    session.saying = true;
    let home = session.environment.clone();
    app.call(&home, "drift.say", json!({ "text": text }), move |app, tx, result| {
        let Some(session) = app.get_mut::<Drift>().session(id) else { return };
        session.saying = false;
        if let Err(why) = result {
            let why = Some(reason(&why)).filter(|why| !why.is_empty());
            let why = why.unwrap_or_else(|| t(app, "Could not send that to Drift", &[]));
            fail(app, tx, why);
        }
        say(app, id);
    });
}

/// Brings the pill and the screen up to date.
fn show(app: &mut App, tx: &mut Tx) {
    // The app's own window shows none of this.
    tx.live_only();
    let drift = app.get::<Drift>();
    let on = drift.session.as_ref();
    // An agent that failed to start, or stopped, says why while Drift is on.
    let stopped = drift.agent.error.as_ref().filter(|_| drift.agent.phase == Phase::Off);
    let error = drift.error.as_ref().or(stopped.filter(|_| on.is_some()));
    let look = match (error, on) {
        (Some(error), _) => Some(Look::Failed(error.clone())),
        (None, None) => None,
        (None, Some(session)) => Some(match (session.listener.partial(), drift.agent.phase) {
            (Some(partial), _) => Look::Hearing(partial),
            (None, Phase::Starting) => Look::Starting(t(app, "Starting", &[])),
            (None, Phase::Working) => Look::Working(t(app, "Working", &[])),
            (None, Phase::Off | Phase::Idle) => Look::Listening(t(app, "Listening", &[])),
        }),
    };
    let screen = on.and(drift.agent.screen.clone());
    let mut windows = std::mem::take(&mut app.get_mut::<Drift>().windows);
    windows.show(app, look, screen);
    app.get_mut::<Drift>().windows = windows;
}

/// Shows Drift as it looks in one state, for examples.
#[doc(hidden)]
pub fn set_fixture(app: &mut App, look: &str, text: &str, screen: serde_json::Value) {
    let look = match look {
        "failed" => Look::Failed(text.into()),
        "hearing" => Look::Hearing(text.into()),
        "working" => Look::Working(text.into()),
        _ => Look::Listening(text.into()),
    };
    let mut windows = std::mem::take(&mut app.get_mut::<Drift>().windows);
    windows.show(app, Some(look), serde_json::from_value(screen).ok());
    windows.level(0.6);
    app.get_mut::<Drift>().windows = windows;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_shortcuts_are_ones_the_system_can_hold() {
        let shortcut = |key: &str| {
            let shortcut = KeyShortcut { key: key.into(), alt_key: true, ..Default::default() };
            accelerator(&shortcut).map(|it| it.to_string())
        };
        assert_eq!(shortcut("d").as_deref(), Some("alt+d"));
        assert_eq!(shortcut(" ").as_deref(), Some("alt+space"));
        assert_eq!(shortcut("arrowup").as_deref(), Some("alt+up"));
        assert_eq!(shortcut("launchmail"), None);
        assert!(accelerator(&client::ClientSettings::default().drift_shortcut).is_some());
    }
}
