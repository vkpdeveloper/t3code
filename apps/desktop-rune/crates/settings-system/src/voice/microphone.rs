//! Which microphone to record from, and the recording itself. The device opens in [`record`] and
//! nowhere else, and closes when the [`Recording`] is finished or dropped.

use std::str::FromStr;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use rodio::cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rodio::cpal::{self, ErrorKind, Sample, SampleFormat};
use t3_prefs::client::{ClientSettings, VoiceMicrophone};

use super::resampler::{Meter, Resampler};

#[derive(Clone, Debug, PartialEq)]
pub struct Microphone {
    pub id: String,
    pub label: String,
}

/// Connected microphones, without opening any. Slow enough to need its own thread.
pub fn connected() -> Vec<Microphone> {
    let Ok(devices) = cpal::default_host().input_devices() else {
        return Vec::new();
    };
    let mut found: Vec<Microphone> = Vec::new();
    for device in devices {
        let (Ok(id), Ok(description)) = (device.id(), device.description()) else {
            continue;
        };
        let id = id.to_string();
        // ALSA lists each card again for every plugin and channel layout. One is enough.
        if cfg!(target_os = "linux") && !id.contains("sysdefault:CARD=") {
            continue;
        }
        let label = description.name().lines().next().unwrap_or_default().trim().to_owned();
        let label = label.trim_end_matches(", Default Audio Device").to_owned();
        if !label.is_empty() && !found.iter().any(|known| known.id == id) {
            found.push(Microphone { id, label });
        }
    }
    found
}

pub fn key(entry: &VoiceMicrophone) -> &str {
    match entry {
        VoiceMicrophone::Default => "default",
        VoiceMicrophone::Device { device_id, .. } => device_id,
    }
}

/// The saved order with exactly one System default row. An empty one starts from the older
/// single choice.
pub fn order(settings: &ClientSettings) -> Vec<VoiceMicrophone> {
    let mut order: Vec<VoiceMicrophone> = Vec::new();
    for entry in &settings.voice_microphones {
        if !order.iter().any(|known| key(known) == key(entry)) {
            order.push(entry.clone());
        }
    }
    let legacy = &settings.voice_microphone;
    if order.is_empty() && !legacy.is_empty() {
        order.push(VoiceMicrophone::Device { device_id: legacy.clone(), label: String::new() });
    }
    if !order.iter().any(|entry| key(entry) == "default") {
        order.push(VoiceMicrophone::Default);
    }
    order
}

/// Adds devices seen for the first time right below System default and refreshes names.
pub fn remember(order: &mut Vec<VoiceMicrophone>, devices: &[Microphone]) {
    let mut at = order.iter().position(|entry| key(entry) == "default").map_or(0, |at| at + 1);
    for device in devices {
        let entry =
            VoiceMicrophone::Device { device_id: device.id.clone(), label: device.label.clone() };
        if let Some(known) = order.iter_mut().find(|known| key(known) == device.id) {
            *known = entry;
        } else {
            order.insert(at, entry);
            at += 1;
        }
    }
}

/// The first one connected right now. System default always is.
pub fn preferred<'a>(
    order: &'a [VoiceMicrophone],
    devices: &[Microphone],
) -> Option<&'a VoiceMicrophone> {
    order.iter().find(|entry| key(entry) == "default" || devices.iter().any(|d| d.id == key(entry)))
}

pub enum Event {
    /// The microphone is open and sound is arriving.
    Started,
    Level(f32),
    Failed(String),
    /// Everything recorded, 16 kHz mono, after [`Recording::finish`].
    Finished(Vec<f32>),
}

pub(crate) enum Input {
    Sound(Vec<f32>),
    Lost(String),
    Finish,
    Discard,
}

/// Dropping it closes the microphone and discards the sound.
pub struct Recording {
    input: Sender<Input>,
}

impl Recording {
    /// Closes the microphone and sends [`Event::Finished`].
    pub fn finish(self) {
        _ = self.input.send(Input::Finish);
    }

    /// A recording fed by hand, for tests: no device is involved.
    #[cfg(test)]
    pub(crate) fn from_sound(
        rate: u32,
        live: Option<Sender<Vec<f32>>>,
        on: impl Fn(Event) + Send + 'static,
    ) -> (Self, Sender<Input>) {
        let (input, sound) = channel();
        std::thread::spawn(move || pump(&sound, rate, live.as_ref(), &on));
        (Self { input: input.clone() }, input)
    }
}

/// The open device holds a sender of its own, so the channel alone never says nobody listens.
impl Drop for Recording {
    fn drop(&mut self) {
        _ = self.input.send(Input::Discard);
    }
}

/// Opens the microphone. `live` also gets the sound as it arrives, a tenth of a second at a time.
pub fn record(
    order: Vec<VoiceMicrophone>,
    live: Option<Sender<Vec<f32>>>,
    on: impl Fn(Event) + Send + 'static,
) -> Recording {
    let (input, sound) = channel();
    let device_input = input.clone();
    // The device's stream cannot leave the thread that opened it on every system.
    std::thread::spawn(move || match open(&order, device_input) {
        Ok((stream, rate)) => {
            pump(&sound, rate, live.as_ref(), &on);
            drop(stream);
        }
        Err(why) => on(Event::Failed(why)),
    });
    Recording { input }
}

const TENTH: usize = 1_600;

fn pump(sound: &Receiver<Input>, rate: u32, live: Option<&Sender<Vec<f32>>>, on: &dyn Fn(Event)) {
    let mut resampler = Resampler::new(rate);
    let mut meter = Meter::new(rate);
    let mut recorded: Vec<f32> = Vec::new();
    let mut sent = 0;
    let mut started = false;
    let stream = |recorded: &[f32], sent: &mut usize, least: usize| {
        if let Some(live) = live
            && recorded.len() >= *sent + least
        {
            _ = live.send(recorded[*sent..].to_vec());
            *sent = recorded.len();
        }
    };
    loop {
        // A device that opens but never delivers would otherwise look like a silent room.
        let next = if started {
            sound.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            sound.recv_timeout(Duration::from_secs(10))
        };
        match next {
            Ok(Input::Sound(samples)) => {
                if !started {
                    started = true;
                    on(Event::Started);
                }
                meter.push(&samples, |level| on(Event::Level(level)));
                resampler.push(&samples, &mut recorded);
                stream(&recorded, &mut sent, TENTH);
            }
            Ok(Input::Finish) => {
                resampler.finish(&mut recorded);
                stream(&recorded, &mut sent, 1);
                return on(Event::Finished(recorded));
            }
            Ok(Input::Lost(why)) => return on(Event::Failed(why)),
            Err(RecvTimeoutError::Timeout) => {
                return on(Event::Failed("Could not start voice recording.".into()));
            }
            Ok(Input::Discard) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn reason(why: &cpal::Error) -> String {
    match why.kind() {
        ErrorKind::PermissionDenied => "Microphone access is required for voice input. Allow access in your browser or system settings and try again.",
        ErrorKind::DeviceNotAvailable => "No microphone found.",
        _ => "Could not start voice recording.",
    }
    .into()
}

fn open(order: &[VoiceMicrophone], input: Sender<Input>) -> Result<(cpal::Stream, u32), String> {
    let host = cpal::default_host();
    let named = order.iter().map_while(|entry| match entry {
        VoiceMicrophone::Default => None,
        VoiceMicrophone::Device { device_id, .. } => Some(device_id),
    });
    let named = named
        .filter_map(|id| host.device_by_id(&cpal::DeviceId::from_str(id).ok()?))
        .find_map(|device| listen(&device, input.clone()).ok());
    if let Some(opened) = named {
        return Ok(opened);
    }
    let device = host.default_input_device().ok_or("No microphone found.")?;
    listen(&device, input).map_err(|why| reason(&why))
}

fn listen(device: &cpal::Device, input: Sender<Input>) -> Result<(cpal::Stream, u32), cpal::Error> {
    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config = supported.config();
    let stream = match format {
        SampleFormat::I8 => build::<i8>(device, config, input),
        SampleFormat::I16 => build::<i16>(device, config, input),
        SampleFormat::I32 => build::<i32>(device, config, input),
        SampleFormat::U8 => build::<u8>(device, config, input),
        SampleFormat::U16 => build::<u16>(device, config, input),
        SampleFormat::F64 => build::<f64>(device, config, input),
        _ => build::<f32>(device, config, input),
    }?;
    stream.play()?;
    Ok((stream, config.sample_rate))
}

fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    input: Sender<Input>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample,
    f32: cpal::FromSample<T>,
{
    let channels = usize::from(config.channels.max(1));
    let lost = input.clone();
    device.build_input_stream(
        config,
        move |samples: &[T], _: &cpal::InputCallbackInfo| {
            let mono = samples.chunks_exact(channels).map(|frame| {
                frame.iter().map(|sample| f32::from_sample(*sample)).sum::<f32>() / channels as f32
            });
            _ = input.send(Input::Sound(mono.collect()));
        },
        move |why| {
            let message = match why.kind() {
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
                    "The microphone disconnected."
                }
                ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun => return,
                _ => "Microphone processing failed.",
            };
            _ = lost.send(Input::Lost(message.into()));
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str, label: &str) -> VoiceMicrophone {
        VoiceMicrophone::Device { device_id: id.into(), label: label.into() }
    }

    fn microphone(id: &str) -> Microphone {
        Microphone { id: id.into(), label: id.to_uppercase() }
    }

    #[test]
    fn keeps_one_default_and_adds_new_devices_below_it() {
        let mut settings = ClientSettings::default();
        assert_eq!(order(&settings), [VoiceMicrophone::Default]);
        settings.voice_microphone = "usb".into();
        assert_eq!(order(&settings), [device("usb", ""), VoiceMicrophone::Default]);
        settings.voice_microphones =
            vec![device("usb", "Old"), VoiceMicrophone::Default, device("usb", "Twice")];
        let mut saved = order(&settings);
        remember(&mut saved, &[microphone("usb"), microphone("head")]);
        assert_eq!(saved, [device("usb", "USB"), VoiceMicrophone::Default, device("head", "HEAD")]);
        assert_eq!(preferred(&saved, &[microphone("usb")]), Some(&saved[0]));
        assert_eq!(preferred(&saved, &[microphone("head")]), Some(&VoiceMicrophone::Default));
    }

    #[test]
    fn records_streams_and_hands_everything_over() {
        let (events, heard) = channel();
        let (live, streamed) = channel();
        let (recording, sound) = Recording::from_sound(48_000, Some(live), move |event| {
            _ = events.send(event);
        });
        for _ in 0..100 {
            sound.send(Input::Sound(vec![0.25; 480])).unwrap();
        }
        recording.finish();
        let mut levels = 0;
        let mut started = false;
        let finished = loop {
            match heard.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Started => started = true,
                Event::Level(_) => levels += 1,
                Event::Finished(samples) => break samples,
                Event::Failed(why) => panic!("{why}"),
            }
        };
        assert!(started);
        assert_eq!(levels, 20);
        assert!((finished.len() as i64 - 16_021).abs() <= 1, "{}", finished.len());
        assert_eq!(streamed.iter().flatten().collect::<Vec<_>>(), finished);
    }

    #[test]
    fn dropping_ends_it_while_the_device_still_sends() {
        let (events, heard) = channel();
        let (recording, device) = Recording::from_sound(48_000, None, move |event| {
            _ = events.send(event);
        });
        device.send(Input::Sound(vec![0.25; 480])).unwrap();
        assert!(matches!(heard.recv_timeout(Duration::from_secs(5)), Ok(Event::Started)));
        drop(recording);
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(5)).err(),
            Some(RecvTimeoutError::Disconnected)
        );
    }
}
