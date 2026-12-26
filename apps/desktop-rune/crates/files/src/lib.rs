//! File tree, breadcrumbs, file actions.

mod actions;
mod breadcrumbs;
mod changes;
mod disk;
mod keys;
mod load;
mod menu;
mod path;
mod row;
mod selection;
mod shift;
mod state;
mod tree;
mod view;

pub use breadcrumbs::breadcrumbs;
use rune::{Cx, El, Tx};
use t3_core::intent::{Connected, OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_store::DetailChanged;

/// A file selected in the tree can replace the last preview in the same panel.
pub struct PreviewFile {
    pub thread: ThreadRef,
    pub path: String,
}

/// Files being dragged out of a tree, for others to accept.
#[derive(Clone, Debug, PartialEq)]
pub struct FileDrag {
    pub thread: ThreadRef,
    /// Relative to the thread's folder.
    pub paths: Vec<std::sync::Arc<str>>,
}

impl FileDrag {
    /// The files as the composer writes them.
    pub fn mentions(&self) -> String {
        actions::mentions(&self.paths)
    }
}

pub fn register(app: &mut App) {
    app.insert(state::Files::default());
    app.on::<Connected>(|app, tx, connected| load::connected(app, tx, &connected.0));
    app.on::<DetailChanged>(|app, tx, changed| load::work_done(app, tx, &changed.0));
    app.on::<OpenPanel>(|app, tx, open| {
        if let Panel::File { path, .. } = &open.panel {
            show_opened(app, tx, &open.thread, path);
        }
    });
}

pub fn panel(app: &App, _cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    view::panel(app, thread)
}

/// Selects `path` in the thread's tree, opening the folders above it.
pub fn reveal(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: &str) {
    if let Some((root, _)) = state::root_of(app, thread) {
        load::ensure(app, thread, &root);
        state::reveal(app, tx, &root, path::entry(path));
    }
}

/// Keeps a tree on the file that was opened, wherever it was opened from.
fn show_opened(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: &str) {
    let Some((root, _)) = state::root_of(app, thread) else { return };
    let entry = path::entry(path);
    if state::browser(app, &root).is_some_and(|browser| !browser.selection.contains(entry)) {
        state::reveal(app, tx, &root, entry);
    }
}
