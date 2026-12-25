//! Welcome, pairing, first project and home screen.

mod account;
mod agents;
mod agents_view;
mod connection;
mod first_run;
mod home;
mod import;
mod import_view;
mod pair;
mod phone;
mod setup;
mod steps;
mod steps_view;
mod welcome;
mod welcome_view;

use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, Slot};
use t3_prefs::client::ClientSettingsChanged;
use t3_prefs::server::{ProvidersChanged, ServerConfigChanged, ServerSettingsChanged};
use t3_store::ShellChanged;

pub use home::{page as home, shows as shows_home};
pub use pair::open as open_pair_link;
pub use welcome::{open_setup, review_projects};

pub fn register(app: &mut App) {
    app.insert(first_run::FirstRun::default());
    app.insert(welcome::Welcome::default());
    app.insert(pair::Pair::default());
    connection::register(app);
    app.fill(Slot::Page("welcome"), welcome_view::page);
    app.fill(Slot::Page("pair"), pair::page);
    app.fill(Slot::Overlay("connection"), connection::overlay);
    app.on::<Navigate>(|app, tx, to| {
        pair::navigated(app, tx, &to.0);
        welcome::navigated(app, tx, &to.0);
    });
    app.on::<t3_backend::Changed>(|_, tx, _| tx.animated());
    app.on::<Connected>(|app, tx, Connected(environment)| {
        first_run::connected(app, environment);
        first_run::decide(app, tx);
        connection::connected(app, tx);
        welcome::connected(app, tx, environment);
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        if app.get::<welcome::Welcome>().environment.as_ref() == Some(environment) {
            setup::disconnected(app);
        }
    });
    app.on::<ShellChanged>(|app, tx, _| first_run::decide(app, tx));
    app.on::<ClientSettingsChanged>(|app, tx, _| first_run::decide(app, tx));
    app.on::<ProvidersChanged>(|app, tx, it| welcome::changed(app, tx, &it.environment));
    app.on::<ServerSettingsChanged>(|app, tx, it| welcome::changed(app, tx, &it.environment));
    app.on::<ServerConfigChanged>(|app, tx, it| {
        first_run::decide(app, tx);
        welcome::changed(app, tx, &it.environment);
    });
}
