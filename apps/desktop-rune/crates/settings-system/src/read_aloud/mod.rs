//! Reading replies aloud, through the voice chosen in Voice settings.
//!
//! ```ignore
//! row().children(read_aloud::button(app, &message_id, markdown))  // under a reply
//! col().children(read_aloud::bar(app))                            // above the composer
//! ```

mod player;
mod spoken;

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use rune::{El, Tx, el, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::client::{self, ReadAloudProvider};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, Select, Toast, font, toast};

use crate::http::{self, Body, Endpoint, LONG};
use player::Control;
pub use player::Status;

pub const SPEEDS: [f64; 4] = [0.75, 1.0, 1.25, 1.5];

struct Reading {
    message: String,
    status: Status,
    level: f32,
    /// Dropping it stops the reading.
    controls: Sender<Control>,
}

#[derive(Default)]
struct Reader {
    reading: Option<Reading>,
    /// Late events from an earlier reading are dropped.
    turn: u64,
    warmed: HashMap<(String, String), Instant>,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Reader::default());
}

/// Whether a voice is set up, so replies can offer a button.
pub fn enabled(app: &App) -> bool {
    let settings = &client::settings(app).read_aloud;
    let on = !matches!(settings.provider, ReadAloudProvider::Off | ReadAloudProvider::System);
    on && settings.environment_id.is_some()
}

/// What is happening with this message, or `None` when it is not being read.
pub fn status(app: &App, message: &str) -> Option<Status> {
    let reading = app.get::<Reader>().reading.as_ref()?;
    (reading.message == message).then_some(reading.status)
}

/// Reads a reply, or stops, cancels or resumes the one being read, as its button says.
pub fn toggle(app: &mut App, tx: &mut Tx, message: &str, markdown: &str) {
    match status(app, message) {
        None => read_from(app, tx, message, markdown, 0),
        Some(Status::Paused) => resume(app),
        Some(Status::Loading | Status::Playing) => stop(app),
    }
}

/// Reads from the paragraph that holds byte `from` of the markdown.
pub fn read_from(app: &mut App, tx: &mut Tx, message: &str, markdown: &str, from: usize) {
    stop(app);
    let settings = client::settings(app).read_aloud.clone();
    let endpoint = settings.environment_id.as_ref().and_then(|id| Endpoint::of(app, id));
    let (Some(endpoint), Some(handle)) = (endpoint, app.handle.clone()) else {
        let why = "Connect to the read-aloud environment selected in Settings → Voice.";
        return failed(app, tx, why);
    };
    let blocks = spoken::blocks(markdown, settings.skip_code_blocks);
    let start = blocks.iter().position(|block| block.source.end > from).unwrap_or(0);
    let pieces = spoken::pieces(&blocks[start..], 400, 1_500);
    if pieces.is_empty() {
        return failed(app, tx, "There is no text to read.");
    }
    let reader = app.get_mut::<Reader>();
    reader.turn += 1;
    let turn = reader.turn;
    let controls = player::read(endpoint, settings, pieces, move |event| {
        handle.update(move |app: &mut App, tx: &mut Tx| heard(app, tx, turn, event));
    });
    app.get_mut::<Reader>().reading = Some(Reading {
        message: message.to_owned(),
        status: Status::Loading,
        level: 0.0,
        controls,
    });
}

fn heard(app: &mut App, tx: &mut Tx, turn: u64, event: player::Event) {
    let reader = app.get_mut::<Reader>();
    if reader.turn != turn {
        return;
    }
    let Some(reading) = &mut reader.reading else {
        return;
    };
    match event {
        player::Event::Status(status) => reading.status = status,
        player::Event::Level(level) => reading.level = level,
        player::Event::Done => reader.reading = None,
        player::Event::Failed(why) => {
            reader.reading = None;
            failed(app, tx, &why);
        }
    }
}

fn failed(app: &mut App, tx: &mut Tx, why: &str) {
    let (title, why) = (t(app, "Could not read aloud", &[]), t(app, why, &[]));
    toast(app, tx, Toast::error(title).description(why));
}

fn control(app: &App, control: Control) {
    if let Some(reading) = &app.get::<Reader>().reading {
        _ = reading.controls.send(control);
    }
}

pub fn pause(app: &App) {
    control(app, Control::Pause);
}

pub fn resume(app: &App) {
    control(app, Control::Resume);
}

pub fn stop(app: &mut App) {
    app.get_mut::<Reader>().reading = None;
}

/// Loads a local voice ahead of time, for example when a reply's button is hovered.
pub fn warm(app: &mut App) {
    let settings = &client::settings(app).read_aloud;
    let Some(environment) = settings.environment_id.clone() else {
        return;
    };
    if settings.provider != ReadAloudProvider::Local {
        return;
    }
    let model = settings.model.clone();
    let key = (environment.clone(), model.clone());
    let warmed = &mut app.get_mut::<Reader>().warmed;
    if warmed.get(&key).is_some_and(|at| at.elapsed() < Duration::from_secs(4 * 60)) {
        return;
    }
    warmed.insert(key.clone(), Instant::now());
    let body = Body::Json(json!({ "model": model }));
    let path = "/api/voice/synthesis/local/prepare";
    http::call(app, &environment, "POST", path, body, LONG, move |app, _, result| {
        if result.is_err() {
            app.get_mut::<Reader>().warmed.remove(&key);
        }
    });
}

/// The button under a reply. `None` while reading aloud is off.
pub fn button(app: &App, message: &str, markdown: impl Fn(&App) -> String + 'static) -> Option<El> {
    if !enabled(app) {
        return None;
    }
    let (label, icon) = match status(app, message) {
        None => ("Read aloud", Icon::Volume2),
        Some(Status::Loading) => ("Cancel speech generation", Icon::X),
        Some(Status::Playing) => ("Stop reading", Icon::Square),
        Some(Status::Paused) => ("Resume reading", Icon::Play),
    };
    let label = t(app, label, &[]);
    let message = message.to_owned();
    let button = Button::icon(icon, label.clone())
        .key(format!("read-aloud-{message}"))
        .ghost()
        .size(ButtonSize::Xs)
        .tooltip(label)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let markdown = markdown(app);
            toggle(app, tx, &message, &markdown);
        });
    Some(button.build(app).on_hover(warm))
}

/// What is being read, how loud and how fast. `None` when nothing is.
pub fn bar(app: &App) -> Option<El> {
    let reading = app.get::<Reader>().reading.as_ref()?;
    let c = &app.colors;
    let paused = reading.status == Status::Paused;
    let small = |icon, label: &str, key: &str| {
        let label = t(app, label, &[]);
        Button::icon(icon, label.clone()).key(key).ghost().size(ButtonSize::Xs).tooltip(label)
    };
    let toggle = if paused {
        small(Icon::Play, "Resume reading", "read-aloud-resume")
            .on_press(|app: &mut App, _: &mut Tx| resume(app))
    } else {
        small(Icon::Pause, "Pause reading", "read-aloud-pause")
            .on_press(|app: &mut App, _: &mut Tx| pause(app))
    };
    let state = match reading.status {
        Status::Loading => "Preparing to read",
        Status::Paused => "Paused",
        Status::Playing => "Reading aloud",
    };
    let speed = client::settings(app).read_aloud.speed;
    let times = |speed: f64| format!("{speed}×");
    let mut speeds = Select::new("read-aloud-speed", t(app, "Read-aloud speed", &[]))
        .size(FieldSize::Compact)
        .width(72.0);
    for option in SPEEDS {
        speeds = speeds.option(option.to_string(), times(option));
    }
    let speeds =
        speeds.current(speed.to_string()).placeholder(times(speed)).on_change(|app, id, tx| {
            if let Ok(speed) = id.parse::<f64>() {
                client::update(app, tx, |settings| settings.read_aloud.speed = speed);
                control(app, Control::Speed(speed as f32));
            }
        });
    let level = if paused { 0.0 } else { reading.level };
    Some(
        row()
            .key("read-aloud-bar")
            .w_full()
            .h(36.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .role("toolbar")
            .label(t(app, "Read aloud", &[]))
            .child(toggle.build(app))
            .child(text(t(app, state, &[])).font(font::SMALL).color(c.text_muted))
            .child(el().grow(1.0))
            .child(waveform(app, level))
            .child(speeds.build(app))
            .child(
                small(Icon::Square, "Stop reading", "read-aloud-stop")
                    .on_press(|app: &mut App, _: &mut Tx| stop(app))
                    .build(app),
            ),
    )
}

/// Bars that stand taller in the middle, all following one loudness.
fn waveform(app: &App, level: f32) -> El {
    let color = app.colors.text;
    let bars = [0.5_f32, 0.8, 1.0, 0.8, 0.5].map(|shape| {
        let height = 14.0 * (0.2 + 0.8 * level * shape);
        el().w(2.0).h(height).radius(1.0).fill(color.alpha(0.3 + level * 0.55))
    });
    row().h(16.0).gap(2.0).items_center().children(bars)
}
