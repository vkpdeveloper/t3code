//! Folders dropped on the app's icon or opened with it, which become projects.

use std::path::{Path, PathBuf};

use rune::Tx;
use t3_core::{App, EnvironmentId};
use t3_prefs::server;
use t3_store::{ShellChanged, Store};

/// A folder of this computer to open as a project. `environment` is the server that runs here.
pub struct OpenFolder {
    pub environment: EnvironmentId,
    pub folder: String,
}

/// Folders that came before this computer's server did.
#[derive(Default)]
struct Folders(Vec<String>);

pub fn register(app: &mut App) {
    app.insert(Folders::default());
    app.on::<ShellChanged>(|app, tx, _| deliver(app, tx));
}

pub fn open(app: &mut App, paths: &[PathBuf], tx: &mut Tx) {
    t3_desktop::raise(app);
    let folders = paths.iter().filter(|path| path.is_dir()).map(|path| written(path));
    app.get_mut::<Folders>().0.extend(folders);
    deliver(app, tx);
}

/// Finder ends a folder's path in a slash, projects do not.
fn written(path: &Path) -> String {
    path.components().collect::<PathBuf>().to_string_lossy().into_owned()
}

fn deliver(app: &mut App, tx: &mut Tx) {
    if app.get::<Folders>().0.is_empty() {
        return;
    }
    let Some(here) = this_computer(app) else { return };
    for folder in std::mem::take(&mut app.get_mut::<Folders>().0) {
        app.emit(tx, OpenFolder { environment: here.clone(), folder });
    }
}

/// This computer's server, once its projects are known.
fn this_computer(app: &App) -> Option<EnvironmentId> {
    let mut shells = app.get::<Store>().shells();
    let ready = shells.find(|(id, shell)| {
        shell.is_loaded() && app.environments.contains_key(*id) && server::is_local(id)
    });
    ready.map(|(id, _)| id.clone())
}
