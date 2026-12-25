mod background;
mod browser;
mod controls;
mod database;
mod devices;
mod diagnostics;
mod maintenance;
mod projects;
mod retention;
mod scoped;
mod secret;
mod snapshot;
mod storage;
mod voice;
mod words;
mod worktrees;

use std::collections::HashSet;

use rune::{Cx, El, Tx, col, el};
use t3_core::{App, Slot};
use t3_settings_general::Drafts;

/// What more than one page remembers.
#[derive(Default)]
struct Pages {
    /// Text being typed into a field, by the field's key, until it is saved.
    drafts: Drafts,
    /// Advanced groups and folded lists the person opened.
    unfolded: HashSet<String>,
}

pub fn register(app: &mut App) {
    app.insert(Pages::default());
    app.on::<t3_settings_general::ScopeChanged>(|app, _, _| {
        app.get_mut::<Pages>().drafts.clear();
    });
    browser::register(app);
    devices::register(app);
    storage::register(app);
    diagnostics::register(app);
    projects::register(app);
    snapshot::register(app);
    voice::register(app);
    for (id, view) in [
        ("browser", browser::view as fn(&App, &mut Cx<App>) -> El),
        ("maintenance", maintenance::view),
        ("worktrees", worktrees::view),
        ("diagnostics", diagnostics::view),
        ("projects", projects::view),
        ("devices", devices::view),
        ("snap-shot", snapshot::view),
        ("voice", voice::view),
    ] {
        app.fill(Slot::Settings(id), view);
    }
}

fn page(sections: impl IntoIterator<Item = El>) -> El {
    col().w_full().gap(24.0).children(sections)
}

/// A card of rows without a title.
fn untitled(app: &App, rows: impl IntoIterator<Item = El>) -> El {
    let mut card = t3_ui::settings_card(app);
    for (at, row) in rows.into_iter().enumerate() {
        if at > 0 {
            card = card.child(t3_ui::settings_line(app));
        }
        card = card.child(row);
    }
    card
}

/// Runs `open` when the page appears, and again each time `key` changes while it is shown.
fn on_open(key: impl std::fmt::Display, open: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    el().absolute(0.0, 0.0).key(format!("open:{key}")).on_mount(open)
}
