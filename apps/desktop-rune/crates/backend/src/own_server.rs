//! The servers this app runs: on this computer, and inside WSL.

use std::sync::{Arc, Mutex, PoisonError};

use rune::Tx;
use t3_core::App;

use crate::connection::ConnectionStatus;
use crate::connectors::{Credential, OwnServer, attached_server};
use crate::paths::{Bundle, Home};
use crate::server::launch::Local;
use crate::server::{Server, ServerPhase, ServerStatus, Spec};
use crate::settings::DesktopSettings;
use crate::state::{
    Backend, Changed, ConnectionInfo, ConnectionKind, Running, add_entry, disconnected, info,
    set_enabled,
};
use crate::wsl::{self, Wsl};
use crate::{LOCAL, WSL};

/// Adds the entry for a server this app runs, and runs it when `enabled`.
pub fn add_own_server(app: &mut App, id: &str, kind: ConnectionKind, label: &str, enabled: bool) {
    let info = info(id, kind, label, None, enabled);
    // The connection waits, turned off, until the server answers.
    let waiting = ConnectionInfo { enabled: false, ..info };
    let address = Arc::new(Mutex::new(None));
    let connector = OwnServer {
        address: Arc::clone(&address),
        credential: Credential::Secret(app.get::<Backend>().secret.clone()),
        token: None,
    };
    add_entry(app, waiting, Some(Box::new(connector)));
    let entry = app.get_mut::<Backend>().entry_mut(id).expect("it was just added");
    (entry.address, entry.info.enabled) = (address, enabled);
    if enabled {
        start_server(app, id);
    }
}

pub fn start_server(app: &mut App, id: &str) {
    let Some(handle) = app.handle.clone() else { return };
    let backend = app.get_mut::<Backend>();
    let home = match &backend.home {
        Ok(home) => home.clone(),
        // `prepare` refuses this home again, which is how the reason reaches the user.
        Err(_) => Home::at(std::env::var_os("T3CODE_RUNE_HOME").unwrap_or_default()),
    };
    backend.serial += 1;
    let (secret, bundle) = (backend.secret.clone(), Bundle::find());
    let shared = Arc::clone(&backend.server_settings);
    let read = move || shared.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let spec = if id == WSL {
        let mut server = Wsl { home: home.clone(), bundle, distro: None, secret, port: 0 };
        let distro = read().wsl_distro;
        Spec {
            instance: format!("wsl-{}", distro.as_deref().unwrap_or("default")),
            home,
            prepare: Box::new(move |_| {
                server.distro = read().wsl_distro;
                server.prepare()
            }),
            leaves_orphans: false,
        }
    } else {
        let settings = read();
        let mut server =
            Local { home: home.clone(), bundle, settings, secret, port: None, node: None };
        Spec {
            instance: "primary".into(),
            home,
            prepare: Box::new(move |cancelled| {
                server.settings = read();
                server.prepare(cancelled)
            }),
            leaves_orphans: true,
        }
    };
    let Some(entry) = backend.entry_mut(id) else { return };
    let (id, serial) = (Arc::clone(&entry.info.id), entry.serial);
    let process = Server::start(spec, move |status| {
        let id = Arc::clone(&id);
        handle.update(move |app: &mut App, tx: &mut Tx| on_server(app, tx, &id, serial, status));
    });
    entry.server = Some(Running { process, status: ServerStatus::default() });
}

fn on_server(app: &mut App, tx: &mut Tx, id: &str, serial: u64, status: ServerStatus) {
    let Some(entry) = app.get_mut::<Backend>().entry_mut(id).filter(|e| e.serial == serial) else {
        return;
    };
    let Some(running) = &mut entry.server else { return };
    let before = std::mem::replace(&mut running.status, status.clone());
    let was_ready = before.phase == ServerPhase::Ready;
    let is_ready = status.phase == ServerPhase::Ready;
    if is_ready != was_ready {
        let address = status.http_base.clone().filter(|_| is_ready);
        entry.info.address.clone_from(&address);
        *entry.address.lock().unwrap_or_else(PoisonError::into_inner) = address;
        if let Some(connection) = &entry.connection {
            connection.enable(is_ready);
        }
    }
    entry.settle();
    crate::view::on_server(app, tx, &before);
    app.emit(tx, Changed);
}

pub fn stop_server(app: &mut App, tx: &mut Tx, id: &str) {
    let Some(entry) = app.get_mut::<Backend>().entry_mut(id) else { return };
    if let Some(connection) = &entry.connection {
        connection.enable(false);
    }
    entry.info.address = None;
    // Dropping it stops the process on its own thread.
    entry.server = None;
    entry.status = ConnectionStatus::default();
    entry.settle();
    if let Some(environment) = entry.info.environment.clone() {
        disconnected(app, tx, id, &environment);
    }
}

pub fn restart_server(app: &mut App, tx: &mut Tx, id: &str) {
    let Some(entry) = app.get::<Backend>().entry(id) else { return };
    if let Some(server) = &entry.server {
        server.process.restart();
    } else if matches!(&*entry.info.id, LOCAL | WSL) && attached_server().is_none() {
        let id = Arc::clone(&entry.info.id);
        set_enabled(app, tx, &id, true);
    }
}

pub fn update_settings(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut DesktopSettings)) {
    let backend = app.get_mut::<Backend>();
    let before = backend.settings.clone();
    change(&mut backend.settings);
    let now = backend.settings.clone();
    if now == before {
        return;
    }
    save_settings(app);
    let changed_local = now.server_exposure_mode != before.server_exposure_mode
        || now.tailscale_serve_enabled != before.tailscale_serve_enabled
        || now.tailscale_serve_port != before.tailscale_serve_port;
    if changed_local && app.get::<Backend>().entry(LOCAL).is_some_and(|e| e.server.is_some()) {
        restart_server(app, tx, LOCAL);
    }
    if now.wsl_distro != before.wsl_distro {
        let label = wsl::label(now.wsl_distro.as_deref(), !now.wsl_only);
        if let Some(entry) = app.get_mut::<Backend>().entry_mut(WSL) {
            entry.info.label = label;
        }
        if app.get::<Backend>().entry(WSL).is_some_and(|e| e.server.is_some()) {
            restart_server(app, tx, WSL);
        }
    }
    app.emit(tx, Changed);
}

pub fn save_settings(app: &App) {
    let backend = app.get::<Backend>();
    let settings = backend.settings.clone();
    *backend.server_settings.lock().unwrap_or_else(PoisonError::into_inner) = settings.clone();
    let Ok(home) = backend.home.clone() else { return };
    backend.write(move || {
        if let Err(error) = settings.save(&home) {
            eprintln!("could not save the desktop settings: {error}");
        }
    });
}
