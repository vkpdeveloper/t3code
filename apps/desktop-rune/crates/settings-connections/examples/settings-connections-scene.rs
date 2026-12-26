//! One page on a throwaway server, with a few clients and links to show:
//! `PAGE=access scripts/test-server.sh <this example> --realtime --at 5 --snap out.png`.
//! `OTHER_URL` and `OTHER_TOKEN` name a second throwaway server to pair with, `EMPTY=1` leaves
//! the first as it starts, and `PRETEND=1` shares links on a
//! made-up network address once they are made.

#[path = "../../cloud/examples/fake/mod.rs"]
mod fake;

use rune::credentials::Credentials;
use rune::{Cx, El, ScrollSpec, col, row};
use serde_json::{Value, json};
use t3_core::session::Session;
use t3_core::{App, Route, Slot, demo};

fn main() {
    let width = std::env::var("WIDTH").ok().and_then(|width| width.parse().ok());
    demo::run("Connections", (width.unwrap_or(1100.0), 1000.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Some(Route::Settings(page)) = app.modal else { return col() };
    let page = app.slot(&Slot::Settings(page), cx).unwrap_or_else(col);
    let page = col().w_full().max_w(896.0).padding(24.0).child(page);
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .child(row().w_full().justify_center().child(page.shrink().grow(1.0)))
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-connections-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    let access = std::env::var("PAGE").as_deref() != Ok("connections");
    app.modal = Some(Route::Settings(if access { "access" } else { "connections" }));
    let named =
        |url: &str, token: &str| Some((std::env::var(url).ok()?, std::env::var(token).ok()?));
    let Some((url, token)) = named("T3_URL", "T3_TOKEN") else {
        panic!("run this through scripts/test-server.sh");
    };
    if std::env::var_os("EMPTY").is_none() {
        seed(&url, &token);
    }
    t3_backend::register(app);
    // `APP_VERSION` newer than the servers' makes them ones to update.
    if let Ok(version) = std::env::var("APP_VERSION") {
        t3_server_updates::register_as(app, &version);
    }
    cloud(app);
    t3_settings_connections::register(app);
    if std::env::var_os("PRETEND").is_some() {
        pretend(app);
    }
    if let Some((url, token)) = named("OTHER_URL", "OTHER_TOKEN") {
        let session = Session::sign_in(&url, &token).expect("signs in to the other server");
        let code = invite(&url, &session.access_token, json!({ "label": "Desktop app" }));
        let target = t3_backend::PairingTarget::from_host(&url, &code).expect("an address");
        t3_backend::pair(app, target, |_, _, result| {
            result.expect("pairs with the other server");
        });
    }
}

/// `CLOUD=out` is a T3 Connect made up on this machine, `CLOUD=in` one with somebody signed in.
fn cloud(app: &mut App) {
    let Ok(who) = std::env::var("CLOUD") else { return };
    let config = fake::start();
    let store = Credentials::memory();
    if who == "in" {
        let service = format!("codes.t3.connect/{}", config.clerk.trim_start_matches("http://"));
        let saved = store.write_account(&service, "clerk-client", fake::SAVED.as_bytes());
        saved.expect("memory always takes it");
    }
    t3_cloud::register_with(app, Some(config), store);
}

/// Shows the first server as if it answered on the network. The address is one of those set aside
/// for examples, which lead nowhere, so whatever is sent after this reaches nobody.
fn pretend(app: &App) {
    const ADDRESS: &str = "http://192.0.2.20:8080";
    let handle = app.handle.clone().expect("a running app");
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(12));
        handle.update(move |app: &mut App, tx| {
            for environment in app.environments.values_mut() {
                environment.http_base = ADDRESS.to_owned();
            }
            tx.animated();
        });
    });
}

/// Makes a pairing link and gives its code.
fn invite(url: &str, token: &str, body: Value) -> String {
    let mut reply = ureq::post(format!("{url}/api/auth/pairing-token"))
        .header("authorization", format!("Bearer {token}"))
        .send_json(body)
        .expect("a pairing link");
    let reply: Value = reply.body_mut().read_json().expect("JSON");
    reply["credential"].as_str().expect("a code").to_owned()
}

fn seed(url: &str, token: &str) {
    let session = Session::sign_in(url, token).expect("signs in");
    let own = session.access_token;
    let read = ["orchestration:read", "filesystem:read", "diagnostics:read", "terminal:read"];
    for body in
        [json!({ "label": "Living room iPad" }), json!({ "label": "Wall display", "scopes": read })]
    {
        let code = invite(url, &own, body);
        Session::sign_in(url, &code).expect("another client signs in");
    }
    invite(url, &own, json!({ "label": "Work laptop" }));
}
