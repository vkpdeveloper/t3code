//! The desktop pet, a bot that lives on the desktop in its own overlay window, and Drift.

mod bots;
mod chat;
mod drift;
mod layout;
mod menu;
mod mind;
mod moments;
mod overlay;
mod presence;
mod publisher;
mod reply;
mod sheets;
mod snapshot;
mod speech;
mod talk;
mod view;
mod wire;

pub use sheets::{portrait, sheet_png};
pub use speech::in_quiet_hours;

use rune::Tx;
use serde_json::Value;
use t3_core::{App, EnvironmentId};
use t3_prefs::LanguageChanged;
use t3_prefs::client::{self, ClientSettingsChanged};
use t3_prefs::server::ServerSettingsChanged;
use t3_store::ShellChanged;

pub fn register(app: &mut App) {
    app.insert(publisher::Publisher::default());
    app.insert(sheets::Sheets::default());
    app.insert(talk::Talk::default());
    bots::register(app);
    drift::register(app);
    app.on::<ShellChanged>(|app, tx, _| publisher::refresh(app, tx));
    app.on::<ClientSettingsChanged>(|app, tx, _| publisher::refresh(app, tx));
    app.on::<ServerSettingsChanged>(|app, tx, _| publisher::refresh(app, tx));
    app.on::<LanguageChanged>(|app, tx, _| publisher::refresh(app, tx));
    app.command("toggle-desktop-pets", |app, tx| {
        client::update(app, tx, |settings| {
            settings.desktop_pets_enabled = !settings.desktop_pets_enabled;
        });
    });
}

/// Shows this bot's pet on the desktop, turning the pet on if it is off.
pub fn put_bot_on_desktop(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, bot: &str) {
    let key = bots::key(environment, bot);
    client::update(app, tx, |settings| {
        settings.desktop_pets_enabled = true;
        settings.desktop_pet_key = Some(key);
    });
}

/// Stands in for a server's bots and their cards, for examples.
#[doc(hidden)]
pub fn set_fixture(app: &mut App, tx: &mut Tx, home: &EnvironmentId, bots: Value, cards: Value) {
    bots::set_fixture(app, home, bots, cards);
    publisher::refresh(app, tx);
}

/// Whether another app holds Drift's shortcut, so pressing it does nothing here.
pub fn drift_shortcut_taken(app: &App) -> bool {
    drift::shortcut_taken(app)
}

#[doc(hidden)]
pub fn set_drift_fixture(app: &mut App, look: &str, text: &str, screen: Value) {
    drift::set_fixture(app, look, text, screen);
}
