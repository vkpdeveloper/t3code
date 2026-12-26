//! The terminal: shells that run on a server, drawn natively in the bottom drawer and the right
//! panel.

mod actions;
mod boxes;
mod emulator;
mod find;
mod hover;
mod input;
mod keys;
mod layout;
mod links;
mod mouse;
mod palette;
mod pane;
mod pointer;
mod rows;
mod sequence;
mod session;
mod state;
mod view;
mod writer;

use rune::{Cx, El, Ime, Tx};
use t3_core::intent::{Connected, Disconnected};
use t3_core::{App, Slot, ThreadRef};

/// After `t3_store` and `t3_prefs`.
pub fn register(app: &mut App) {
    app.insert(state::Terminals::default());
    app.fill(Slot::Terminal, view::drawer);
    actions::register(app);
    app.on::<Connected>(|app, _, Connected(environment)| {
        state::connect(app, environment);
        session::reconnect(app, environment, true);
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        state::disconnect(app, environment);
        session::reconnect(app, environment, false);
    });
    t3_prefs::keys::when(app, "terminalFocus", actions::focused);
    t3_prefs::keys::when(app, "terminalOpen", |app, _| actions::drawer_open(app));
}

/// The terminal inside the right panel.
pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    view::panel(app, cx, thread)
}

/// Starts a new session even when the panel already holds other terminals.
pub fn new_in_panel(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    actions::new(app, tx, &state::Place::panel(thread));
}

/// Whether the thread on screen has its drawer open.
pub fn is_open(app: &App) -> bool {
    actions::drawer_open(app)
}

/// Opens a thread's terminal drawer and moves the keyboard there, starting a shell if it has none.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    actions::open(app, tx, thread);
}

/// For `rune::App::on_ime`: text from an input method, for the terminal that has the keyboard.
pub fn on_ime(app: &mut App, ime: &Ime, tx: &mut Tx) -> bool {
    input::on_ime(app, ime, tx)
}
