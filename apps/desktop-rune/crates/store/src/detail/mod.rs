//! One open thread: its runs, requests and timeline, kept current by the thread stream.

mod apply;
mod event;
mod select;
#[cfg(test)]
mod tests;
mod visible;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) use apply::HistoryPage;
pub(crate) use event::{DetailEvent, read_messages, read_rows, subscribe_payload};
pub use select::{PendingQuestion, PendingRequestItem, Related, RelatedKind};

use crate::model::*;
use crate::wire::{Id, Timestamp, names};

names! {
    /// Where a timeline row comes from.
    pub enum Visibility {
        Local = "local",
        /// From the thread this one was forked from.
        Inherited = "inherited",
        /// Made up by the server to explain something, such as a fork marker.
        Synthetic = "synthetic",
    }
}

/// One row of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub item: Id,
    pub visibility: Visibility,
    pub source_thread: Id,
    pub(crate) ordinal: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum DetailState {
    #[default]
    /// Being fetched. After a reopen or a reconnect the last content is still there to show.
    Loading,
    Live,
    /// The last we heard before losing the server. It may still be empty.
    Stale,
    /// The server refused to send the thread, or does not have it yet. One that was opened before
    /// it was launched is fetched again as soon as it exists.
    Failed(String),
}

/// An open thread. Get it with [`crate::Store::detail`] between [`crate::open_thread`] and
/// [`crate::close_thread`].
#[derive(Default)]
pub struct ThreadDetail {
    pub state: DetailState,
    /// The thread's own settings. Its run fields are only in [`crate::Store::thread`].
    pub thread: Thread,
    /// The last activity.
    pub updated_at: Timestamp,
    /// In the order they were asked for.
    pub runs: Vec<Run>,
    pub attempts: Vec<Attempt>,
    pub nodes: Vec<Node>,
    pub subagents: Vec<Subagent>,
    pub provider_sessions: Vec<ProviderSession>,
    pub provider_threads: Vec<ProviderThread>,
    pub provider_turns: Vec<ProviderTurn>,
    /// History pages restore items, but never the turns omitted by a bounded snapshot.
    pub bounded_snapshot: Option<u64>,
    pub provider_turns_revision: u64,
    /// Answered ones too. [`ThreadDetail::pending_requests`] has those that wait.
    pub requests: Vec<RuntimeRequest>,
    pub plans: Vec<Plan>,
    pub checkpoint_scopes: Vec<CheckpointScope>,
    pub checkpoints: Vec<Checkpoint>,
    pub transfers: Vec<ContextTransfer>,
    /// Changes whenever anything here does.
    pub revision: u64,
    /// Changes only when rows are added, removed or reordered.
    pub rows_revision: u64,
    messages: HashMap<Id, Message>,
    items: HashMap<Id, Arc<Item>>,
    rows: Vec<Row>,
    sequence: u64,
    /// Whether the server has sent the thread at least once.
    loaded: bool,
    has_more: bool,
    cursor: Option<Id>,
    latest_ordinal: Option<i64>,
    pub(crate) loading_older: bool,
    pub(crate) older_error: Option<String>,
    pub(crate) loading_items: HashSet<Id>,
    /// Whether to ask for the whole thread, for want of a way to page.
    pub(crate) unbounded: bool,
}

impl ThreadDetail {
    /// Whether there is anything to show yet.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// The timeline, oldest first, for a virtual list: index it, and use [`Row::item`] as the key.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The item a row shows. Rebuild the row only when its `revision` changes.
    pub fn item(&self, id: &str) -> Option<&Arc<Item>> {
        self.items.get(id)
    }

    /// The item at a place in [`ThreadDetail::rows`].
    pub fn item_at(&self, index: usize) -> Option<&Arc<Item>> {
        self.items.get(&self.rows.get(index)?.item)
    }

    /// The timeline's items, oldest first.
    pub fn items(&self) -> impl DoubleEndedIterator<Item = &Arc<Item>> {
        self.rows.iter().filter_map(|row| self.items.get(&row.item))
    }

    /// Where an item is in [`ThreadDetail::rows`]. Quick for recent ones.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.rows.iter().rposition(|row| &*row.item == id)
    }

    pub fn message(&self, id: &str) -> Option<&Message> {
        self.messages.get(id)
    }

    /// Whether [`crate::load_older`] has more to fetch.
    pub fn has_older(&self) -> bool {
        self.has_more
    }

    pub fn is_loading_older(&self) -> bool {
        self.loading_older
    }

    /// Why the last [`crate::load_older`] failed. Calling it again retries.
    pub fn older_error(&self) -> Option<&str> {
        self.older_error.as_deref()
    }

    /// Whether [`crate::load_item`] is fetching the rest of an item.
    pub fn is_loading_item(&self, id: &str) -> bool {
        self.loading_items.contains(id)
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.sequence
    }

    pub(crate) fn cursor(&self) -> Option<&Id> {
        self.cursor.as_ref()
    }
}
