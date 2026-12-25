//! Turn, thread and branch diffs with review comments.
//!
//! [`panel`] is the whole panel. [`InlineDiff`] and [`inline`] draw a short patch inside something
//! else, and [`view`] is the full diff view in the app's look for callers that keep a `DiffState`
//! of their own.

mod card;
mod comment;
mod editors;
mod file;
mod gap;
mod head;
mod inline;
mod load;
mod look;
mod menus;
mod model;
mod outline;
mod panel;
mod paths;
mod picture;
mod scope;
mod tree;
mod viewed;

pub use card::{card, under_line};
pub use comment::{Quote, quote};
pub use gap::{Opener, gap};
pub use head::{FileHead, file_head, spring_under, viewed_mark};
pub use inline::{InlineDiff, inline};
pub use look::{ChangeColors, DiffId, change_colors, look, path_label, stat, status_mark, view};
pub use outline::{Node, Outline, folders, line_key, outline, tree as outline_tree};
pub use panel::panel;

use t3_core::intent::{Connected, OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::client::ClientSettingsChanged;
use t3_store::DetailChanged;

use crate::model::Diffs;
use crate::scope::Scope;

pub fn register(app: &mut App) {
    app.insert(Diffs::default());
    app.on::<OpenPanel>(|app, tx, open| {
        let Panel::Diff { turn, path } = &open.panel else { return };
        load::open(app, &open.thread);
        let panel = app.get_mut::<Diffs>().panel_mut(&open.thread);
        panel.scope = Some(turn.clone().map_or(Scope::Branch, Scope::Turn));
        panel.reveal = path.clone();
        load::ensure(app, &open.thread);
        load::reveal(app, tx, &open.thread);
    });
    app.on::<DetailChanged>(|app, _, DetailChanged(thread)| {
        if app.get::<Diffs>().panel(thread).is_some_and(|panel| panel.on_screen) {
            load::ensure(app, thread);
        }
    });
    app.on::<Connected>(|app, _, Connected(environment)| {
        for_open_panels(app, |app, thread| {
            if thread.environment == *environment {
                load::reconnected(app, thread);
            }
        });
    });
    app.on::<ClientSettingsChanged>(|app, _, _| for_open_panels(app, load::ensure));
}

fn for_open_panels(app: &mut App, run: impl Fn(&mut App, &ThreadRef)) {
    let threads: Vec<_> = app.get::<Diffs>().on_screen().cloned().collect();
    for thread in &threads {
        run(app, thread);
    }
}
