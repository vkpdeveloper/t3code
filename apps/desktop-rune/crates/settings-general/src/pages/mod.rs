mod about;
mod archived;
mod chat;
mod desktop;
mod diffs;
mod drift;
mod general;
mod labs;
mod licenses;
mod pet;
pub mod restore;
mod snooze;
mod telemetry;
mod telemetry_view;
mod threads;

use rune::{Cx, El, col, el, row};
use t3_core::{App, Slot};

pub fn register(app: &mut App) {
    about::register(app);
    archived::register(app);
    desktop::register(app);
    drift::register(app);
    licenses::register(app);
    pet::register(app);
    snooze::register(app);
    telemetry_view::register(app);
    for (id, view) in [
        ("general", general::view as fn(&App, &mut Cx<App>) -> El),
        ("chat", chat::view),
        ("diffs", diffs::view),
        ("threads", threads::view),
        ("labs", labs::view),
        ("beta", labs::view),
        ("about", about::view),
        ("archived", archived::view),
        ("open-source-licenses", licenses::view),
        ("pet", pet::view),
        ("drift", drift::view),
        // Old names of pages other crates fill.
        ("integrations", |app, cx| other(app, cx, "browser")),
        ("storage", |app, cx| other(app, cx, "maintenance")),
    ] {
        app.fill(Slot::Settings(id), view);
    }
}

fn other(app: &App, cx: &mut Cx<App>, id: &'static str) -> El {
    app.slot(&Slot::Settings(id), cx).unwrap_or_else(el)
}

fn page(sections: impl IntoIterator<Item = El>) -> El {
    col().w_full().gap(24.0).children(sections)
}

/// A setting that belongs to the one above it.
fn nested(app: &App, setting: El) -> El {
    let line = el().w(1.0).ml(16.0).fill(app.colors.hairline);
    row().w_full().child(line).child(setting.grow(1.0).min_w(0.0))
}
