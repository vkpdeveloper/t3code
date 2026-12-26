//! Makes the app connect: runs the bundled server, signs in, and keeps every environment's socket
//! open. An open one is in `app.environments`, announced by `intent::Connected` and
//! `intent::Disconnected`.
//!
//! A connection is named by its id: [`LOCAL`], [`WSL`], a saved environment's own id, or what a
//! [`Connector`] was added under. Every function here also takes the environment id.
//!
//! - Status: [`connections`], [`connection`], [`server`], [`server_log`]. [`Changed`] is emitted
//!   whenever any of them changes.
//! - Adding: [`pair`] with a [`PairingTarget`], [`add_ssh`] with a host from [`ssh_hosts`],
//!   [`add_connector`] for other routes such as T3 Connect.
//! - Changing: [`retry`], [`set_enabled`], [`update_address`], [`remove`], [`restart_server`],
//!   [`update_settings`].
//! - Quitting: `rune_app.on_quit_cleanup(t3_backend::QUIT_LIMIT, t3_backend::quit)`.
//!
//! Work happens on background threads and results come back through `app.handle`. Debug builds use
//! their own T3 home (`$T3CODE_RUNE_HOME`, or a temp folder per program) and never `~/.t3`. With
//! `T3_URL` and `T3_TOKEN` set, a debug build attaches to that server instead of starting one.

mod catalog;
mod connection;
mod connectors;
mod http;
mod manifest;
mod message;
mod own_server;
mod pairing;
mod paths;
mod random;
mod server;
mod settings;
mod ssh;
mod state;
mod view;
mod wsl;

use std::path::PathBuf;
use std::time::Duration;

pub use connection::{
    Blocked, ConnectionEvents, ConnectionStatus, Connector, Failure, FailureKind, Link, OnClose,
    Phase,
};
pub use message::Message;
pub use pairing::PairingTarget;
use rune::{QuitCleanup, Tx};
pub use server::{FailureKind as StartupFailureKind, ServerPhase, ServerStatus, StartupFailure};
pub use settings::DesktopSettings;
pub use ssh::SshTarget;
pub use ssh::config::{SshHost, SshHostSource};
use state::Backend;
pub use state::{Changed, ConnectionInfo, ConnectionKind, Shutdown};
use t3_core::{App, EnvironmentId, Slot};
pub use wsl::WslDistro;

/// The server this app runs on this computer.
pub const LOCAL: &str = "local";
/// The server this app runs inside WSL on Windows.
pub const WSL: &str = "wsl";
/// How long a clean stop may take, for `rune::App::on_quit_cleanup`.
pub const QUIT_LIMIT: Duration = Duration::from_secs(8);

pub fn register(app: &mut App) {
    let home = paths::Home::find();
    app.insert(Backend::new(home));
    app.fill(Slot::Overlay("backend"), view::overlay);
    state::start(app);
}

/// Every environment this app knows, connected or not: the local one first, then as added.
pub fn connections(app: &App) -> impl Iterator<Item = &ConnectionInfo> {
    app.try_get::<Backend>().into_iter().flat_map(|it| &it.entries).map(|entry| &entry.info)
}

pub fn connection<'a>(app: &'a App, id: &str) -> Option<&'a ConnectionInfo> {
    connections(app)
        .find(|info| &*info.id == id)
        .or_else(|| connections(app).find(|info| info.environment.as_deref() == Some(id)))
}

/// The server process behind [`LOCAL`] or [`WSL`]. `None` for servers this app does not run.
pub fn server<'a>(app: &'a App, id: &str) -> Option<&'a ServerStatus> {
    Some(&app.get::<Backend>().entry(id)?.server.as_ref()?.status)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerLog {
    /// Holds the output of runs that failed.
    pub path: PathBuf,
    /// Where the server keeps its own detailed logs too.
    pub folder: PathBuf,
    /// What the current run printed last.
    pub output: String,
}

pub fn server_log(app: &App, id: &str) -> Option<ServerLog> {
    let backend = app.get::<Backend>();
    let running = backend.entry(id)?.server.as_ref()?;
    Some(ServerLog {
        path: running.process.log().clone(),
        folder: backend.home.as_ref().ok()?.logs(),
        output: running.process.output(),
    })
}

/// The last lines of the server log on an SSH host.
pub fn remote_log(
    app: &App,
    id: &str,
    done: impl FnOnce(&mut App, &mut Tx, Result<String, Message>) + Send + 'static,
) {
    let backend = app.get::<Backend>();
    let Some(ConnectionKind::Ssh(target)) = backend.entry(id).map(|entry| &entry.info.kind) else {
        return;
    };
    let (target, passwords) = (target.clone(), backend.passwords.clone());
    state::background(app, move || passwords.log_tail(&target), done);
}

/// Tries to connect now instead of waiting out the delay. An open connection is checked instead.
pub fn retry(app: &mut App, tx: &mut Tx, id: &str) {
    let stopped = server(app, id).is_some_and(|server| server.phase == ServerPhase::Stopped);
    if stopped {
        restart_server(app, tx, id);
    } else if let Some(connection) = app.get::<Backend>().entry(id).and_then(|e| e.worker()) {
        connection.retry();
    }
}

/// Call when the computer wakes up, the network changes or the window comes to the front: waiting
/// tries run now, and open sockets have to prove they still work.
pub fn wake(app: &App) {
    for connection in app.get::<Backend>().entries.iter().filter_map(state::Entry::worker) {
        connection.check();
    }
}

/// Connects or disconnects an environment and remembers the choice. For [`LOCAL`] and [`WSL`] it
/// also starts or stops the server.
pub fn set_enabled(app: &mut App, tx: &mut Tx, id: &str, enabled: bool) {
    state::set_enabled(app, tx, id, enabled);
}

/// Stops the server this app runs and starts it again, or starts one that had given up.
pub fn restart_server(app: &mut App, tx: &mut Tx, id: &str) {
    own_server::restart_server(app, tx, id);
}

/// Forgets a saved environment and its token. The local server can only be turned off.
pub fn remove(app: &mut App, tx: &mut Tx, id: &str) {
    state::remove(app, tx, id);
}

/// Redeems a pairing code, saves the environment and connects to it. `done` gets its id.
pub fn pair(
    app: &App,
    target: PairingTarget,
    done: impl FnOnce(&mut App, &mut Tx, Result<EnvironmentId, Failure>) + Send + 'static,
) {
    let secrets = app.get::<Backend>().secrets.clone();
    let redeem = move || {
        let secrets = secrets.as_ref().map_err(|error| state::no_home(error))?;
        target.redeem(secrets)
    };
    state::background(app, redeem, |app, tx, saved| {
        let result = saved.and_then(|saved| state::save(app, tx, saved));
        done(app, tx, result);
    });
}

/// Points a paired environment at a new address. It must be the same install; the label and token
/// stay.
pub fn update_address(
    app: &App,
    id: &str,
    address: &str,
    done: impl FnOnce(&mut App, &mut Tx, Result<(), Failure>) + Send + 'static,
) {
    state::update_address(app, id, address, done);
}

/// Hosts to offer from `~/.ssh/config` and `known_hosts`.
pub fn ssh_hosts(app: &App, done: impl FnOnce(&mut App, &mut Tx, Vec<SshHost>) + Send + 'static) {
    let read = || std::env::home_dir().map(|home| ssh::config::discover(&home)).unwrap_or_default();
    state::background(app, read, done);
}

/// Starts or finds the server on an SSH host, pairs with it, saves it and connects. This can take
/// minutes the first time, and may ask for a password.
pub fn add_ssh(
    app: &App,
    target: SshTarget,
    done: impl FnOnce(&mut App, &mut Tx, Result<EnvironmentId, Failure>) + Send + 'static,
) {
    state::add_ssh(app, target, done);
}

/// Adds an environment reached some other way, such as T3 Connect. It lasts until [`remove`] or
/// quit: whoever adds it saves it. An id that exists is replaced.
pub fn add_connector(
    app: &mut App,
    tx: &mut Tx,
    id: &str,
    label: &str,
    connector: Box<dyn Connector>,
) {
    state::add_connector(app, tx, id, label, connector);
}

/// How the local server runs. Shared with the Electron app.
pub fn settings(app: &App) -> &DesktopSettings {
    &app.get::<Backend>().settings
}

/// Saves the change and restarts the server when it affects it.
pub fn update_settings(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut DesktopSettings)) {
    own_server::update_settings(app, tx, change);
}

/// The WSL distros on this computer, or why there are none to list.
pub fn wsl_distros(
    app: &App,
    done: impl FnOnce(&mut App, &mut Tx, Result<Vec<WslDistro>, Message>) + Send + 'static,
) {
    state::background(app, wsl::distros, done);
}

/// Closes every connection and stops the servers this app started. Returns at once; wait on the
/// result off the UI thread.
pub fn shutdown(app: &mut App) -> Shutdown {
    state::shutdown(app)
}

/// [`shutdown`] in the shape `rune::App::on_quit_cleanup` takes.
pub fn quit(app: &mut App, cleanup: QuitCleanup, _: &mut Tx) {
    let shutdown = shutdown(app);
    std::thread::spawn(move || {
        shutdown.wait();
        cleanup.finish();
    });
}
