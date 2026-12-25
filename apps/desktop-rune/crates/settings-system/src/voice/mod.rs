//! Voice input: hold one recording for one draft, transcribe it where the person chose, and put
//! the words where the caret was.
//!
//! ```ignore
//! if voice::available(app, &owner) { .. }            // show the microphone
//! voice::start(app, tx, voice::Target { .. });       // open it
//! match voice::phase(app, &owner) { .. }             // draw the state
//! voice::meter(app, 24)                              // the moving bars
//! voice::stop(app);                                  // transcribe and insert
//! ```

pub mod consent;
mod insert;
pub mod languages;
pub mod microphone;
mod resampler;
mod session;
pub(crate) mod setup;
pub mod speech;
mod stream;

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use rune::{El, Tx, el, row};
use t3_core::{App, EnvironmentId, intent};
use t3_prefs::client::VoiceShortcutMode;
use t3_prefs::{client, server, t};

use crate::http;
use consent::Destination;
pub use insert::Draft;
use microphone::Recording;
pub(crate) use session::remember_status;
pub use session::{cancel, skip_cleanup, start, stop, submit_after, submit_pending};
use session::{destination_changed, end};
pub use stream::Preview;

type Commit = Rc<dyn Fn(&mut App, &mut Tx, String, Range<usize>)>;
type Attach = Rc<dyn Fn(&mut App, &mut Tx, Vec<u8>)>;
type Submit = Rc<dyn Fn(&mut App, &mut Tx)>;

type ReadDraft = Rc<dyn Fn(&App) -> Option<Draft>>;

/// The draft a recording belongs to, whichever thread is on screen when it ends.
#[derive(Clone)]
pub struct Target {
    /// Names the draft, for example the thread id. Calls about a recording pass it back.
    pub owner: String,
    pub environment: EnvironmentId,
    pub project: Option<String>,
    pub project_name: Option<String>,
    /// `None` once the draft is gone. Selections are in bytes.
    pub read_draft: ReadDraft,
    /// Gets the draft's whole new text and selection.
    pub commit_draft: Commit,
    /// Set when the chosen model takes audio. Gets a WAV file, if the person turned raw audio on.
    pub attach: Option<Attach>,
    /// Whether the transcript may be tidied up when that is turned on.
    pub cleanup: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    /// The microphone is opening.
    Preparing,
    Recording,
    Transcribing,
    /// The transcript is being tidied up. [`skip_cleanup`] inserts it as it is.
    PostProcessing,
    /// See [`error`]. Starting again retries a recording that could not be transcribed.
    Error,
}

struct Session {
    id: u64,
    target: Target,
    destination: Option<Destination>,
    phase: Phase,
    error: String,
    options: speech::Options,
    /// The draft when recording began.
    captured: Draft,
    recording: Option<Recording>,
    live: Option<stream::Live>,
    /// Set once a live transcript has failed, or is not used.
    upload: bool,
    preview: Preview,
    samples: Vec<f32>,
    transcript: String,
    started_at: Option<i64>,
    submit: Option<Submit>,
}

impl Session {
    fn raw(&self) -> bool {
        self.destination.is_none()
    }

    fn busy(&self) -> bool {
        !matches!(self.phase, Phase::Idle | Phase::Error)
    }
}

const LEVELS: usize = 512;

#[derive(Default)]
pub(crate) struct Voice {
    session: Option<Session>,
    next: u64,
    /// Newest last.
    levels: VecDeque<f32>,
    status: HashMap<EnvironmentId, speech::SpeechStatus>,
    setup: setup::Setup,
    pub(crate) microphones: Microphones,
}

/// Connected microphones, as last listed.
#[derive(Default)]
pub(crate) struct Microphones {
    pub found: Vec<microphone::Microphone>,
    pub loading: bool,
}

pub(crate) fn refresh_microphones(app: &mut App) {
    let Some(handle) = app.handle.clone() else {
        return;
    };
    app.get_mut::<Voice>().microphones.loading = true;
    std::thread::spawn(move || {
        let found = microphone::connected();
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let before = &client::settings(app).voice_microphones;
            let mut order = microphone::order(client::settings(app));
            microphone::remember(&mut order, &found);
            // Without devices to remember there is nothing worth saving.
            if !found.is_empty() && order != *before {
                client::update(app, tx, |settings| settings.voice_microphones = order);
            }
            app.get_mut::<Voice>().microphones = Microphones { found, loading: false };
        });
    });
}

pub(crate) fn register(app: &mut App) {
    app.insert(Voice::default());
    app.fill(t3_core::Slot::Overlay("voice-setup"), setup::view);
    app.on::<intent::Disconnected>(|app, _, gone| {
        app.get_mut::<Voice>().status.remove(&gone.0);
        let lost = app.get::<Voice>().session.as_ref().is_some_and(|session| {
            let to = session.destination.as_ref();
            session.busy() && to.is_some_and(|to| *to.environment() == *gone.0)
        });
        if lost {
            end(app);
        }
    });
}

fn session<'a>(app: &'a App, owner: &str) -> Option<&'a Session> {
    app.try_get::<Voice>()?.session.as_ref().filter(|session| session.target.owner == owner)
}

pub fn phase(app: &App, owner: &str) -> Phase {
    session(app, owner).map(|session| session.phase).unwrap_or_default()
}

/// True from the first press until the words are in the draft, so Send should wait.
pub fn busy(app: &App, owner: &str) -> bool {
    session(app, owner).is_some_and(Session::busy)
}

/// Whether this draft can offer a microphone now. False while another draft is recording.
pub fn available(app: &App, owner: &str) -> bool {
    let Some(voice) = app.try_get::<Voice>() else { return false };
    let elsewhere = voice
        .session
        .as_ref()
        .is_some_and(|session| session.busy() && session.target.owner != owner);
    if elsewhere {
        return false;
    }
    match consent::choice(app) {
        None => true,
        Some(None) => consent::raw_audio(app) == Some(true),
        Some(Some(to)) => {
            let environment = to.environment();
            let capability = match to {
                Destination::Environment { .. } => "voiceTranscription",
                Destination::Cloud { .. } => "cloudVoiceTranscription",
            };
            let status = app.get::<Voice>().status.get(environment);
            app.environments.contains_key(environment)
                && server::capability(app, environment, capability)
                && (to.provider().is_some() || status.is_none_or(|status| status.supported))
        }
    }
}

/// Why the last recording failed.
pub fn error<'a>(app: &'a App, owner: &str) -> Option<&'a str> {
    let session = session(app, owner)?;
    (session.phase == Phase::Error).then_some(session.error.as_str())
}

/// Whether [`start`] sends the failed recording again instead of making another.
pub fn retries(app: &App, owner: &str) -> bool {
    session(app, owner).is_some_and(|session| {
        session.phase == Phase::Error && !session.raw() && !session.samples.is_empty()
    })
}

/// Live text while recording, when the model streams.
pub fn preview<'a>(app: &'a App, owner: &str) -> Option<&'a Preview> {
    let preview = &session(app, owner)?.preview;
    (*preview != Preview::default()).then_some(preview)
}

/// Unix milliseconds, once sound is arriving.
pub fn recording_started_at(app: &App, owner: &str) -> Option<i64> {
    let session = session(app, owner)?;
    session.started_at.filter(|_| session.phase == Phase::Recording)
}

/// Where the sound goes, for a tooltip. `None` when it stays off or is attached to the message.
pub fn destination_label(app: &App) -> Option<String> {
    let destination = consent::choice(app)??;
    let machine = app.environments.get(destination.environment())?.label.clone();
    Some(match destination.provider() {
        Some(provider) => {
            let provider = cloud_label(provider);
            t(
                app,
                "{provider} via {environment}",
                &[("provider", provider.into()), ("environment", machine.into())],
            )
        }
        None => machine,
    })
}

pub fn cloud_label(provider: &str) -> &'static str {
    match provider {
        "xai" => "Grok Voice Transcribe",
        provider => http::provider_name(provider),
    }
}

/// How far along a first model download is, 0 to 1.
pub fn setup_progress(app: &App) -> Option<f32> {
    app.get::<Voice>().setup.progress()
}

/// Loudness from 0 to 1, newest last, about twenty a second.
pub fn levels(app: &App) -> impl DoubleEndedIterator<Item = f32> + ExactSizeIterator {
    app.get::<Voice>().levels.iter().copied()
}

/// The moving bars. Redraws only when the microphone reports a new level.
pub fn meter(app: &App, bars: usize) -> El {
    let levels = &app.get::<Voice>().levels;
    let color = app.colors.text;
    let bar = |index: usize| {
        let level = (levels.len() + index).checked_sub(bars).map_or(0.0, |at| levels[at]);
        let height = 16.0 * (0.2 + 0.8 * level);
        el().w(2.0).h(height).radius(1.0).fill(color.alpha(0.3 + level * 0.55))
    };
    row().h(16.0).gap(2.0).center_y().children((0..bars).map(bar))
}

/// For a shortcut held down: whether letting go after `held` should [`stop`].
pub fn stops_on_release(app: &App, held: Duration) -> bool {
    match client::settings(app).voice_shortcut_mode {
        VoiceShortcutMode::Hold => true,
        VoiceShortcutMode::Auto => held >= Duration::from_millis(300),
        VoiceShortcutMode::Toggle => false,
    }
}
