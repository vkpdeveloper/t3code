//! How other devices reach the server this app runs. Changing it restarts that server.

use rune::{El, TextEdit, Tx};
use t3_backend::LOCAL;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, Confirm, Dialog, FieldSize, SettingsRow, Toggle};

use super::live::Env;
use super::state;
use crate::{machine, share};

const SETUP: &str = "tailscale-setup";
const PORTS: &str = "Enter a port from 1 to 65535.";

/// The network rows, for the environment on the server this app started.
pub fn rows(app: &App, env: &Env) -> Vec<El> {
    let local = t3_backend::connection(app, LOCAL).and_then(|info| info.environment.as_ref());
    if local != Some(&env.id) || t3_backend::server(app, LOCAL).is_none() {
        return Vec::new();
    }
    vec![network(app, env), tailscale(app)]
}

fn network(app: &App, env: &Env) -> El {
    let on = t3_backend::settings(app).is_on_network();
    let denied = machine::policy_denies(app, &env.id, "remoteClients").filter(|_| !on);
    let words = if !on {
        t(app, "Only this machine can connect, plus your own devices when T3 Connect is on.", &[])
    } else {
        let ways = share::ways(app, &env.id, "");
        match ways.iter().find(|way| way.origin.starts_with("http:")) {
            Some(way) => t(app, "Reachable at {url}", &[("url", way.origin.as_str().into())]),
            None => t(app, "Exposed on all interfaces.", &[]),
        }
    };
    let switch = Toggle::new("network-access-switch", t(app, "Enable network access", &[]), on)
        .on_change(|app, on, tx| ask_network(app, tx, on))
        .switch(app);
    SettingsRow::new("network-access", t(app, "Network access", &[]))
        .description(words)
        .locked(denied)
        .control(switch)
        .build(app)
}

fn ask_network(app: &mut App, tx: &mut Tx, on: bool) {
    let (title, words, action) = if on {
        (
            "Enable network access?",
            "Let your other devices connect to T3 Code over the network. Pair devices to give them access. The local server will restart.",
            "Restart and enable",
        )
    } else {
        (
            "Disable network access?",
            "Devices connected over your local network will disconnect. Existing tunnels, such as T3 Connect or Tailscale HTTPS, keep working. The local server will restart.",
            "Restart and disable",
        )
    };
    let question = Confirm::new(t(app, title, &[]))
        .body(t(app, words, &[]))
        .action(t(app, action, &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .on_confirm(move |app, tx| {
            let mode = if on { "network-accessible" } else { "local-only" };
            t3_backend::update_settings(app, tx, |settings| {
                settings.server_exposure_mode = mode.to_owned();
            });
            tx.animated();
        });
    t3_ui::confirm(app, tx, question);
}

fn tailscale(app: &App) -> El {
    let on = t3_backend::settings(app).tailscale_serve_enabled;
    let words = "Use Tailscale Serve to expose this backend through a MagicDNS HTTPS URL.";
    let switch = Toggle::new("tailscale-https-switch", t(app, "Enable Tailscale HTTPS", &[]), on)
        .on_change(|app, on, tx| {
            if on {
                let port = t3_backend::settings(app).tailscale_serve_port;
                state(app).tailscale_port = TextEdit::new(&port.to_string());
                t3_ui::open(app, tx, SETUP);
            } else {
                ask_tailscale_off(app, tx);
            }
        })
        .switch(app);
    SettingsRow::new("tailscale-https", "Tailscale HTTPS")
        .description(t(app, words, &[]))
        .control(switch)
        .build(app)
}

fn ask_tailscale_off(app: &mut App, tx: &mut Tx) {
    let words = "T3 Code will restart the local backend without Tailscale Serve.";
    let question = Confirm::new(t(app, "Disable Tailscale HTTPS?", &[]))
        .body(t(app, words, &[]))
        .action(t(app, "Restart and disable", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .on_confirm(|app, tx| {
            t3_backend::update_settings(app, tx, |settings| {
                settings.tailscale_serve_enabled = false;
            });
            tx.animated();
        });
    t3_ui::confirm(app, tx, question);
}

fn port(app: &App) -> Option<u16> {
    let typed = app.get::<super::Access>().tailscale_port.text.trim();
    typed.parse().ok().filter(|port| *port > 0)
}

pub fn dialog(app: &App) {
    Dialog::new(SETUP, t(app, "Set up Tailscale HTTPS?", &[])).width(448.0).build(app, |dialog| {
        let words = "T3 Code will restart the local backend with Tailscale Serve enabled and ask Tailscale to proxy HTTPS traffic to this backend.";
        let label = t(app, "HTTPS port", &[]);
        let edit = &app.get::<super::Access>().tailscale_port;
        let wrong = (!edit.text.is_empty() && port(app).is_none()).then(|| t(app, PORTS, &[]));
        let field = t3_ui::input(edit, label.clone(), FieldSize::Md)
            .invalid(wrong.is_some())
            .autofocus()
            .on_edit(|app: &mut App| &mut state(app).tailscale_port)
            .on_submit(set_up)
            .build(&app.kit)
            .key("tailscale-port");
        let enable = Button::new(t(app, "Enable", &[]))
            .key("tailscale-enable")
            .primary()
            .disabled(port(app).is_none())
            .on_press(set_up);
        dialog
            .description(t(app, words, &[]))
            .child(t3_ui::labelled(app, label, field, wrong.as_deref()))
            .cancel(t(app, "Cancel", &[]))
            .action(enable)
    });
}

fn set_up(app: &mut App, tx: &mut Tx) {
    let Some(port) = port(app) else { return };
    t3_ui::close(app, tx, SETUP);
    t3_backend::update_settings(app, tx, |settings| {
        settings.tailscale_serve_enabled = true;
        settings.tailscale_serve_port = port;
    });
    tx.animated();
}
