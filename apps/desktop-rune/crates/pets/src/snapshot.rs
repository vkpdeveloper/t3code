//! What the app tells the pet's window, and what the window asks of the app.

use serde::{Deserialize, Serialize};
use t3_store::{Id, Timestamp};

use crate::sheets::Art;
use crate::speech::CallPhase;

/// Everything the pet shows. The window is only told when this changes.
#[derive(Clone, PartialEq)]
pub struct Snapshot {
    /// The bot, as `desktopPetKey` names it.
    pub key: String,
    pub name: String,
    pub art: Art,
    /// The state to draw.
    pub state: String,
    /// What the bot does, without what plays over it.
    pub status: String,
    /// A reaction, a win or a small motion plays now.
    pub flourish: bool,
    pub celebrating: bool,
    pub unread: usize,
    pub chat: Chat,
    /// The bot it talks to, whose pet comes over.
    pub visitor: Option<Visitor>,
    pub scale: f32,
    pub voice: Voice,
    /// What the person last said to it.
    pub transcript: Option<String>,
    pub error: Option<String>,
    /// Most important first.
    pub bubbles: Vec<Bubble>,
    pub relay: Option<Relay>,
    pub call: Option<Call>,
    /// The bots to switch to: key and label.
    pub bots: Vec<(String, String)>,
    pub language: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chat {
    /// Its last message, or the question it waits on.
    pub text: Option<String>,
    pub card: Option<Card>,
}

/// Something the bot prepared and asks to do.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: Id,
    pub title: String,
    pub detail: Option<String>,
}

#[derive(Clone, PartialEq)]
pub struct Visitor {
    pub id: String,
    pub name: String,
    pub art: Art,
    /// It came to ask, rather than to be asked.
    pub asks: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Voice {
    #[default]
    Idle,
    Listening,
    Transcribing,
    Sending,
}

#[derive(Clone, PartialEq)]
pub struct Bubble {
    pub id: String,
    pub text: String,
    pub kind: Kind,
    /// The bot it comes from, drawn in the corner.
    pub from: Option<Art>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Something the pet says for itself.
    Note,
    /// Other bots need the person. A click opens the first.
    Relay(String),
    /// Something the bot said. `answers` when the person asked for it through the pet.
    Message { answers: bool, read: bool },
    /// The morning brief stays until it is dismissed.
    Brief,
}

impl Kind {
    pub fn is_message(&self) -> bool {
        matches!(self, Self::Message { .. } | Self::Brief)
    }
}

/// Other bots with something for the person.
#[derive(Clone, PartialEq)]
pub struct Relay {
    pub count: usize,
    /// They wait on the person, rather than only having news.
    pub needs: bool,
    pub open: String,
    pub art: Art,
}

#[derive(Clone, PartialEq)]
pub struct Call {
    pub id: String,
    pub phase: CallPhase,
    pub art: Option<Art>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Hide,
    Quit,
    /// Shows another bot's pet.
    Switch(String),
    Scale(f32),
    /// Opens a bot's chat in the app.
    Open(String),
    Reply {
        to: String,
        text: String,
    },
    AnswerCard {
        of: String,
        card: Id,
        approve: bool,
    },
    DismissCall(String),
    BriefSeen,
    /// Starts recording what the person says.
    Talk,
    /// Sends it.
    StopTalking,
    CancelTalking,
    /// The person left the pet here: on which display, and the middle of its feet from the
    /// display's top left.
    Moved(Place),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub display: Option<String>,
    pub x: f32,
    pub y: f32,
}

/// When the person last wrote or spoke to the pet, to know its next reply answers them.
#[derive(Clone, Debug, PartialEq)]
pub struct Asked {
    pub key: String,
    /// The reply that was already there.
    pub after: Option<Timestamp>,
    pub at: Timestamp,
}
