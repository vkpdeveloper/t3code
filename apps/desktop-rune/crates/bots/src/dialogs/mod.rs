//! Dialogs about bots. They draw over whatever page is open, since a thread's header opens some.

mod add_pet;
pub mod create;
mod fields;
pub mod machines;
mod pet_grid;
pub mod routine;
pub mod settings;
pub mod teach;
pub mod watch;

use rune::{Cx, El, el};
use t3_core::App;
use t3_store::Id;

use crate::data::{bots, state};

/// What the dialogs hold. It stays after they close, so they fade out with what they showed.
#[derive(Default)]
pub struct Dialogs {
    create: create::Making,
    settings: settings::Editing,
    teach: teach::Teaching,
    add_pet: add_pet::Adding,
    watch: watch::Watching,
    routine: routine::Adding,
    /// The pet the pointer is over in a grid.
    greeting: Option<Id>,
}

fn held(app: &App) -> &Dialogs {
    &bots(app).dialogs
}

fn held_mut(app: &mut App) -> &mut Dialogs {
    &mut state(app).dialogs
}

pub fn draw(app: &App, _: &mut Cx<App>) -> El {
    create::draw(app);
    settings::draw(app);
    teach::draw(app);
    add_pet::draw(app);
    watch::draw(app);
    routine::draw(app);
    el()
}
