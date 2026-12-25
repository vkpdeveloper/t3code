//! The thread that makes speech a piece at a time and plays it.

use std::io::Cursor;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use serde_json::{Value, json};
use t3_prefs::client::ReadAloud;

use crate::http::{Body, Endpoint, LONG, SHORT, encode};

pub enum Control {
    Pause,
    Resume,
    Speed(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Loading,
    Playing,
    Paused,
}

pub enum Event {
    Status(Status),
    Level(f32),
    Done,
    Failed(String),
}

/// Reads `pieces` in order until they end or the returned handle is dropped.
pub fn read(
    endpoint: Endpoint,
    settings: ReadAloud,
    pieces: Vec<String>,
    on: impl Fn(Event) + Send + 'static,
) -> Sender<Control> {
    let (controls, heard) = channel();
    std::thread::spawn(move || match run(&endpoint, &settings, pieces, &heard, &on) {
        Ok(true) => on(Event::Done),
        Ok(false) => {}
        Err(why) => on(Event::Failed(why)),
    });
    controls
}

struct Sound {
    source: rodio::buffer::SamplesBuffer,
    /// Loudness every [`TICK`].
    levels: Vec<f32>,
}

const TICK: Duration = Duration::from_millis(50);

/// `false` when the listener went away first.
fn run(
    endpoint: &Endpoint,
    settings: &ReadAloud,
    pieces: Vec<String>,
    controls: &Receiver<Control>,
    on: &dyn Fn(Event),
) -> Result<bool, String> {
    on(Event::Status(Status::Loading));
    let provider = settings.provider.as_str();
    let catalog = endpoint
        .json("GET", &format!("/api/voice/synthesis/{provider}/models"), Body::Empty, SHORT)
        .map_err(|why| why.message)?;
    if let Some(why) = catalog["error"].as_str() {
        return Err(why.to_owned());
    }
    let model = Some(settings.model.as_str()).filter(|model| !model.is_empty());
    let model = model.or(catalog["defaultModel"].as_str()).unwrap_or_default().to_owned();
    // Sound a provider already sped up plays as it is.
    let made_at = if applies_speed(&catalog, &model) { settings.speed as f32 } else { 1.0 };

    // One piece is made ahead while the one before it plays.
    let (made, sounds) = std::sync::mpsc::sync_channel::<Result<Sound, String>>(1);
    let maker = (endpoint.clone(), settings.clone());
    std::thread::spawn(move || {
        let (endpoint, settings) = maker;
        for piece in pieces {
            let sound = make(&endpoint, &settings, &model, &piece);
            let failed = sound.is_err();
            if made.send(sound).is_err() || failed {
                return;
            }
        }
    });

    let output: MixerDeviceSink = DeviceSinkBuilder::open_default_sink()
        .map_err(|_| "Could not play the generated speech.".to_owned())?;
    let player = Player::connect_new(output.mixer());
    player.set_speed(settings.speed as f32 / made_at);
    let mut paused = false;
    // Applies a control, or reports that the reader has gone.
    let obey = |paused: &mut bool, wait: Duration| match controls.recv_timeout(wait) {
        Ok(Control::Pause) => {
            *paused = true;
            player.pause();
            on(Event::Status(Status::Paused));
            true
        }
        Ok(Control::Resume) => {
            *paused = false;
            player.play();
            let status = if player.empty() { Status::Loading } else { Status::Playing };
            on(Event::Status(status));
            true
        }
        Ok(Control::Speed(speed)) => {
            player.set_speed(speed / made_at);
            true
        }
        Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => false,
    };
    loop {
        let sound = loop {
            match sounds.try_recv() {
                Ok(sound) => break sound?,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return Ok(true),
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if !obey(&mut paused, TICK) {
                        return Ok(false);
                    }
                }
            }
        };
        player.append(sound.source);
        if !paused {
            on(Event::Status(Status::Playing));
        }
        let mut level = 0.0;
        while !player.empty() {
            // Paused, nothing changes until a control arrives, so nothing needs to wake.
            let wait = if paused { Duration::from_secs(3_600) } else { TICK };
            if !obey(&mut paused, wait) {
                return Ok(false);
            }
            if !paused {
                let at = player.get_pos().as_millis() / TICK.as_millis();
                let target = sound.levels.get(at as usize).copied().unwrap_or(0.0);
                level += (target - level) * if target > level { 0.5 } else { 0.25 };
                on(Event::Level(level));
            }
        }
        if !paused {
            on(Event::Status(Status::Loading));
        }
    }
}

fn applies_speed(catalog: &Value, model: &str) -> bool {
    let models = catalog["models"].as_array();
    let own = models.and_then(|models| models.iter().find(|entry| entry["id"] == model));
    own.and_then(|entry| entry["speedAppliedByProvider"].as_bool())
        .or(catalog["speedAppliedByProvider"].as_bool())
        .unwrap_or(false)
}

fn make(
    endpoint: &Endpoint,
    settings: &ReadAloud,
    model: &str,
    text: &str,
) -> Result<Sound, String> {
    let provider = settings.provider.as_str();
    let request = json!({
        "text": text,
        "model": model,
        "voice": settings.voice,
        "speed": settings.speed,
        "language": settings.language,
    });
    let path = format!("/api/voice/synthesis/{provider}/stream");
    let started =
        endpoint.json("POST", &path, Body::Json(request), LONG).map_err(|why| why.message)?;
    let token = encode(started["token"].as_str().unwrap_or_default());
    let file = endpoint
        .bytes(&format!("/api/voice/synthesis/audio?token={token}"), LONG)
        .map_err(|why| why.message)?;
    decode(file).ok_or_else(|| "Could not play the generated speech.".into())
}

fn decode(file: Vec<u8>) -> Option<Sound> {
    let decoder = Decoder::new(Cursor::new(file)).ok()?;
    let (channels, rate) = (decoder.channels(), decoder.sample_rate());
    let samples: Vec<f32> = decoder.collect();
    if samples.is_empty() {
        return None;
    }
    let tick = (rate.get() as usize * usize::from(channels.get()) / 20).max(1);
    let loudness = |samples: &[f32]| {
        let energy: f32 = samples.iter().map(|sample| sample * sample).sum();
        ((energy / samples.len() as f32).sqrt() * 4.0).min(1.0)
    };
    let levels = samples.chunks(tick).map(loudness).collect();
    Some(Sound { source: rodio::buffer::SamplesBuffer::new(channels, rate, samples), levels })
}
