//! Requests one feature makes of another without depending on it. Send with [`crate::App::emit`].

use std::sync::Arc;

use crate::{EnvironmentId, Route, ThreadRef};

/// Always change pages through this, so history and focus follow.
///
/// A route that [`Route::is_modal`] opens over the page, which stays as it was. That is told with
/// [`ModalChanged`] instead of this.
pub struct Navigate(pub Route);

/// Another page is open over the main one, or none is any more.
pub struct ModalChanged(pub Option<Route>);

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
    WorkflowRun {
        environment: EnvironmentId,
        run: Arc<str>,
    },
    PullRequest {
        environment: EnvironmentId,
        url: String,
    },
    Issue {
        environment: EnvironmentId,
        url: String,
    },
}

/// Shows a picture that has already loaded over the whole window.
pub struct OpenPicture {
    pub thread: Option<ThreadRef>,
    pub name: String,
    pub from: PictureSource,
    pub image: rune::image::Image,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PictureSource {
    /// A web address or a `data:` one.
    Direct(String),
    /// A file on the thread's machine. `relative` ones were written against the workspace.
    Host { path: String, relative: bool },
}

impl PictureSource {
    /// What to call it when nothing else says. Empty for a `data:` address.
    pub fn file_name(&self) -> String {
        let place = match self {
            Self::Direct(url) if url.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("data:")) => {
                return String::new();
            }
            Self::Direct(url) => url.split(['?', '#']).next().unwrap_or(url),
            Self::Host { path, .. } => path,
        };
        place.rsplit(['/', '\\']).next().unwrap_or(place).to_owned()
    }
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
