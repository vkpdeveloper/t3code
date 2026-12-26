//! The workflows, automations and tasks pages.

mod automation;
mod automations;
mod board;
mod cards;
mod common;
mod definitions;
mod definitions_view;
mod deliveries;
mod draft;
mod editor;
mod editor_schedule;
mod feed;
mod inbox;
mod linking;
mod marks;
mod question;
mod queue;
mod run;
mod schedule;
mod story;
mod task;
mod tasks;
mod tasks_view;
mod tracker;
mod webhook;
mod workflows;

use rune::{Cx, El, col};
use t3_core::{App, Slot};

pub use automation::{
    Automation, AutomationList, Automations, LastRun, ThreadMode, delete, follow, run_now,
    set_enabled, show,
};
pub use automations::last_run;
pub use deliveries::open_deliveries;
pub use editor::{create, edit};
pub use inbox::panel;
pub use schedule::{Schedule, relative_run};
pub use workflows::{open as open_run, run_title};

pub fn register(app: &mut App) {
    automation::register(app);
    workflows::register(app);
    tasks::register(app);
    app.fill(Slot::Page("automations"), automations::page);
    app.fill(Slot::Page("workflows"), inbox::view);
    app.fill(Slot::Page("tasks"), tasks_view::view);
    app.fill(Slot::Overlay("workflows"), dialogs);
}

/// Dialogs live over every page, so settings can open them too.
fn dialogs(app: &App, _: &mut Cx<App>) -> El {
    editor::dialog(app);
    deliveries::dialog(app);
    col().absolute(0.0, 0.0).size(0.0, 0.0)
}
