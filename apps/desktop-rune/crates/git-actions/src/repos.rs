//! The checkouts being watched, and what the server last said about each.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rune::{TextEdit, Tx};
use serde_json::json;
use t3_core::{App, EnvironmentId, StreamEvent, Subscription, ThreadRef, intent};

use crate::commit::Commit;
use crate::confirm::Pending;
use crate::publish::Publish;
use crate::run::Run;
use crate::status::Status;
use crate::words;

/// A folder on a server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Checkout {
    pub environment: EnvironmentId,
    pub cwd: Arc<str>,
}

/// The checkout an action runs in and the thread it runs for.
#[derive(Clone, PartialEq)]
pub(crate) struct Target {
    pub checkout: Checkout,
    pub thread: ThreadRef,
}

#[derive(Default)]
pub(crate) struct Repo {
    /// How many mounted views show it. The stream runs only while there is one.
    watchers: usize,
    stream: Option<Subscription>,
    pub status: Option<Arc<Status>>,
    pub error: Option<String>,
    pub run: Option<Run>,
}

/// This crate's state.
#[derive(Default)]
pub(crate) struct Git {
    pub repos: HashMap<Checkout, Repo>,
    pub commit: Option<Commit>,
    /// Beside [`Commit`] so its field has somewhere to write whether or not one is open.
    pub message: TextEdit,
    pub pending: Option<Pending>,
    pub publish: Publish,
}

impl Git {
    pub fn repo(&mut self, checkout: &Checkout) -> &mut Repo {
        self.repos.entry(checkout.clone()).or_default()
    }
}

/// Tells apart answers that belong to something since replaced.
pub(crate) fn ticket() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn register(app: &mut App) {
    app.insert(Git::default());
    app.on::<intent::Connected>(|app, _, intent::Connected(environment)| {
        let back = |(at, repo): (&Checkout, &Repo)| {
            (at.environment == *environment && repo.watchers > 0).then(|| at.clone())
        };
        let back: Vec<_> = app.get::<Git>().repos.iter().filter_map(back).collect();
        for checkout in back {
            follow(app, &checkout);
        }
    });
}

pub(crate) fn repo<'a>(app: &'a App, checkout: &Checkout) -> Option<&'a Repo> {
    app.get::<Git>().repos.get(checkout)
}

pub(crate) fn status_of(app: &App, checkout: &Checkout) -> Option<Arc<Status>> {
    repo(app, checkout)?.status.clone()
}

pub(crate) fn is_busy(app: &App, checkout: &Checkout) -> bool {
    repo(app, checkout).is_some_and(|repo| repo.run.is_some())
}

/// Keeps a checkout's status current until [`unwatch`]. Call once per view that shows it.
pub(crate) fn watch(app: &mut App, checkout: &Checkout) {
    let repo = app.get_mut::<Git>().repo(checkout);
    repo.watchers += 1;
    if repo.stream.is_none() {
        follow(app, checkout);
    }
}

pub(crate) fn unwatch(app: &mut App, checkout: &Checkout) {
    let repo = app.get_mut::<Git>().repo(checkout);
    repo.watchers = repo.watchers.saturating_sub(1);
    if repo.watchers == 0 {
        repo.stream = None;
    }
}

fn follow(app: &mut App, checkout: &Checkout) {
    let at = checkout.clone();
    let payload = json!({ "cwd": checkout.cwd, "omitWorkingTreeFiles": true });
    let stream = app.subscribe(
        &checkout.environment,
        "subscribeVcsStatus",
        payload,
        move |app, _, event| match event {
            StreamEvent::Values(events) => {
                let repo = app.get_mut::<Git>().repo(&at);
                repo.error = None;
                for event in events {
                    repo.status = Status::after(repo.status.as_deref(), event).map(Arc::new);
                }
            }
            StreamEvent::End(end) => {
                let error =
                    end.err().filter(|it| !matches!(it, t3_core::RpcError::Disconnected(_)));
                let error = error.map(|error| words::error(app, &error));
                let repo = app.get_mut::<Git>().repo(&at);
                (repo.stream, repo.error) = (None, error);
            }
        },
    );
    app.get_mut::<Git>().repo(checkout).stream = stream;
}

/// Asks the server to look again. Commits made in a terminal send no news of their own.
pub(crate) fn refresh(app: &mut App, checkout: &Checkout) {
    let repo = app.get_mut::<Git>().repo(checkout);
    if repo.stream.is_none() && repo.watchers > 0 {
        return follow(app, checkout);
    }
    let payload = json!({ "cwd": checkout.cwd, "omitResult": true });
    // The news arrives on the stream, and so does what went wrong.
    app.call(&checkout.environment, "vcs.refreshStatus", payload, |_: &mut App, _: &mut Tx, _| {});
}
