//! Requests one feature makes of another without depending on it. Send with [`crate::App::emit`].

use std::sync::Arc;

use crate::{EnvironmentId, Route, ThreadRef};

/// Always change pages through this, so history and focus follow.
pub struct Navigate(pub Route);

/// Shows something in the right panel, opening the panel if it is closed.
pub struct OpenPanel {
    pub thread: ThreadRef,
    pub panel: Panel,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    /// One turn's changes, or everything on the thread's branch.
    Diff {
        turn: Option<Arc<str>>,
        path: Option<String>,
    },
    Files,
    File {
        path: String,
        line: Option<u32>,
    },
    Browser {
        url: Option<String>,
    },
    Device,
    Terminal {
        terminal: Option<Arc<str>>,
    },
    Subagent(ThreadRef),
    PullRequest {
        environment: EnvironmentId,
        url: String,
    },
    Issue {
        environment: EnvironmentId,
        url: String,
    },
}

/// Types into a thread's composer at the cursor and focuses it.
pub struct InsertText {
    pub thread: ThreadRef,
    pub text: String,
}

/// Attaches context, such as a review comment or terminal lines, to the next message.
pub struct AddContext {
    pub thread: ThreadRef,
    pub label: String,
    pub body: String,
}

/// Uploads local files as attachments to the next message.
pub struct AttachFiles {
    pub thread: ThreadRef,
    pub paths: Vec<std::path::PathBuf>,
}

/// Opens the dialog that makes a guest link for a thread.
pub struct ShareWithGuest(pub ThreadRef);

/// Scrolls the timeline to an item and marks it briefly.
pub struct RevealItem {
    pub thread: ThreadRef,
    pub item: Arc<str>,
}

/// A server finished connecting; its client is in `App::environments`.
pub struct Connected(pub EnvironmentId);

pub struct Disconnected(pub EnvironmentId);
