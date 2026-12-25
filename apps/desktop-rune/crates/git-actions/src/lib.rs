//! Commit, push and pull request actions.
//!
//! [`control`] is the whole feature for a header. A card that shows the same checkout can read
//! [`status`], which is live while a control for it is on screen.

mod commit;
mod confirm;
mod hosts;
mod logic;
mod progress;
mod publish;
mod publish_view;
mod repos;
mod run;
mod status;
mod view;
mod words;

use std::sync::Arc;

use rune::{Cx, El, Tx, el};
use t3_core::{App, Slot, ThreadRef};
use t3_prefs::server;
use t3_store::Store;

pub use repos::Checkout;
pub use status::{ChangedFile, Local, Provider, PullRequest, Remote, Status, WorkingTree};

pub fn register(app: &mut App) {
    repos::register(app);
    app.fill(Slot::Overlay("git-actions"), |app, _| {
        commit::draw(app);
        confirm::draw(app);
        publish_view::draw(app);
        el().absolute(0.0, 0.0).size(0.0, 0.0)
    });
}

/// The header button and its menu. Empty where there is nothing to act on: no folder, a scratch
/// project, or a new thread whose checkout is clean.
pub fn control(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    match checkout(app, thread) {
        Some(checkout) => {
            view::control(app, cx, repos::Target { checkout, thread: thread.clone() })
        }
        None => el(),
    }
}

/// The folder a thread works in: its worktree, or else its project's. None for scratch projects,
/// which have no history worth keeping.
pub fn checkout(app: &App, thread: &ThreadRef) -> Option<Checkout> {
    let store = app.get::<Store>();
    let found = store.thread(thread)?;
    let project = store.project(&thread.environment, &found.project_id);
    let root = project.map(|project| project.workspace_root.as_str());
    let scratch = server::config(app, &thread.environment)
        .and_then(|config| config.get("scratchWorkspaceRoot")?.as_str());
    let plain = |path: &str| path.trim_end_matches(['/', '\\']).to_owned();
    if scratch.is_some() && scratch.map(plain) == root.map(plain) {
        return None;
    }
    let cwd = found.worktree_path.as_deref().or(root).filter(|cwd| !cwd.is_empty())?;
    Some(Checkout { environment: thread.environment.clone(), cwd: cwd.into() })
}

/// What the server last said about a checkout.
pub fn status(app: &App, checkout: &Checkout) -> Option<Arc<Status>> {
    repos::status_of(app, checkout)
}

/// Hands over server answers without a server, for examples.
#[doc(hidden)]
pub mod feed {
    use serde_json::Value;
    use t3_core::App;

    use crate::Checkout;
    use crate::repos::Git;
    use crate::status::Status;

    /// One event of the status stream, for the button and an open commit dialog alike.
    pub fn status(app: &mut App, checkout: &Checkout, event: Value) {
        let git = app.get_mut::<Git>();
        let repo = git.repo(checkout);
        repo.status = Status::after(repo.status.as_deref(), event).map(std::sync::Arc::new);
        if let (Some(commit), Some(status)) = (&mut git.commit, git.repos[checkout].status.clone())
        {
            commit.news((*status).clone());
        }
    }

    /// The answer about hosts, for an open publish dialog.
    pub fn hosts(app: &mut App, answer: Value) {
        crate::publish::found(app, Ok(answer));
    }
}

/// Opens the commit dialog for a thread's checkout.
pub fn open_commit(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if let Some(checkout) = checkout(app, thread) {
        commit::show(app, tx, repos::Target { checkout, thread: thread.clone() });
    }
}
