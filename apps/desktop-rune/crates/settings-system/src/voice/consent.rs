//! Where dictated sound may go. Nothing leaves the microphone until the person picks this.

use serde::{Deserialize, Serialize};
use t3_core::App;
use t3_prefs::{server, ui_state};

const AUDIO: &str = "t3code:voice-audio-grant:v1";
const CLEANUP: &str = "t3code:voice-cleanup-grant:v1";
const RAW_AUDIO: &str = "t3code:voice-raw-audio:v1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Destination {
    Environment {
        environment_id: String,
    },
    Cloud {
        environment_id: String,
        provider: String,
        /// Only OpenRouter has a choice.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
}

impl Destination {
    pub fn environment(&self) -> &str {
        match self {
            Self::Environment { environment_id } | Self::Cloud { environment_id, .. } => {
                environment_id
            }
        }
    }

    pub fn provider(&self) -> Option<&str> {
        match self {
            Self::Environment { .. } => None,
            Self::Cloud { provider, .. } => Some(provider),
        }
    }
}

/// `None` until the person has chosen; `Some(None)` is off.
pub fn choice(app: &App) -> Option<Option<Destination>> {
    let saved: Option<serde_json::Value> = ui_state::get(app, AUDIO);
    let saved = saved.filter(|saved| !saved.is_null())?;
    Some(Destination::deserialize(&saved["destination"]).ok())
}

/// Ends a recording that was meant for the previous destination.
pub fn choose(app: &mut App, destination: Option<Destination>) {
    let saved = match destination {
        Some(destination) => serde_json::json!({ "destination": destination }),
        None => "off".into(),
    };
    ui_state::set(app, AUDIO, &saved);
    super::destination_changed(app);
}

/// Whether finished transcripts are tidied up by a language model on the draft's server.
pub fn cleanup(app: &App) -> bool {
    ui_state::get(app, CLEANUP).unwrap_or(false)
}

pub fn set_cleanup(app: &mut App, on: bool) {
    ui_state::set(app, CLEANUP, &on);
}

/// Whether recordings are attached instead of transcribed when the model takes audio. `None`
/// until the person has been told about it.
pub fn raw_audio(app: &App) -> Option<bool> {
    ui_state::get(app, RAW_AUDIO)
}

pub fn set_raw_audio(app: &mut App, on: bool) {
    ui_state::set(app, RAW_AUDIO, &on);
}

/// The server on this computer, when it can transcribe. Sound sent there stays here, so the
/// first press of the microphone is consent enough.
pub fn local_default(app: &App) -> Option<Destination> {
    let id = server::primary_environment(app)?;
    let base = &app.environments.get(&id)?.http_base;
    let host = base.split("://").nth(1)?.split(['/', '?']).next()?;
    let local = ["127.0.0.1", "localhost", "[::1]"].iter().any(|name| {
        host.strip_prefix(name).is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
    });
    let transcribes = server::capability(app, &id, "voiceTranscription");
    (local && transcribes).then(|| Destination::Environment { environment_id: id.to_string() })
}
