//! Projects, threads and open conversations of every connected environment, kept current by the
//! servers' live streams, and the commands that change them.
//!
//! Read through [`Store`], which `app.get::<Store>()` returns:
//!
//! ```ignore
//! let store = app.get::<Store>();
//! for thread in store.threads_of(&project) { .. }          // sidebar rows
//! let status = store.status(&thread_ref);                  // what a row says
//! open_thread(app, &thread_ref);                           // start following a conversation
//! if let Some(detail) = app.get::<Store>().detail(&thread_ref) {
//!     for item in detail.items() { .. }                    // rebuild when item.revision changes
//! }
//! rename(app, tx, &thread_ref, "New name", quiet);         // shown at once, undone on failure
//! ```
//!
//! Every record has a `revision` that is unique across the store and changes with the record, so
//! it can key a `rune::memo`. After each change the store emits [`ShellChanged`] or
//! [`DetailChanged`], for features that act on news rather than draw it.

mod commands;
mod detail;
pub mod fixtures;
mod lanes;
mod live;
mod model;
mod saved_secret;
mod shell;
mod status;
mod wire;

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::Tx;
use t3_core::intent::{Connected, Disconnected};
use t3_core::{App, EnvironmentId, RpcError, ThreadRef};

pub use commands::*;
pub use detail::{
    DetailState, PendingQuestion, PendingRequestItem, Related, RelatedKind, Row, ThreadDetail,
    Visibility,
};
pub use live::{
    close_thread, forget_environment, load_archived, load_item, load_older, open_thread,
};
pub use model::*;
pub use saved_secret::{SavedSecret, is_secret_name, saved_secret_text, saved_secrets};
pub use shell::{Shell, is_background_work_refusal};
pub use status::{ChildRequest, ThreadStatus};
pub use wire::{Id, Timestamp, new_id};

/// An environment's projects or threads changed.
pub struct ShellChanged(pub EnvironmentId);

/// An open thread changed.
pub struct DetailChanged(pub ThreadRef);

/// What a command calls when it ends. Pass [`quiet`] when nobody waits for it.
pub trait Done: FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static {}

impl<F: FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static> Done for F {}

/// Ignores how a command ended. What it changed on screen is undone all the same if it failed.
pub fn quiet(_: &mut App, _: &mut Tx, _: Result<(), RpcError>) {}

/// Every environment's data. Changed only through this crate's functions.
#[derive(Default)]
pub struct Store {
    environments: BTreeMap<EnvironmentId, Shell>,
    details: HashMap<ThreadRef, live::Open>,
    /// Messages on their way, shown until the thread has them.
    sending: HashMap<ThreadRef, Vec<SendingMessage>>,
    streams: HashMap<EnvironmentId, live::Stream>,
    lanes: lanes::Lanes,
}

/// Adds the store and follows every environment that connects.
pub fn register(app: &mut App) {
    app.insert(Store::default());
    app.on::<Connected>(|app, tx, Connected(environment)| {
        live::connected(app, environment);
        lanes::connected(app, tx, environment);
    });
    app.on::<Disconnected>(|app, tx, Disconnected(environment)| {
        live::disconnected(app, environment);
        app.emit(tx, ShellChanged(environment.clone()));
    });
}

pub(crate) fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Store {
    pub fn shell(&self, environment: &str) -> Option<&Shell> {
        self.environments.get(environment)
    }

    /// Every environment heard from since the app started, by id.
    pub fn shells(&self) -> impl Iterator<Item = (&EnvironmentId, &Shell)> {
        self.environments.iter()
    }

    pub fn project(&self, environment: &str, project: &str) -> Option<&Arc<Project>> {
        self.shell(environment)?.project(project)
    }

    /// Projects of every environment that are not archived.
    pub fn projects(&self) -> impl Iterator<Item = (&EnvironmentId, &Arc<Project>)> {
        let open = |(_, project): &(_, &Arc<Project>)| project.archived_at.is_none();
        self.shells()
            .flat_map(|(id, shell)| shell.projects().map(move |project| (id, project)))
            .filter(open)
    }

    /// A thread's row, open or not, with changes on their way to the server already in it.
    pub fn thread(&self, thread: &ThreadRef) -> Option<&Arc<Thread>> {
        self.shell(&thread.environment)?.thread(&thread.thread)
    }

    /// Threads of every environment that belong in a list: not archived, and not a subagent, side
    /// chat or workflow step.
    pub fn threads(&self) -> impl Iterator<Item = (&EnvironmentId, &Arc<Thread>)> {
        self.shells()
            .flat_map(|(id, shell)| shell.threads().map(move |thread| (id, thread)))
            .filter(|(_, thread)| thread.is_listed() && !thread.is_archived())
    }

    /// The listed threads of one project, latest activity first.
    pub fn threads_of(&self, environment: &str, project: &str) -> Vec<&Arc<Thread>> {
        let mine = |thread: &&Arc<Thread>| {
            &*thread.project_id == project && thread.is_listed() && !thread.is_archived()
        };
        let shell = self.shell(environment);
        let mut threads: Vec<_> = shell.into_iter().flat_map(Shell::threads).filter(mine).collect();
        threads.sort_by(|a, b| b.active_at().cmp(&a.active_at()).then_with(|| a.id.cmp(&b.id)));
        threads
    }

    /// The subagents, forks and side chats directly under a thread, oldest first.
    pub fn children(&self, parent: &ThreadRef) -> Vec<&Arc<Thread>> {
        let mine = |thread: &&Arc<Thread>| {
            thread.lineage.parent_thread_id.as_ref() == Some(&parent.thread)
                && !thread.is_archived()
        };
        let shell = self.shell(&parent.environment);
        let mut threads: Vec<_> = shell.into_iter().flat_map(Shell::threads).filter(mine).collect();
        threads.sort_by_key(|thread| (thread.created_at, thread.id.clone()));
        threads
    }

    /// What a thread's row shows. Ready when the thread is unknown.
    pub fn status(&self, thread: &ThreadRef) -> ThreadStatus {
        let found = self.shell(&thread.environment).zip(self.thread(thread));
        found.map_or(ThreadStatus::Ready, |(shell, thread)| shell.status(thread))
    }

    /// An open thread. None unless [`open_thread`] was called for it.
    pub fn detail(&self, thread: &ThreadRef) -> Option<&ThreadDetail> {
        self.details.get(thread).filter(|open| open.is_viewed()).map(|open| &open.detail)
    }

    /// Whether opening a thread shows its conversation at once, from memory.
    pub fn is_in_memory(&self, thread: &ThreadRef) -> bool {
        self.details.get(thread).is_some_and(|open| open.detail.is_loaded())
    }

    /// Messages sent from here that the thread does not show yet, oldest first. Draw them after
    /// the timeline. One that fails leaves this list and reports to its [`send_message`] callback.
    pub fn sending(&self, thread: &ThreadRef) -> impl Iterator<Item = &SendingMessage> {
        let detail = self.detail(thread);
        let arrived = move |id: &str| detail.is_some_and(|detail| detail.message(id).is_some());
        let sending = self.sending.get(thread).into_iter().flatten();
        sending.filter(move |message| !arrived(&message.id))
    }
}

#[cfg(test)]
mod tests;
