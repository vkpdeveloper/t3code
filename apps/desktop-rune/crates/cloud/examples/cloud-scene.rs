//! The account over a made-up Clerk and relay on this machine:
//! `cargo run -p t3-cloud --example cloud-scene -- --realtime --at 1.5 --snap out.png`.
//!
//! `SCENE=sign-in|browser|profile|devices|connect|chat|setup|rows|sidebar|link` picks what opens,
//! `FAKE=empty,hosts,pro,full,broken,slow` changes what the relay says. Under
//! `scripts/test-server.sh` the throwaway server is this app's own (`SCENE=setup`, `link`) or one
//! reached through the relay (`SCENE=reach`).

mod fake;

use std::time::Duration;

use rune::credentials::Credentials;
use rune::{Cx, El, Tx, col, el, row, text};
use t3_cloud::{AccountChanged, AccountPage, LinkLoaded, LinkSettled, LinkWish, Status};
use t3_core::session::Session;
use t3_core::{App, Environment, intent};

fn main() {
    t3_core::demo::run("T3 Connect", (1100.0, 780.0), setup, view);
}

fn scene() -> String {
    std::env::var("SCENE").unwrap_or_else(|_| "rows".into())
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("cloud-scene-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);

    let config = fake::start();
    let store = Credentials::memory();
    if !matches!(scene().as_str(), "sign-in" | "browser" | "setup") {
        let service = format!("codes.t3.connect/{}", config.clerk.trim_start_matches("http://"));
        store
            .write_account(&service, "clerk-client", fake::SAVED.as_bytes())
            .expect("memory always takes it");
    }
    t3_cloud::register_with(app, Some(config), store);
    // Last, so its questions and toasts draw above this crate's dialogs.
    t3_ui::register(app);
    app.on::<AccountChanged>(|app, tx, changed| {
        let who = t3_cloud::account(app).map(|account| account.name.clone());
        eprintln!("app: account is {who:?}, fresh {}", changed.fresh);
        if who.is_some() {
            opened(app, tx);
        }
    });
    app.on::<intent::Connected>(|app, tx, intent::Connected(id)| {
        eprintln!("app: connected {id}");
        let id = id.clone();
        app.call(&id.clone(), "server.getConfig", serde_json::json!({}), |_, _, result| {
            eprintln!("app: server.getConfig answered, ok {}", result.is_ok());
        });
        if t3_cloud::phase(app, &id).is_some() {
            t3_cloud::load_link(app, &id);
        }
        tx.animated();
    });
    app.on::<intent::Disconnected>(|_, _, intent::Disconnected(id)| {
        eprintln!("app: disconnected {id}");
    });
    app.on::<LinkLoaded>(|app, tx, LinkLoaded(id)| {
        let (state, error) = (t3_cloud::link_state(app, id), t3_cloud::link_error(app, id));
        eprintln!("app: link {state:?} error {error:?} may link {}", t3_cloud::can_link(app, id));
        if scene() == "link" && !t3_cloud::is_link_busy(app, id) && error.is_none() {
            let wish = LinkWish { tunnel: false, publish: true, hold_webhooks: None };
            t3_cloud::set_link(app, tx, id, wish);
        }
    });
    app.on::<LinkSettled>(|app, _, settled| {
        eprintln!("app: {settled:?} {:?}", t3_cloud::link_error(app, &settled.environment));
    });
}

fn opened(app: &mut App, tx: &mut Tx) {
    match scene().as_str() {
        "profile" => t3_cloud::open_account(app, tx, AccountPage::Profile),
        "devices" => t3_cloud::open_account(app, tx, AccountPage::Devices),
        "connect" => t3_cloud::open_account(app, tx, AccountPage::Connect),
        "chat" => t3_cloud::open_account(app, tx, AccountPage::Chat),
        "rows" | "reach" => t3_cloud::check_environments(app, tx),
        "link" => own_server(app, tx),
        _ => {}
    }
}

/// Connects the throwaway server the ordinary way, as the one on this machine.
fn own_server(app: &mut App, tx: &mut Tx) {
    let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) else { return };
    let mut reply = ureq::get(format!("{url}/.well-known/t3/environment")).call().unwrap();
    let about: serde_json::Value = reply.body_mut().read_json().unwrap();
    let id: t3_core::EnvironmentId = about["environmentId"].as_str().unwrap().into();
    let session = Session::sign_in(&url, &token).unwrap();
    let client = session.connect(|why| eprintln!("app: own server closed {why}")).unwrap();
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Mine".into(), http_base: url, access_token, client };
    app.environments.insert(id.clone(), environment);
    if scene() == "link" {
        t3_cloud::load_link(app, &id);
    }
    app.emit(tx, intent::Connected(id));
}

fn act(app: &mut App, tx: &mut Tx) {
    match scene().as_str() {
        "sign-in" => t3_cloud::open_sign_in(app, tx),
        "browser" => {
            t3_cloud::open_sign_in(app, tx);
            t3_ui::after(app, Duration::from_secs(4), come_back);
        }
        "setup" => {
            own_server(app, tx);
            t3_cloud::open_sign_in(app, tx);
        }
        _ => {}
    }
}

/// Stands for the link the system hands over after a browser sign-in.
fn come_back(app: &mut App, tx: &mut Tx) {
    let taken = t3_cloud::receive_link(app, tx, "t3code-dev://app/?rotating_token_nonce=good");
    eprintln!("app: link taken {taken}");
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let foot = t3_cloud::sidebar_account(app).or_else(|| t3_cloud::sidebar_sign_in(app));
    let status = match t3_cloud::status(app) {
        Status::SignedIn(_) => "signed in",
        Status::SignedOut => "signed out",
        Status::Loading => "loading",
        Status::LoadFailed(_) => "failed",
    };
    let side = col()
        .w(240.0)
        .h_full()
        .padding(12.0)
        .border_sides([0.0, 1.0, 0.0, 0.0], app.colors.hairline)
        .child(text(status).color(app.colors.text_faint))
        .child(el().grow(1.0))
        .children(foot);
    let mut main = col().grow(1.0).w(0.0).padding(32.0).gap(16.0);
    if t3_cloud::account(app).is_some() {
        main = main.child(t3_cloud::connect_rows(app)).children(t3_cloud::tunnel_meter(app));
    }
    row().w_full().h_full().on_mount(act).child(side).child(main)
}
