//! What the server says about bots, from `packages/contracts/src/bot.ts` and `botPets.ts`. Only the
//! fields a desktop pet needs.

use std::collections::HashMap;

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use t3_store::{Id, Timestamp};

macro_rules! records {
    ($($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($body)* }
    )*};
}

records! {
    pub struct Bot {
        pub id: Id,
        pub name: String,
        pub pet: String,
        pub thread_id: Id,
        pub paused: bool,
        pub muted: bool,
        pub quiet_hours: Option<QuietHours>,
        pub updated_at: Timestamp,
        #[serde(deserialize_with = "known")]
        pub recent_runs: Vec<Run>,
        /// What its own chat waits on.
        pub asking: Option<Asking>,
        #[serde(deserialize_with = "known")]
        pub sessions: Vec<Session>,
        pub calling: Option<Calling>,
        /// How often the person thanked it lately.
        pub thanks: u32,
        /// "Needs your OK" cards still waiting.
        pub pending_oks: u32,
        pub last_reply: Option<LastReply>,
        pub screen_watch: Option<Value>,
    }

    pub struct QuietHours {
        pub from: String,
        pub to: String,
        pub time_zone: String,
    }

    /// A run nobody asked for in the chat, such as a routine's.
    pub struct Run {
        pub run_id: Id,
        pub trigger: String,
        /// `running`, `replied`, `answered`, `stayed_quiet` or `failed`.
        pub outcome: String,
        pub at: Timestamp,
        pub notice: Option<Notice>,
        pub failure: Option<Failure>,
    }

    pub struct Failure {
        pub by_user: bool,
    }

    pub struct Asking {
        pub at: Timestamp,
        pub notice: Notice,
    }

    pub struct Notice {
        #[serde(rename = "_tag")]
        pub tag: String,
        /// `approval`, `question` or `card`.
        pub request: String,
        pub detail: Option<String>,
        pub request_id: Option<Id>,
        pub question_id: Option<Id>,
        pub free_text: bool,
    }

    /// A thread the bot started or watches.
    pub struct Session {
        pub thread_id: Id,
        pub environment_id: Option<Id>,
        pub watching: bool,
        #[serde(default = "yes")]
        pub started_by_bot: bool,
        pub goal: Option<Value>,
    }

    /// The bot's call to another bot.
    pub struct Calling {
        pub name: String,
        pub pet: Option<String>,
        pub machine: Option<String>,
        pub since: Timestamp,
        /// `calling`, `answering` or `failed`.
        pub phase: String,
        pub reason: Option<String>,
    }

    pub struct LastReply {
        pub text: String,
        pub at: Timestamp,
        /// `pet`, `chat`, or `self` when it spoke up on its own.
        pub answers: Option<String>,
    }

    /// Laid over the bots: servers send what changes every moment apart from the rest.
    pub struct Live {
        pub bot_id: Id,
        pub calling: Option<Calling>,
        pub last_reply: Option<LastReply>,
    }

    pub struct Reaction {
        pub bot_id: Id,
        pub state_id: String,
    }

    pub struct OkCard {
        pub id: Id,
        pub title: String,
        pub detail: Option<String>,
        /// `pending`, `approved` or `declined`.
        pub status: String,
        pub answered_at: Option<Timestamp>,
    }

    pub struct PetList {
        #[serde(deserialize_with = "known")]
        pub custom: Vec<CustomPet>,
        #[serde(deserialize_with = "known")]
        pub overlays: Vec<PetOverlay>,
    }

    /// A pet the person made, with every state on its own sheet.
    pub struct CustomPet {
        pub id: String,
        pub label: String,
        pub states: Vec<String>,
        pub moods: HashMap<String, Vec<Mood>>,
        pub updated_at: String,
    }

    /// The motions a built-in pet learned, on a second sheet.
    pub struct PetOverlay {
        pub pet_id: String,
        pub states: Vec<String>,
        pub moods: HashMap<String, Vec<Mood>>,
        pub updated_at: String,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    Tired,
    Bored,
    Playful,
    Celebrating,
    Waiting,
    Happy,
}

fn yes() -> bool {
    true
}

/// Leaves out entries of a kind this build does not know, as a newer server may send.
pub fn known_in<T: DeserializeOwned>(list: Vec<Value>) -> Vec<T> {
    list.into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect()
}

fn known<'de, T: DeserializeOwned, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<Vec<T>, D::Error> {
    Ok(known_in(Option::<Vec<Value>>::deserialize(from)?.unwrap_or_default()))
}
