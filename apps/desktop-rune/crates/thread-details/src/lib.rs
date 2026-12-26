//! The thread details card: where a thread runs, what it changed, what it is linked to, who works
//! for it and what it uses.
//!
//! It floats over the conversation, below the button that shows and hides it.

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

use rune::Tx;
use t3_core::{App, Route, Slot, ThreadRef, intent};
use t3_prefs::{client, server};

pub use pulls::{Chain as PullRequestChain, chains as pull_request_chains};

pub fn register(app: &mut App) {
    app.insert_per_window::<state::Details>();
    app.fill(Slot::Overlay("thread-details"), card::overlay);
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

/// Shows or hides the card.
pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    state::toggle(app, tx, thread);
}

pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    state::is_open(app, thread)
}
