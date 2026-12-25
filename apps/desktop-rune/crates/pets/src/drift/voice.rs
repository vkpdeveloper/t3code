//! Drift's microphone, open only while Drift is on, and its speech turned into text the way the
//! person's Voice settings say.

use std::cell::Cell;
use std::sync::mpsc::channel;
use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{client, server};
use t3_settings_system::voice::consent::{self, Destination};
use t3_settings_system::voice::microphone::{self, Event, Recording};
use t3_settings_system::voice::speech;

use super::segmenter::Segmenter;
use super::{Drift, heard, microphone_lost};

/// Changes of the microphone's level too small to see.
const LEVEL_STEP: f32 = 0.02;

/// Opens the microphone for a session.
pub fn open(app: &App, session: u64) -> Option<Recording> {
    let handle = app.handle.clone()?;
    let (sound, listen) = channel::<Vec<f32>>();
    let segments = handle.clone();
    std::thread::spawn(move || {
        let mut segmenter = Segmenter::default();
        for samples in listen {
            for segment in segmenter.push(&samples) {
                segments.update(move |app: &mut App, tx| heard(app, tx, session, segment));
            }
        }
    });
    let shown = Cell::new(0.0_f32);
    let order = microphone::order(client::settings(app));
    Some(microphone::record(order, Some(sound), move |event| match event {
        Event::Level(level) if (level - shown.get()).abs() >= LEVEL_STEP => {
            shown.set(level);
            handle.update(move |app: &mut App, tx| {
                tx.live_only();
                let drift = app.get_mut::<Drift>();
                if drift.session(session).is_some() {
                    drift.windows.level(level);
                }
            });
        }
        Event::Failed(why) => {
            handle.update(move |app: &mut App, tx| microphone_lost(app, tx, session, why));
        }
        Event::Level(_) | Event::Started | Event::Finished(_) => {}
    }))
}

#[derive(Clone)]
pub struct Transcriber {
    destination: Destination,
    pub options: speech::Options,
    /// OpenAI hears it through the session Drift's own server keeps open.
    realtime: bool,
}

type Answer = Box<dyn FnOnce(&mut App, &mut Tx, String) + Send>;

impl Transcriber {
    /// `None` until the person set up voice input, or while its server is away.
    pub fn new(app: &App, home: &EnvironmentId) -> Option<Self> {
        let destination = consent::choice(app).unwrap_or_else(|| consent::local_default(app))?;
        app.environments.get(destination.environment())?;
        let realtime =
            destination.provider() == Some("openai") && destination.environment() == &**home;
        let options = speech::Options::new(client::settings(app), &[], "", None);
        Some(Self { destination, options, realtime })
    }

    pub fn realtime(&self) -> bool {
        self.realtime
    }

    /// Answers with the text of one piece of speech, empty when it could not be had.
    pub fn transcribe(
        &self,
        app: &App,
        home: &EnvironmentId,
        sound: Vec<f32>,
        answer: impl FnOnce(&mut App, &mut Tx, String) + Send + 'static,
    ) {
        let read = |reply: &Value| reply["text"].as_str().unwrap_or_default().to_owned();
        if self.realtime {
            let sound = base64(&speech::pcm16(&sound));
            let payload = json!({ "pcm16Base64": sound, "options": self.options });
            app.call(home, "drift.transcribe", payload, move |app, tx, reply| {
                answer(app, tx, reply.as_ref().map(read).unwrap_or_default());
            });
            return;
        }
        let answer: Answer = Box::new(answer);
        let environment = self.destination.environment();
        let (Some(server), Some(signer), Some(handle)) = (
            app.environments.get(environment),
            t3_cloud::signer(app, environment),
            app.handle.clone(),
        ) else {
            return;
        };
        let (path, patience) = match &self.destination {
            Destination::Environment { .. } => ("transcribe".into(), 30 * 60),
            Destination::Cloud { provider, .. } => (format!("cloud/{provider}/transcribe"), 130),
        };
        let url = format!("{}/api/voice/{path}", server.http_base.trim_end_matches('/'));
        let half = server::capability(app, environment, "voicePcm16");
        let model = match &self.destination {
            Destination::Cloud { model, .. } => model.clone(),
            Destination::Environment { .. } => None,
        };
        let options = self.options.clone();
        std::thread::spawn(move || {
            let send = || -> Result<Value, ureq::Error> {
                // Sound and credentials never follow a redirect to another host.
                let agent = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(patience)))
                    .max_redirects(0)
                    .max_redirects_will_error(true)
                    .build()
                    .new_agent();
                let request = signer.sign(agent.post(url));
                let request = request.header("content-type", "application/octet-stream");
                let request = request.query_pairs(model.iter().map(|it| ("model", it.as_str())));
                request.send(speech::upload(&sound, &options, half))?.body_mut().read_json()
            };
            let text = send().as_ref().map(read).unwrap_or_default();
            handle.update(move |app: &mut App, tx| answer(app, tx, text));
        });
    }
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let byte = |at: usize| u32::from(three.get(at).copied().unwrap_or_default());
        let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
        for digit in 0..4 {
            let index = (bits >> (18 - 6 * digit)) & 63;
            text.push(if digit > three.len() { '=' } else { DIGITS[index as usize].into() });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::base64;

    #[test]
    fn base64_pads_what_is_left_over() {
        let texts = ["", "f", "fo", "foo", "foob"].map(|text| base64(text.as_bytes()));
        assert_eq!(texts, ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
