//! Provider, model, effort and permission pickers.
//!
//! The composer draws [`control`] and asks this crate what to send:
//!
//! ```ignore
//! start_draft(app, &thread, &project, from.as_ref()); // a thread the server does not know yet
//! note_prompt(app, &thread, &text);                   // on every edit
//! let choice = prepare_send(app, tx, &thread);
//! new_thread.model_selection = choice.model.clone();
//! sent(app, &thread, &choice);                        // once the server has it
//! ```
//!
//! Everything else that needs a model uses [`ModelSelect`].

mod catalog;
mod choice;
mod context;
mod control;
mod cost;
mod effort;
mod limits;
mod mark;
mod options;
mod permissions;
mod picker;
mod provider;
mod rail;
mod rows;
mod rules;
mod search;
mod select;
mod spending;
#[cfg(test)]
mod tests;

use rune::{Cx, El};
use t3_core::{App, ThreadRef};
use t3_prefs::server::{ProvidersChanged, ServerSettingsChanged};

pub use choice::{
    Choice, Fallback, StripUltrathink, choice, copy_draft, default_model, discard_draft, fallback,
    note_prompt, pick_model, prepare_send, runs_on, sent, start_draft,
};
pub use control::toggle;
pub use options::without_ultrathink;
pub use select::ModelSelect;

pub fn register(app: &mut App) {
    choice::load(app);
    app.on::<ServerSettingsChanged>(|app, tx, it| {
        choice::follow_default(app, tx, &it.environment);
    });
    app.on::<ProvidersChanged>(|app, tx, it| choice::follow_default(app, tx, &it.environment));
    picker::register(app);
    spending::register(app);
}

/// Model, effort and permission controls in the composer footer.
pub fn control(app: &App, _cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    control::view(app, thread)
}
