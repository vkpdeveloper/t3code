//! The device on screen: its stream, input, settings and tools.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rune::{Drag, GesturePhase, Phase, PhysicalInput, PhysicalKeyCode, Pixels, Tx, WheelEvent};
use serde_json::{Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::Toast;

use crate::codec;
use crate::model::{
    self, Detail, Device, DeviceKey, Element, Foreground, HostKind, LogEntry, Platform,
};
use crate::net::{self, Hub, Worker};
use crate::protocol::{HardwareButton, Input, Orientation, Screen, Touch, Wire};
use crate::state::{self, Devices, Fields};
use crate::stream::{Event, Stream};

const CODEC_OFF: &str = "H.264 video is off. Turn it on in Settings > Devices.";
const DOUBLE_HOME: Duration = Duration::from_millis(400);
/// How long the wheel rests before the finger it moves lifts.
const WHEEL_REST: Duration = Duration::from_millis(120);

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Connecting,
    Streaming,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recording {
    Off,
    On,
    Ending,
}

pub struct Live {
    pub device: Device,
    pub kind: HostKind,
    hub: Hub,
    /// Keeps the last frame while the stream reconnects.
    pub pixels: Pixels,
    stream: Option<Stream>,
    /// Counts streams, so events still on their way from an old one are ignored.
    generation: u64,
    pub status: Status,
    pub framed: bool,
    /// The stream has been silent long enough to say so.
    pub waiting: bool,
    pub screen: Option<Screen>,
    pub input: bool,
    pub input_detail: Option<String>,
    touching: bool,
    held: Vec<PhysicalKeyCode>,
    wheel: Option<Wheel>,
    last_home: Option<Instant>,

    pub capturing: bool,
    pub recording: Recording,
    pub capture_error: Option<String>,

    pub detail: Option<Detail>,
    pub acting: bool,
    pub controls_error: Option<String>,
    /// From the live feed once it has spoken; the settings answer names one until then.
    foreground: Option<Option<Foreground>>,
    pub folded: Option<bool>,
    pub folding: bool,

    pub tools: bool,
    pub elements: Vec<Element>,
    pub log: Vec<LogEntry>,
    foreground_feed: Option<Worker>,
    element_feed: Option<Worker>,
    log_feed: Option<Worker>,
}

struct Wheel {
    x: f32,
    y: f32,
    turn: u64,
}

impl Live {
    pub fn foreground(&self) -> Option<&Foreground> {
        match &self.foreground {
            Some(live) => live.as_ref(),
            None => self.detail.as_ref()?.foreground_app.as_ref(),
        }
    }

    pub fn controls_off(&self) -> bool {
        self.acting || self.detail.is_none()
    }

    pub fn shows_elements(&self) -> bool {
        self.element_feed.is_some()
    }

    pub fn follows_log(&self) -> bool {
        self.log_feed.is_some()
    }

    fn send(&self, input: Input) {
        if let Some(stream) = &self.stream {
            stream.send(&input);
        }
    }

    fn release_keys(&mut self) {
        for code in std::mem::take(&mut self.held) {
            self.send(Input::Key { code, down: false, text: None });
        }
    }
}

pub fn live<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Live> {
    app.get::<Devices>().live.get(thread)
}

pub fn live_mut<'a>(app: &'a mut App, thread: &ThreadRef) -> Option<&'a mut Live> {
    app.get_mut::<Devices>().live.get_mut(thread)
}

/// Runs when a thread's active device appears on screen.
pub fn start(app: &mut App, thread: &ThreadRef) {
    let Some(device) = state::active(app, thread).cloned() else { return };
    let Some(server) = app.environments.get(&thread.environment) else { return };
    let service = &state::environment(app, &thread.environment).expect("it has a device").state;
    let kind = service.host(&device.host_id).map(|host| host.kind).unwrap_or_default();
    let path = match service.hub_base_path.as_str() {
        "" => "/api/device-hub",
        path => path,
    };
    let Some(signer) = t3_cloud::signer(app, &thread.environment) else { return };
    let leased = kind == HostKind::Simlock;
    let hub = Hub {
        base: format!("{}{path}", server.http_base.trim_end_matches('/')),
        signer,
        host: device.host_id.clone(),
        device: device.id.clone(),
        wire: if leased || device.platform == Platform::Ios { Wire::Sim } else { Wire::Emu },
    };
    let live = Live {
        kind,
        hub,
        pixels: Pixels::new(),
        stream: None,
        generation: 0,
        status: Status::Connecting,
        framed: false,
        waiting: false,
        screen: None,
        input: false,
        input_detail: None,
        touching: false,
        held: Vec::new(),
        wheel: None,
        last_home: None,
        capturing: false,
        recording: Recording::Off,
        capture_error: None,
        detail: None,
        acting: false,
        controls_error: None,
        foreground: None,
        folded: None,
        folding: false,
        tools: false,
        elements: Vec::new(),
        log: Vec::new(),
        foreground_feed: None,
        element_feed: None,
        log_feed: None,
        device,
    };
    app.get_mut::<Devices>().live.insert(thread.clone(), live);
    state::thread_mut(app, thread).fields = Fields::default();
    connect(app, thread);
    if kind.runs_commands() {
        read_settings(app, thread);
        follow_foreground(app, thread);
    }
}

/// Runs when the device leaves the screen, which can be after the next one has started.
pub fn end(app: &mut App, thread: &ThreadRef, device: &DeviceKey) {
    if live(app, thread).is_some_and(|live| live.device.is(device)) {
        app.get_mut::<Devices>().live.remove(thread);
    }
}

/// Opens the stream, or opens it again after it failed.
pub fn connect(app: &mut App, thread: &ThreadRef) {
    let Some(handle) = app.handle.clone() else { return };
    let Some(live) = live_mut(app, thread) else { return };
    live.generation += 1;
    live.status = Status::Connecting;
    live.framed = false;
    live.input = false;
    live.input_detail = None;
    let (generation, of) = (live.generation, thread.clone());
    if !codec::is_enabled(app) {
        live_mut(app, thread).expect("it was just here").status = Status::Failed(CODEC_OFF.into());
        return;
    }
    // Fetching the decoder can take seconds, which a running stream would spend falling behind.
    std::thread::spawn(move || {
        let codec = codec::load().map(drop);
        handle.clone().update(move |app: &mut App, _: &mut Tx| match codec {
            Ok(()) => open(app, &of, generation),
            Err(why) => {
                if let Some(live) = current(app, &of, generation) {
                    live.status = Status::Failed(why);
                }
            }
        });
    });
}

fn current<'a>(app: &'a mut App, thread: &ThreadRef, generation: u64) -> Option<&'a mut Live> {
    live_mut(app, thread).filter(|live| live.generation == generation)
}

/// Ends every stream on screen.
pub fn codec_off(app: &mut App) {
    for live in app.get_mut::<Devices>().live.values_mut() {
        live.generation += 1;
        live.stream = None;
        live.input = false;
        live.status = Status::Failed(CODEC_OFF.into());
    }
}

fn open(app: &mut App, thread: &ThreadRef, generation: u64) {
    let Some(handle) = app.handle.clone() else { return };
    let Some(live) = current(app, thread, generation) else { return };
    let of = thread.clone();
    let stream = Stream::open(
        live.hub.clone(),
        live.kind == HostKind::Simlock,
        live.pixels.clone(),
        move |event| {
            let of = of.clone();
            handle.update(move |app: &mut App, tx: &mut Tx| hear(app, tx, &of, generation, event));
        },
    );
    match stream {
        Ok(stream) => live.stream = Some(stream),
        Err(error) => live.status = Status::Failed(error.to_string()),
    }
}

fn hear(app: &mut App, tx: &mut Tx, thread: &ThreadRef, generation: u64, event: Event) {
    // The recording is the person's even if they have left the device since.
    if let Event::Recorded(result) = event {
        return recorded(app, tx, thread, result);
    }
    let Some(live) = current(app, thread, generation) else {
        return tx.live_only();
    };
    match event {
        Event::Connecting(_) => {
            live.status = Status::Connecting;
            live.waiting = false;
            let of = thread.clone();
            t3_ui::after(app, Duration::from_secs(2), move |app, _| {
                if let Some(live) = live_mut(app, &of) {
                    live.waiting = live.status == Status::Connecting;
                }
            });
        }
        Event::Streaming => {
            live.status = Status::Streaming;
            live.framed = true;
        }
        Event::Failed(why) => {
            live.status = Status::Failed(why);
            live.stream = None;
        }
        Event::Unauthorized => {
            let why = "This session can no longer reach the device. Reconnect to try again.";
            live.status = Status::Failed(why.into());
            live.stream = None;
        }
        Event::Screen(screen) => {
            live.screen = Some(screen);
            read_fold(app, thread);
        }
        Event::Input { connected, detail } => {
            live.input = connected;
            live.input_detail = detail;
            if !connected {
                live.touching = false;
                live.wheel = None;
                live.held.clear();
            }
        }
        Event::Recorded(_) => unreachable!("handled above"),
    }
    tx.animated();
}

pub fn drag(app: &mut App, thread: &ThreadRef, drag: &Drag) {
    let Some(live) = live_mut(app, thread) else { return };
    let (x, y) = ((drag.x / drag.w).clamp(0.0, 1.0), (drag.y / drag.h).clamp(0.0, 1.0));
    let touch = match drag.phase {
        Phase::Down if live.input => {
            lift_wheel(live);
            live.touching = true;
            Touch::Down
        }
        Phase::Move if live.touching => Touch::Move,
        Phase::Up if live.touching => {
            live.touching = false;
            Touch::Up
        }
        _ => return,
    };
    live.send(Input::Touch(touch, x, y));
}

fn lift_wheel(live: &mut Live) {
    if let Some(wheel) = live.wheel.take() {
        live.send(Input::Touch(Touch::Up, wheel.x, wheel.y));
    }
}

/// Devices know fingers, not wheels: scrolling presses at the pointer and drags from there.
pub fn wheel(app: &mut App, thread: &ThreadRef, size: [f32; 2], event: &WheelEvent) {
    let Some(live) = live_mut(app, thread).filter(|live| live.input && !live.touching) else {
        return;
    };
    // Coasting is the device's own work after the finger lifts.
    if event.momentum || event.phase == GesturePhase::Ended {
        return lift_wheel(live);
    }
    let [width, height] = size;
    let next = match &live.wheel {
        Some(wheel) => Wheel {
            x: wheel.x + event.dx / width,
            y: wheel.y + event.dy / height,
            turn: wheel.turn + 1,
        },
        None => {
            let (x, y) = (event.x / width, event.y / height);
            live.send(Input::Touch(Touch::Down, x, y));
            Wheel { x: x + event.dx / width, y: y + event.dy / height, turn: 0 }
        }
    };
    if !(0.0..=1.0).contains(&next.x) || !(0.0..=1.0).contains(&next.y) {
        // The finger ran off the edge. The next step presses again at the pointer.
        return lift_wheel(live);
    }
    let turn = next.turn;
    live.send(Input::Touch(Touch::Move, next.x, next.y));
    live.wheel = Some(next);
    let of = thread.clone();
    t3_ui::after(app, WHEEL_REST, move |app, tx| {
        tx.live_only();
        if let Some(live) = live_mut(app, &of)
            && live.wheel.as_ref().is_some_and(|wheel| wheel.turn == turn)
        {
            lift_wheel(live);
        }
    });
}

pub fn key(app: &mut App, thread: &ThreadRef, event: &PhysicalInput, tx: &mut Tx) -> bool {
    use PhysicalKeyCode as K;
    if tx.key_fallback().is_some() {
        return false;
    }
    let Some(live) = live_mut(app, thread) else { return false };
    match event {
        PhysicalInput::Key { key, pressed: false, .. } => {
            let Some(held) = live.held.iter().position(|code| code == key) else { return false };
            live.held.swap_remove(held);
            live.send(Input::Key { code: *key, down: false, text: None });
            true
        }
        PhysicalInput::Key { key, mods, text, .. } => {
            // App shortcuts on the Super or Command key stay the app's, except reload.
            if !live.input || (mods.logo && *key != K::KeyR) {
                return false;
            }
            if (mods.ctrl && *key == K::KeyV) || (mods.shift && *key == K::Insert) {
                if live.hub.wire == Wire::Emu {
                    let of = thread.clone();
                    tx.read_clipboard(move |app: &mut App, content, _| {
                        if let Some(live) = live_mut(app, &of)
                            && !content.text().is_empty()
                        {
                            live.send(Input::Text(content.text().to_owned()));
                        }
                    });
                }
                return true;
            }
            if !live.held.contains(key) {
                live.held.push(*key);
            }
            let types = |text: &&String| !mods.ctrl && !text.chars().any(char::is_control);
            let text = text.as_ref().filter(types).cloned();
            live.send(Input::Key { code: *key, down: true, text });
            true
        }
        PhysicalInput::FocusLost => {
            live.release_keys();
            false
        }
        PhysicalInput::Modifiers(_) => false,
    }
}

pub fn press(app: &mut App, thread: &ThreadRef, button: HardwareButton) {
    let Some(live) = live_mut(app, thread) else { return };
    let again = live.last_home.take().is_some_and(|at| at.elapsed() < DOUBLE_HOME);
    let button = match button {
        HardwareButton::Home if again => HardwareButton::Recents,
        HardwareButton::Home => {
            live.last_home = Some(Instant::now());
            button
        }
        _ => button,
    };
    live.send(Input::Button(button));
}

pub fn rotate(app: &mut App, thread: &ThreadRef) {
    if let Some(live) = live_mut(app, thread) {
        let next = live.screen.map_or(Orientation::Portrait, |screen| screen.orientation).next();
        live.send(Input::Turn(next));
    }
}

/// Runs blocking work on its own thread and brings the answer back.
fn background<T: Send + 'static>(
    app: &App,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(&mut App, &mut Tx, T) + Send + 'static,
) {
    let Some(handle) = app.handle.clone() else { return };
    std::thread::spawn(move || {
        let done = work();
        handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, done));
    });
}

fn file_name(device: &Device, extension: &str) -> String {
    let safe = |c: char| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' };
    let name: String = device.name.chars().map(safe).collect();
    format!("{name}-{}.{extension}", t3_prefs::now_ms())
}

pub fn screenshot(app: &mut App, thread: &ThreadRef) {
    let Some(live) = live_mut(app, thread).filter(|live| !live.capturing) else { return };
    live.capturing = true;
    live.capture_error = None;
    let (hub, name, of) = (live.hub.clone(), file_name(&live.device, "png"), thread.clone());
    let capture = move || {
        let failed = || "Screenshot capture failed. Try again.".to_owned();
        let agent = net::agent(Duration::from_secs(20));
        let mut answer =
            hub.post(&agent, "/api/screenshot?device={device}", None).map_err(|_| failed())?;
        if !answer.status().is_success() {
            let status = answer.status().as_u16();
            return Err(format!("Screenshot capture failed ({status}). Try again."));
        }
        let image = answer.body_mut().with_config().limit(64 << 20).read_to_vec();
        let image = image.map_err(|_| failed())?;
        if !image.starts_with(b"\x89PNG") || !image.ends_with(b"IEND\xaeB`\x82") {
            return Err("The device returned an incomplete screenshot. Try again.".into());
        }
        Ok(image)
    };
    background(app, capture, move |app, tx, result| {
        let live = live_mut(app, &of);
        match result {
            Ok(image) => {
                if let Some(live) = live {
                    live.capturing = false;
                }
                let title = t(app, "Save screenshot", &[]);
                t3_ui::choose_save_path(tx, &title, &name, move |app, path, tx| {
                    if let Err(error) = std::fs::write(path, image) {
                        t3_ui::toast(app, tx, Toast::error(error.to_string()));
                    }
                });
            }
            Err(why) => {
                if let Some(live) = live {
                    live.capturing = false;
                    live.capture_error = Some(why);
                }
            }
        }
    });
}

/// Asks where to save first, so the video is written straight to its place.
pub fn record(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(live) = live_mut(app, thread) else { return };
    if live.recording == Recording::On {
        live.recording = Recording::Ending;
        live.stream.iter().for_each(Stream::stop_recording);
        return;
    }
    let (name, of) = (file_name(&live.device, "mp4"), thread.clone());
    let title = t(app, "Record screen", &[]);
    t3_ui::choose_save_path(tx, &title, &name, move |app, path, _| record_to(app, &of, path));
}

fn record_to(app: &mut App, thread: &ThreadRef, path: PathBuf) {
    if let Some(live) = live_mut(app, thread)
        && let Some(stream) = &live.stream
    {
        stream.record(path);
        live.recording = Recording::On;
        live.capture_error = None;
    }
}

fn recorded(app: &mut App, tx: &mut Tx, thread: &ThreadRef, result: Result<PathBuf, String>) {
    if let Some(live) = live_mut(app, thread) {
        live.recording = Recording::Off;
    }
    let toast = match result {
        Ok(path) => {
            Toast::success(t(app, "Recording saved", &[])).description(path.display().to_string())
        }
        Err(why) => Toast::error(why),
    };
    t3_ui::toast(app, tx, toast);
}

fn read_settings(app: &mut App, thread: &ThreadRef) {
    let Some(live) = live(app, thread) else { return };
    let payload = json!({ "hostId": live.device.host_id, "deviceId": live.device.id });
    answer(app, thread, "device.detail", payload, |_| {});
}

/// Changes one thing on the device. Actions run one at a time. `then` runs if it worked.
pub fn act(
    app: &mut App,
    thread: &ThreadRef,
    action: Value,
    then: impl FnOnce(&mut App) + Send + 'static,
) {
    let Some(live) = live_mut(app, thread).filter(|live| !live.controls_off()) else { return };
    live.acting = true;
    live.controls_error = None;
    let mut payload = action;
    payload["hostId"] = json!(live.device.host_id);
    payload["deviceId"] = json!(live.device.id);
    answer(app, thread, "device.action", payload, then);
}

fn answer(
    app: &App,
    thread: &ThreadRef,
    method: &str,
    payload: Value,
    then: impl FnOnce(&mut App) + Send + 'static,
) {
    let of = thread.clone();
    let device = [payload["hostId"].clone(), payload["deviceId"].clone()];
    app.call(&thread.environment, method, payload, move |app, _, result| {
        let same = |live: &&mut Live| device == [json!(live.device.host_id), json!(live.device.id)];
        let Some(live) = live_mut(app, &of).filter(same) else { return };
        live.acting = false;
        let read = result
            .map_err(|error| model::error_text(&error))
            .and_then(|value| serde_json::from_value(value).map_err(|error| error.to_string()));
        match read {
            Ok(detail) => {
                live.detail = Some(detail);
                then(app);
            }
            Err(why) => live.controls_error = Some(why),
        }
    });
}

/// Brings a feed's messages to the live device on the UI thread.
fn to_live(
    app: &App,
    thread: &ThreadRef,
    apply: fn(&mut Live, Value),
) -> Option<impl Fn(Value) + Send + 'static> {
    let (handle, of) = (app.handle.clone()?, thread.clone());
    Some(move |value| {
        let of = of.clone();
        handle.update(move |app: &mut App, _: &mut Tx| {
            if let Some(live) = live_mut(app, &of) {
                apply(live, value);
            }
        });
    })
}

fn follow_foreground(app: &mut App, thread: &ThreadRef) {
    let on = to_live(app, thread, |live, value| {
        let id = value["bundleId"].as_str().filter(|id| !id.is_empty());
        live.foreground = Some(id.map(|id| Foreground { id: id.to_owned() }));
    });
    let Some((live, on)) = live_mut(app, thread).zip(on) else { return };
    if live.hub.wire == Wire::Sim {
        let path = "/appstate?device={device}".into();
        live.foreground_feed = Some(Worker::events(live.hub.clone(), path, on));
    }
}

pub fn show_elements(app: &mut App, thread: &ThreadRef, show: bool) {
    let on = to_live(app, thread, |live, value| {
        if live.shows_elements()
            && let Some(elements) = model::read_elements(live.device.platform, &value)
        {
            live.elements = elements;
        }
    });
    let Some((live, on)) = live_mut(app, thread).zip(on) else { return };
    live.elements.clear();
    let path = match live.device.platform {
        Platform::Ios => "/helper/{device}/ax",
        Platform::Android => "/api/accessibility?device={device}",
    };
    let hub = live.hub.clone();
    live.element_feed = show.then(|| Worker::poll(hub, path.into(), Duration::from_secs(2), on));
}

pub fn show_log(app: &mut App, thread: &ThreadRef, show: bool) {
    let on = to_live(app, thread, |live, value| model::read_log(&mut live.log, &value));
    let Some((live, on)) = live_mut(app, thread).zip(on) else { return };
    let path = "/api/event-log/events?device={device}&limit=100";
    let hub = live.hub.clone();
    live.log_feed = show.then(|| Worker::events(hub, path.into(), on));
}

/// Whether an answer from the fold route says the emulator is folded. `None` if it cannot fold.
fn folded(answer: &Value) -> Option<bool> {
    (answer["fold"]["supported"] == true).then(|| answer["fold"]["posture"] == "closed")
}

fn read_fold(app: &mut App, thread: &ThreadRef) {
    let Some(live) = live(app, thread).filter(|live| live.hub.wire == Wire::Emu && !live.folding)
    else {
        return;
    };
    let (hub, of) = (live.hub.clone(), thread.clone());
    let read =
        move || hub.get_json(&net::agent(Duration::from_secs(12)), "/api/fold?device={device}");
    background(app, read, move |app, _, answer| {
        if let (Some(live), Some(answer)) = (live_mut(app, &of), answer) {
            live.folded = folded(&answer);
        }
    });
}

pub fn fold(app: &mut App, thread: &ThreadRef, close: bool) {
    let Some(live) = live_mut(app, thread).filter(|live| !live.folding) else { return };
    live.folding = true;
    live.controls_error = None;
    let (hub, of) = (live.hub.clone(), thread.clone());
    let send = move || {
        let body = json!({ "posture": if close { "closed" } else { "opened" } });
        let agent = net::agent(Duration::from_secs(12));
        match hub.post(&agent, "/api/fold?device={device}", Some(&body)) {
            Ok(mut answer) if answer.status().is_success() => {
                answer.body_mut().read_json().ok().as_ref().and_then(folded)
            }
            _ => None,
        }
    };
    background(app, send, move |app, _, folded| {
        let Some(live) = live_mut(app, &of) else { return };
        live.folding = false;
        match folded {
            Some(folded) => live.folded = Some(folded),
            None => live.controls_error = Some("Could not change fold posture.".into()),
        }
    });
}
