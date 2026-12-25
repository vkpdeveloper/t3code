//! The thread details card: where a thread runs, what it changed, what it is linked to, who works
//! for it and what it uses.
//!
//! In a wide window the card is pinned beside the conversation and this crate draws it by itself.
//! In a narrow one it floats: whoever has the toggle shows [`card`] in a popup under [`POPUP`].
//! A conversation that keeps [`inset`] free on its right lets the card stay pinned for longer.

mod automations;
mod blocks;
mod card;
mod checks;
mod feed;
mod issues;
mod items;
mod limits;
mod lineage;
mod lineage_row;
mod live;
mod machine;
mod prompts;
mod pull_row;
mod pulls;
mod repositories;
mod row;
mod servers;
mod state;
mod subagents;
mod tasks;
mod usage;
mod workspace;

use rune::{Cx, El, Tx};
use t3_core::{App, Route, Slot, ThreadRef, intent};
use t3_prefs::{client, server};

/// The `t3_ui` popup the floating card opens in.
pub const POPUP: &str = "thread-details";

pub fn register(app: &mut App) {
    app.insert_per_window::<state::Details>();
    app.fill(Slot::Overlay("thread-details"), card::pinned);
    app.command("threadPanel.toggle", |app, tx| {
        if let Route::Thread(thread) = app.route.clone() {
            toggle(app, tx, &thread);
        }
    });
    app.on_per_window::<intent::Navigate>(|app, _, to| {
        let stays = matches!(&to.0, Route::Thread(thread) if live::followed(app) == Some(thread));
        if !stays {
            live::stop(app);
        }
    });
    app.on_per_window::<intent::Connected>(|app, _, connected| {
        if live::followed(app).is_some_and(|thread| thread.environment == connected.0) {
            live::reconnect(app);
        }
    });
    app.on_per_window::<t3_store::DetailChanged>(|app, _, changed| {
        if live::followed(app) == Some(&changed.0) {
            live::sync(app);
        }
    });
    app.on_per_window::<t3_store::ShellChanged>(|app, _, _| live::sync(app));
    app.on_per_window::<server::ServerConfigChanged>(|app, _, _| live::sync(app));
    app.on_per_window::<client::ClientSettingsChanged>(|app, _, _| live::sync(app));
}

/// The details card, for the popup it floats in. Draws nothing while the card is pinned.
pub fn card(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    card::floating(app, cx, thread)
}

/// Shows or hides the card, whichever way it is shown at the moment.
pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if state::state(app).pinned.get() {
        let open = !state::is_pinned_open(app, thread);
        state::set_pinned_open(app, tx, thread, open);
    } else {
        t3_ui::toggle(app, tx, POPUP);
    }
}

pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    state::is_open(app, thread)
}

/// The room to keep free at the right of the conversation for the pinned card, 0 without one.
/// Whoever lays the conversation out asks on every frame, which also lets the card pin sooner.
pub fn inset(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> f32 {
    card::inset(app, cx, thread)
}
