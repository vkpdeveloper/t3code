//! A shortcut that brings the app up from any other. Off until the user picks one, since every
//! default would take the keys of some other app.

use rune::Tx;
use t3_core::App;
use t3_desktop::GlobalShortcut;
use t3_prefs::types::KeyShortcut;
use t3_prefs::{t, ui_state};

const SHORTCUT: &str = "desktop.shortcut";

#[derive(Default)]
struct State(GlobalShortcut);

pub fn register(app: &mut App) {
    app.insert(State::default());
}

pub fn shortcut(app: &App) -> Option<KeyShortcut> {
    ui_state::get(app, SHORTCUT)
}

/// Why the chosen shortcut does not work.
pub fn problem(app: &App) -> Option<&str> {
    app.try_get::<State>()?.0.problem()
}

/// None turns it off.
pub fn set(app: &mut App, keys: Option<KeyShortcut>) {
    match keys {
        Some(keys) => ui_state::set(app, SHORTCUT, &keys),
        None => ui_state::remove(app, SHORTCUT),
    }
    listen(app);
}

pub fn listen(app: &mut App) {
    fn find(app: &mut App) -> &mut GlobalShortcut {
        &mut app.get_mut::<State>().0
    }
    let keys = shortcut(app);
    let description = t(app, "Open T3 Code", &[]);
    t3_desktop::listen_everywhere(
        app,
        find,
        "open",
        description,
        keys.as_ref(),
        |app, _: &mut Tx| {
            t3_desktop::raise(app);
        },
    );
}
