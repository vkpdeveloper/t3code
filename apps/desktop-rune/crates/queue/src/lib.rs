//! Queued messages and stashed prompts, above the composer.
//!
//! The composer calls [`connect_composer`] once, so a prompt can move between it and the stash,
//! and a queued message can be edited in it.
//! It asks [`is_held`] to know when its main button should [`resume`] the queue.

mod card;
mod chips;
mod drag;
mod edit;
mod queue;
mod stash;
mod stash_view;
mod thumbs;
mod workflow;

pub use chips::without_context;
use rune::{Cx, El, Tx};
pub use stash::{
    Composer, Draft, EndEdit, STASH_LIMIT, composer, connect_composer, stash_or_open, toggle_stash,
};
use t3_core::{App, Route, RpcError, ThreadRef};
use t3_store::{DetailChanged, Store};
pub use thumbs::show_image;
pub use workflow::{Queued, Sender, Workflow, workflow};

pub fn register(app: &mut App) {
    app.insert(queue::Queue::default());
    app.insert(thumbs::Thumbs::new(app.handle.clone()));
    stash::register(app);
    app.on::<DetailChanged>(|app, tx, DetailChanged(thread)| queue::refresh(app, tx, thread));

    app.command("thread.steerQueuedMessage", |app, tx| {
        if let Some(thread) = open_thread(app, tx) {
            steer_next(app, tx, &thread);
        }
    });
    app.command("thread.editQueuedMessage", |app, tx| {
        if let Some(thread) = open_thread(app, tx) {
            edit_latest(app, tx, &thread);
        }
    });
    app.command("composer.stash", |app, tx| {
        if let Some(thread) = written_in(app, tx) {
            stash_or_open(app, tx, &thread);
        }
    });
    let keys = t3_prefs::keys::only_when;
    keys(app, "thread.steerQueuedMessage", |app, tx| {
        open_thread(app, tx).is_some_and(|thread| !queue::flow(app, &thread).items.is_empty())
    });
    keys(app, "thread.editQueuedMessage", |app, tx| {
        open_thread(app, tx).is_some_and(|thread| {
            edit::latest(app, &thread).is_some()
                && stash::composer(app).is_some_and(|composer| (composer.at_start)(app, &thread))
        })
    });
    keys(app, "composer.stash", |app, tx| written_in(app, tx).is_some());
}

/// The queued messages, for the top of the composer's box. None when nothing waits.
pub fn queued(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> Option<El> {
    queued_of(app, cx, thread, &queue::flow(app, thread))
}

/// [`queued`] with these messages, for the examples to show ones the fixtures do not have.
#[doc(hidden)]
pub fn queued_of(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, flow: &Workflow) -> Option<El> {
    (!flow.items.is_empty()).then(|| card::section(app, cx, thread, flow))
}

/// The stashed prompts, above the composer.
pub fn stash(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    stash_view::stash(app, cx, thread)
}

/// Sends the first queued message now. False when nothing is queued, so the key can do something
/// else.
pub fn steer_next(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> bool {
    queue::steer_next(app, tx, thread)
}

/// Opens the last queued message for editing. False when there is none that can be edited.
pub fn edit_latest(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> bool {
    let Some(run) = edit::latest(app, thread) else { return false };
    edit::start(app, tx, thread, &run);
    true
}

/// Whether the composer holds a queued message now instead of the thread's draft.
pub fn is_editing(app: &App, thread: &ThreadRef) -> bool {
    queue::strip(app, thread).is_some_and(|strip| strip.edit.is_some())
}

/// The edited message is on its way to the server, so it must not change now.
pub fn is_saving_edit(app: &App, thread: &ThreadRef) -> bool {
    let edit = queue::strip(app, thread).and_then(|strip| strip.edit.as_ref());
    edit.is_some_and(|edit| edit.is_saving)
}

/// Saves the message being edited, and with `then_send` sends it at once.
pub fn save_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef, written: Draft, then_send: bool) {
    edit::save(app, tx, thread, written, then_send);
}

/// The queue waits because the last turn was stopped or failed.
pub fn is_held(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Store>().detail(thread).is_some_and(|detail| detail.is_queue_held())
}

/// Lets a held queue go on with its first message.
pub fn resume(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    t3_store::resume_queue(app, tx, thread, queue::report_send);
}

fn open_thread(app: &App, tx: &Tx) -> Option<ThreadRef> {
    t3_core::ChatPane::focused(tx)
        .thread(app)
        .filter(|it| !app.get::<Store>().thread(it).is_some_and(|t| t.is_provider_subagent()))
        .cloned()
}

fn written_in(app: &App, tx: &Tx) -> Option<ThreadRef> {
    if app.route == Route::Home && t3_core::ChatPane::focused(tx) == t3_core::ChatPane::Main {
        return stash::composer(app).and_then(|composer| (composer.current)(app));
    }
    open_thread(app, tx)
}

fn fail(app: &mut App, tx: &mut Tx, title: &str, error: &RpcError) {
    let toast = t3_ui::Toast::error(t3_prefs::t(app, title, &[])).description(error.to_string());
    t3_ui::toast(app, tx, toast);
}
