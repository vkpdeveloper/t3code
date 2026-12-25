//! The Machines page: every computer the connected servers run on or reach over SSH, once each,
//! with what is wrong with it and what can be done about it.

mod add;
mod card;
mod clone;
mod details;
mod facts;
mod fixes;
mod handoff;
mod health;
#[doc(hidden)]
pub mod live;
mod load;
mod look;
mod map;
mod model;
mod page;
mod remote;
mod state;
#[cfg(test)]
mod tests;
mod words;
mod workspace;

#[doc(hidden)]
pub use details::show as show_details;
pub use handoff::{can_move, continues_at, notice as handoff_notice, open_move};
use t3_core::{App, Slot};
pub use workspace::{can_change_project, open_change_project};

pub fn register(app: &mut App) {
    live::register(app);
    handoff::register(app);
    app.fill(Slot::Overlay("thread-handoff"), handoff::overlay);
    app.insert(map::Picked::default());
    app.fill(Slot::Page("machines"), page::view);
}
