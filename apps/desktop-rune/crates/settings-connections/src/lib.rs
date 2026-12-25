//! Connections and access: the machines this app reaches, and who can reach them.

mod access;
mod connections;
mod http;
mod machine;
mod share;

use rune::{El, Tx, text};
use t3_core::{App, EnvironmentId, Slot, intent};
use t3_ui::font;

pub fn register(app: &mut App) {
    machine::register(app);
    access::register(app);
    connections::register(app);
    app.fill(Slot::Settings("access"), access::view);
    app.fill(Slot::Settings("connections"), connections::view);
    app.on::<intent::Connected>(|app, _, intent::Connected(environment)| {
        access::live::follow(app, environment);
    });
    app.on::<intent::Disconnected>(|app, tx, intent::Disconnected(environment)| {
        access::left(app, tx, environment);
    });
}

/// Opens the dialog that makes a pairing link for `environment`. It is drawn on the access page.
pub fn create_pairing_link(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    access::show(app, tx, environment);
    access::create::open(app, tx, environment);
}

/// Opens the access page on one environment.
pub fn show_access(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    access::show(app, tx, environment);
}

/// The environment's name as its settings give it.
pub fn environment_label<'a>(app: &'a App, environment: &str) -> &'a str {
    machine::label(app, environment)
}

/// The mark for the kind of machine an environment runs on.
pub fn environment_icon(app: &App, environment: &str, size: f32) -> El {
    machine::icon(app, machine::kind(app, environment), size)
}

pub use access::live::{permission, set_demo_permissions};
pub use connections::link_dialog;
pub use connections::linked::{
    LinkedMachine, forget_button, hosts as link_hosts, link_button, link_status, linked_machines,
    refresh_links,
};

/// A small, quiet sentence.
pub(crate) fn note(app: &App, words: impl Into<String>) -> El {
    text(words.into()).font(font::SMALL).color(app.colors.text_muted).wrap()
}
