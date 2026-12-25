//! Tools and MCP servers, keybindings, source control, scheduled tasks and secret providers.
//!
//! Fills `Slot::Settings` for `tools`, `keybindings`, `source-control`, `scheduled-tasks` and
//! `secrets` with page content only; the frame around it belongs to `settings-general`.

mod common;
mod keybindings;
mod model_select;
mod scheduled;
mod scope;
mod secrets;
mod source_control;
mod tools;

pub use model_select::ModelSelect;
pub use scheduled::open_editor as edit_scheduled_task;
use t3_core::App;

pub fn register(app: &mut App) {
    common::register(app);
    tools::register(app);
    keybindings::register(app);
    source_control::register(app);
    scheduled::register(app);
    secrets::register(app);
}
