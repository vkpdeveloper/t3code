//! The conversation of the open thread: its rows, following the agent, history, jumps to a message
//! and the minimap. Opens the thread in the store when the page changes to it.
//!
//! Other features move it with `intent::RevealItem`.

mod derive;
mod footer;
mod minimap;
mod place;
mod rows;
mod select;
mod state;
mod view;

use t3_core::intent::{Navigate, RevealItem};
use t3_core::{App, Slot, ThreadRef};
use t3_store::{DetailChanged, MessageSending, ShellChanged};
use t3_timeline_cards::SetupChanged;

pub use state::viewport_key;

pub fn register(app: &mut App) {
    app.insert_per_window::<state::Timeline>();
    app.fill(Slot::Timeline, view::timeline);
    app.on_per_window::<Navigate>(|app, tx, Navigate(route)| place::go_to(app, tx, route));
    app.on::<MessageSending>(|app, tx, MessageSending(thread)| {
        if current(app) == Some(thread) {
            place::jump_to_end(app, tx);
        }
    });
    app.on_per_window::<DetailChanged>(|app, tx, DetailChanged(thread)| {
        if current(app) == Some(thread) {
            place::refresh(app, tx);
        }
    });
    app.on_per_window::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        if current(app).is_some_and(|thread| thread.environment == *environment) {
            place::refresh(app, tx);
        }
    });
    app.on_per_window::<SetupChanged>(|app, tx, SetupChanged(thread)| {
        if current(app) == Some(thread) {
            place::refresh(app, tx);
            tx.animated();
        }
    });
    app.on::<RevealItem>(|app, tx, it| place::reveal(app, tx, &it.thread, &it.item));
    app.on::<t3_timeline_work::Toggled>(|app, tx, it| {
        if it.open && current(app) == Some(&it.thread) {
            tx.release_stick_bottom(viewport_key(&it.thread));
        }
    });
    app.command("thread.previousTurn", |app, tx| place::step(app, tx, place::Step::Previous));
    app.command("thread.nextTurn", |app, tx| place::step(app, tx, place::Step::Next));
    app.command("chat.citeSelection", select::cite_selection);
}

/// The thread the timeline shows.
pub fn current(app: &App) -> Option<&ThreadRef> {
    app.get::<state::Timeline>().open.as_ref()
}

/// Whether the newest row is on screen, so the timeline follows the agent.
pub fn is_at_end(app: &App) -> bool {
    !app.get::<state::Timeline>().far
}
