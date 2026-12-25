//! Several threads selected at once.

use std::collections::HashSet;

use rune::Tx;
use t3_core::{App, ThreadRef};
use t3_store::Store;

use crate::navigate::open_thread_of;
use crate::state::{self, Sidebar};

#[derive(Default)]
pub struct Selection {
    threads: HashSet<ThreadRef>,
    /// Where a shift click ranges from.
    anchor: Option<ThreadRef>,
}

impl Selection {
    pub fn contains(&self, thread: &ThreadRef) -> bool {
        self.threads.contains(thread)
    }
}

/// The selected threads as the list orders them.
pub fn selected(app: &App) -> Vec<ThreadRef> {
    let selection = &app.get::<Sidebar>().selection;
    let shown = state::list(app);
    let mut threads: Vec<ThreadRef> =
        shown.threads().filter(|thread| selection.contains(thread)).cloned().collect();
    let folded = selection.threads.iter().filter(|thread| !threads.contains(thread));
    let mut folded: Vec<ThreadRef> = folded.cloned().collect();
    folded.sort_unstable();
    threads.append(&mut folded);
    threads
}

pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let open = open_thread_of(app).cloned();
    let selection = &mut app.get_mut::<Sidebar>().selection;
    // The thread on screen reads as selected, so adding a second one keeps it.
    if selection.threads.is_empty() {
        selection.threads.extend(open.filter(|open| open != thread));
    }
    if !selection.threads.remove(thread) {
        selection.threads.insert(thread.clone());
    }
    selection.anchor = Some(thread.clone());
    tx.focus(state::LIST, false);
}

pub fn extend(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let list = state::list(app);
    let threads: Vec<&ThreadRef> = list.threads().collect();
    let anchor =
        app.get::<Sidebar>().selection.anchor.clone().or_else(|| open_thread_of(app).cloned());
    let place = |of: &ThreadRef| threads.iter().position(|thread| *thread == of);
    let Some(to) = place(thread) else {
        return;
    };
    let from = anchor.as_ref().and_then(place).unwrap_or(to);
    let range = threads[from.min(to)..=from.max(to)].iter().map(|thread| (*thread).clone());
    let selection = &mut app.get_mut::<Sidebar>().selection;
    selection.threads = range.collect();
    selection.anchor.get_or_insert_with(|| thread.clone());
    tx.focus(state::LIST, false);
}

/// Returns whether anything was selected.
pub fn clear(app: &mut App) -> bool {
    let selection = &mut app.get_mut::<Sidebar>().selection;
    selection.anchor = None;
    !std::mem::take(&mut selection.threads).is_empty()
}

pub fn forget_missing(app: &mut App) {
    if app.get::<Sidebar>().selection.threads.is_empty() {
        return;
    }
    let mut threads = std::mem::take(&mut app.get_mut::<Sidebar>().selection.threads);
    threads.retain(|thread| app.get::<Store>().thread(thread).is_some_and(|t| !t.is_archived()));
    app.get_mut::<Sidebar>().selection.threads = threads;
}
