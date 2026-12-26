//! Drift: Computer Use you talk to, from a shortcut anywhere on the desktop.

use rune::{Cx, El, Key, KeyEvent, Tx, col, row, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::intent::{Connected, ModalChanged};
use t3_core::{App, Route};
use t3_prefs::types::KeyShortcut;
use t3_prefs::{client, keys, server, t};
use t3_rpc::{StreamEvent, Subscription};
use t3_ui::{Button, ButtonKind, ButtonSize, font};

use super::{nested, page};
use crate::jump;
use crate::models::ModelSelect;
use crate::rows::{device, device_toggle, field, named, section};

const PAGE: Route = Route::Settings("drift");
const RECORDER: &str = "drift-shortcut-record";

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ComputerUse {
    supported: bool,
    installed: Option<bool>,
    accessibility: Option<bool>,
    screen_recording: Option<bool>,
}

#[derive(Deserialize)]
struct Request {
    said: String,
    reply: Option<String>,
    status: String,
}

#[derive(Default)]
struct Drift {
    /// None until this computer's server answered.
    computer_use: Option<ComputerUse>,
    /// Newest last, as the server sends them.
    recent: Vec<Request>,
    live: Option<Subscription>,
    recording: bool,
}

pub fn register(app: &mut App) {
    app.insert(Drift::default());
    // Pressing the shortcut being recorded must not run it.
    keys::suspend(app, |app, tx| app.get::<Drift>().recording && tx.focus_within(RECORDER));
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        *app.get_mut::<Drift>() = Drift::default();
        if *route == Some(PAGE) {
            follow(app);
        }
    });
    app.on::<Connected>(|app, _, _| {
        if app.shows(&PAGE) {
            follow(app);
        }
    });
}

fn follow(app: &mut App) {
    #[derive(Deserialize)]
    struct State {
        recent: Vec<Request>,
    }
    let here = server::primary_environment(app)
        .filter(|here| server::has_setting(app, here, "enableAgentComputerUse"));
    let Some(here) = here else { return };
    app.call(&here, "computerUse.status", json!({}), |app, tx, reply| {
        let status = reply.ok().and_then(|status| serde_json::from_value(status).ok());
        app.get_mut::<Drift>().computer_use = status;
        tx.animated();
    });
    let on = |app: &mut App, tx: &mut Tx, event: StreamEvent| {
        let StreamEvent::Values(values) = event else { return };
        if let Some(Ok(state)) = values.into_iter().last().map(serde_json::from_value::<State>) {
            app.get_mut::<Drift>().recent = state.recent;
            tx.animated();
        }
    };
    let live = app.subscribe(&here, "drift.subscribe", json!({}), on);
    app.get_mut::<Drift>().live = live;
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let on = client::settings(app).drift_enabled;
    let state = app.get::<Drift>();
    let supported = state.computer_use.as_ref().is_none_or(|status| status.supported);
    let about = if supported {
        "Press the shortcut, then just talk. Drift listens and works on your Mac with Computer Use until you press it again."
    } else {
        "Drift works through Computer Use, which runs only on a Mac."
    };
    let switch = device_toggle(app, "drift", field!(drift_enabled), !supported)
        .description(t(app, about, &[]))
        .build(app);
    let mut rows = vec![switch];
    if on && supported {
        let below = [shortcut(app), computer_use(app), voice(app), model(app)];
        rows.extend(below.map(|setting| nested(app, setting)));
    }
    let mut sections = vec![section(app, "", rows)];
    if on && !state.recent.is_empty() {
        let recent = state.recent.iter().rev().map(|request| said(app, request));
        sections.push(section(app, "Recent", recent));
    }
    page(sections)
}

pub(super) fn stored(chord: &KeyEvent, tx: &Tx) -> Option<KeyShortcut> {
    let mods = chord.mods;
    if !(mods.cmd || mods.ctrl || mods.alt || mods.shift || mods.logo) {
        // Without a modifier it would take that key from every app.
        return None;
    }
    let written = keys::wire_text(&keys::recorded(chord, tx)?)?;
    let mut shortcut = KeyShortcut::default();
    let (held, key) = match written.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => written.rsplit_once('+')?,
    };
    shortcut.key = if key == "space" { " ".into() } else { key.into() };
    for held in held.split('+') {
        match held {
            "mod" => shortcut.mod_key = true,
            "ctrl" => shortcut.ctrl_key = true,
            "meta" | "cmd" => shortcut.meta_key = true,
            "alt" => shortcut.alt_key = true,
            "shift" => shortcut.shift_key = true,
            _ => return None,
        }
    }
    Some(shortcut)
}

fn record(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !app.get::<Drift>().recording || matches!(event.key, Key::Tab) {
        return false;
    }
    if matches!(event.key, Key::Escape) {
        app.get_mut::<Drift>().recording = false;
    } else if let Some(shortcut) = stored(event, tx) {
        app.get_mut::<Drift>().recording = false;
        client::update(app, tx, |settings| settings.drift_shortcut = shortcut);
    }
    tx.animated();
    true
}

fn shortcut(app: &App) -> El {
    let recording = app.get::<Drift>().recording;
    let saved = client::settings(app).drift_shortcut.chord();
    let label = match saved {
        _ if recording => t(app, "Press shortcut…", &[]),
        Some(chord) => chord.label_on(rune::KeyPlatform::current()),
        None => String::new(),
    };
    let kind = if recording { ButtonKind::Secondary } else { ButtonKind::Outline };
    let button = Button::new(label)
        .key(RECORDER)
        .kind(kind)
        .size(ButtonSize::Sm)
        .tooltip(t(app, "Change Drift's shortcut", &[]))
        .on_press(|app, tx| {
            app.get_mut::<Drift>().recording = true;
            tx.focus(RECORDER, false);
            tx.animated();
        })
        .build(app)
        .on_key(record)
        .on_focus_lost(|app: &mut App, tx: &mut Tx| {
            app.get_mut::<Drift>().recording = false;
            tx.animated();
        });
    device(app, "drift-shortcut", field!(drift_shortcut))
        .description(t(app, "Turns Drift on and off.", &[]))
        .control(button)
        .build(app)
}

fn computer_use(app: &App) -> El {
    let status = app.get::<Drift>().computer_use.as_ref();
    let ready = status.is_some_and(|status| {
        [status.installed, status.accessibility, status.screen_recording] == [Some(true); 3]
    });
    let row = named(app, "drift-computer-use");
    if !ready {
        return row.build(app);
    }
    let ready = text(t(app, "Ready", &[])).font(font::SMALL).color(app.colors.text_muted);
    row.control(ready).build(app)
}

fn voice(app: &App) -> El {
    let change = Button::new(t(app, "Change", &[]))
        .key("drift-voice-change")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| {
            jump::open_setting(app, tx, "voice-transcription-destination");
        });
    named(app, "drift-voice").control(change.build(app)).build(app)
}

fn model(app: &App) -> El {
    let here: Vec<_> = server::primary_environment(app).into_iter().collect();
    let saved = client::settings(app).drift_model_selection.clone();
    let shown = saved.or_else(|| crate::models::automatic(app, here.first()?));
    let select = ModelSelect::new("drift-model", &here, shown, |app, model, tx| {
        client::update(app, tx, |settings| settings.drift_model_selection = Some(model));
    });
    device(app, "drift-model", field!(drift_model_selection)).control(select.build(app)).build(app)
}

fn said(app: &App, request: &Request) -> El {
    let c = &app.colors;
    let status = match request.status.as_str() {
        "working" => Some("Working"),
        "stopped" => Some("Stopped"),
        "failed" => Some("Failed"),
        "ignored" => Some("Not for Drift"),
        _ => None,
    };
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);
    let words = text(&request.said).font(font::BODY).color(c.text).wrap().grow(1.0).min_w(0.0);
    let line = row().w_full().gap(8.0).child(words);
    let line = line.children(status.map(|status| small(t(app, status, &[]))));
    let reply = request.reply.clone().map(|reply| small(reply).wrap());
    col().w_full().px(16.0).py(10.0).gap(2.0).child(line).children(reply)
}
