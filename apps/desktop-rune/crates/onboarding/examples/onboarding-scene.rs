//! First run against a stand-in server in this process:
//! `cargo run -p t3-onboarding --example onboarding-scene -- --realtime --at 2 --snap out.png`.
//! `SCENE` picks what it shows. A first run: the default, `none` (no agent installed),
//! `install`, `sign-in`, `device`, `keys`, `terminal`. Later: `home`, `pair`, `bad-link`, `form`.
//! A server that does not answer: `connecting`, `failing`, `blocked`, `unsupported`,
//! `stuck`, `off`.
//! `T3_MODE=light` turns it light.
//! `live` uses the server at `T3_URL` instead, and `LINK` is the address `pair` opens.

#[path = "../../cloud/examples/fake/mod.rs"]
mod fake;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use rune::credentials::Credentials;
use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_backend::{Blocked, Connector, Failure, LOCAL, Link, Message as Words, OnClose};
use t3_core::intent::Navigate;
use t3_core::{App, Environment, Route, Slot};
use t3_settings_appearance::library;
use tungstenite::{Message, WebSocket};

const HOME: &str = "home-computer";

fn scene() -> String {
    std::env::var("SCENE").unwrap_or_default()
}

fn main() {
    // Without an address the backend would start a real server.
    // SAFETY: no other thread runs yet.
    if scene() != "live" || std::env::var_os("T3_URL").is_none() {
        unsafe {
            std::env::set_var("T3_URL", "http://127.0.0.1:9");
            std::env::set_var("T3_TOKEN", "none");
        }
    }
    t3_core::demo::run("Onboarding", (1100.0, 780.0), setup, view);
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("t3-onboarding-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    t3_settings_appearance::register(app);
    t3_backend::register(app);
    app.on::<Navigate>(|app, tx, to| {
        eprintln!("goes to {:?}", to.0);
        app.route = to.0.clone();
        tx.animated();
    });
    cloud(app);
    t3_onboarding::register(app);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        library::set_mode(app, &mut Tx::default(), library::Mode::Light);
    }
    for id in ["project.add", "chat.newWithoutProject"] {
        app.command(id, |_, _| eprintln!("runs a command"));
    }
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(|app: &mut App, tx: &mut Tx| {
        let link = std::env::var("LINK")
            .unwrap_or_else(|_| "https://studio.example.ts.net/pair#token=ABCD-1234".into());
        match scene().as_str() {
            "pair" => t3_onboarding::open_pair_link(app, tx, &link),
            "bad-link" => t3_onboarding::open_pair_link(app, tx, "https://studio.example.ts.net/"),
            "off" => t3_backend::set_enabled(app, tx, LOCAL, false),
            _ => {}
        }
        if !["off", "live"].contains(&scene().as_str()) {
            t3_backend::add_connector(app, tx, LOCAL, "Local environment", Box::new(Stub));
        }
        if scene() == "form" {
            app.route = Route::Page("pair");
        }
        if ["home", "off", "pair", "bad-link"].contains(&scene().as_str()) {
            t3_prefs::client::update(app, tx, |settings| {
                settings.onboarding_completed_at = Some("2026-12-01T00:00:00.000Z".into());
            });
        }
    });
    let asks = HashMap::from([
        ("install", "antigravity"),
        ("sign-in", "claudeAgent"),
        ("device", "codex"),
        ("keys", "antigravity"),
        ("terminal", "claudeAgent"),
    ]);
    if let Some(agent) = asks.get(scene().as_str()).copied() {
        t3_ui::after(app, std::time::Duration::from_millis(700), move |app, tx| {
            t3_onboarding::open_setup(app, tx, &HOME.into(), agent);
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

fn view(app: &App, cx: &mut Cx<App>) -> El {
    match &app.route {
        Route::Page(page) => app.slot(&Slot::Page(page), cx).unwrap_or_else(el),
        _ if t3_onboarding::shows_home(app) => t3_onboarding::home(app, cx),
        _ => el(),
    }
}

struct Stub;

impl Connector for Stub {
    fn open(
        &mut self,
        on_close: OnClose,
        _: &mut t3_backend::ConnectionEvents,
    ) -> Result<Link, Failure> {
        let host = |words: &'static str| Words::new(words).with("host", "studio");
        match scene().as_str() {
            "connecting" => loop {
                std::thread::park();
            },
            "failing" => Err(Failure::transient(host(
                "T3 Code on {host} did not answer\nMake sure T3 Code is running on {host}.",
            ))),
            "blocked" => {
                Err(Failure::blocked(Blocked::Configuration, "The server refused the connection."))
            }
            "unsupported" => Err(Failure::blocked(
                Blocked::Unsupported,
                host("This client requires a newer server. Update T3 Code on {host} to connect."),
            )),
            _ => {
                let client = t3_rpc::Client::connect(&serve(), on_close);
                let client =
                    client.map_err(|error| Failure::transient(Words::plain(error.to_string())))?;
                let environment = Environment {
                    label: "Local environment".into(),
                    http_base: serve_link(),
                    access_token: String::new(),
                    client,
                };
                Ok(Link { id: HOME.into(), environment })
            }
        }
    }
}

/// Answers what T3 Connect asks this computer. `LINK_STATE` is `on`, `cut-off`, or not shared.
fn serve_link() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    let kind = std::env::var("LINK_STATE").unwrap_or_default();
    let on = !kind.is_empty();
    let reach = if kind == "on" { "reachable" } else { "unreachable" };
    let state = json!({ "linked": on, "cloudUserId": on.then_some("user_1"),
        "managedTunnelActive": on,
        "reachability": on.then(|| json!({ "status": reach })) });
    let session = json!({ "scopes": ["relay:read", "relay:write", "relay:configure"] });
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut head = [0; 4096];
            let read = stream.read(&mut head).unwrap_or(0);
            let is_state = String::from_utf8_lossy(&head[..read]).contains("link-state");
            let body = if is_state { &state } else { &session }.to_string();
            let length = body.len();
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
            let _ = write!(stream, "{head}\r\ncontent-length: {length}\r\n\r\n{body}");
        }
    });
    url
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        let mut feeds = HashMap::new();
        while let Ok(message) = socket.read() {
            let Message::Text(frame) = message else { continue };
            let request: Value = serde_json::from_str(&frame).expect("JSON");
            if request["_tag"] == "Request" {
                answer(&mut socket, &request, &mut feeds);
            }
        }
    });
    url
}

/// `feeds` holds the open sign-in and install subscriptions by method and agent.
fn answer(socket: &mut WebSocket<TcpStream>, request: &Value, feeds: &mut HashMap<String, Value>) {
    let (id, input) = (&request["id"], &request["payload"]);
    let mut send = |message: Value| drop(socket.send(Message::text(message.to_string())));
    let push =
        |id: &Value, value: Value| json!({ "_tag": "Chunk", "requestId": id, "values": [value] });
    let chunk = |value: Value| push(id, value);
    let exit = |value: Value| json!({ "_tag": "Exit", "requestId": id, "exit": { "_tag": "Success", "value": value } });
    let agent = input["instanceId"].as_str().unwrap_or_default();
    match request["tag"].as_str().unwrap_or_default() {
        "subscribeServerConfig" => {
            send(chunk(json!({ "version": 1, "type": "snapshot", "config": config() })));
        }
        "subscribeServerLifecycle" if scene() != "stuck" => {
            send(chunk(json!({ "version": 1, "sequence": 1, "type": "welcome",
                "payload": { "cwd": "/home/dev" } })));
        }
        "orchestration.subscribeShell" => send(chunk(json!({ "kind": "snapshot",
            "snapshot": { "snapshotSequence": 1, "projects": [], "threads": [] } }))),
        "agentSessions.scan" => send(exit(json!({ "candidates": candidates() }))),
        tag @ ("provider.install.subscribe" | "provider.auth.subscribe") => {
            let kind = tag.trim_end_matches(".subscribe");
            feeds.insert(format!("{kind} {agent}"), id.clone());
            send(chunk(json!({ "phase": "idle" })));
        }
        "provider.install.start" => {
            let state = json!({ "operationId": "one", "phase": "downloading",
                "downloadedBytes": 48_000_000, "totalBytes": 112_000_000 });
            send(exit(state.clone()));
            send(push(&feeds[&format!("provider.install {agent}")], state));
        }
        "provider.auth.start" => {
            send(exit(auth(agent)));
            send(push(&feeds[&format!("provider.auth {agent}")], auth(agent)));
        }
        "provider.auth.complete" => send(exit(json!({ "phase": "verifying", "flowId": "flow" }))),
        "server.refreshProviders" => send(exit(json!({ "providers": providers() }))),
        tag => eprintln!("Not answered: {tag} {input}"),
    }
}

fn auth(agent: &str) -> Value {
    let interaction = match agent {
        "codex" => json!({ "type": "deviceCode", "url": "https://auth.openai.com/codex/device",
            "userCode": "WXYZ-12345" }),
        "claudeAgent" => json!({ "type": "browser", "id": "one", "acceptsCallback": true,
            "url": "https://claude.ai/oauth/authorize?code=true" }),
        "antigravity" => json!({ "type": "credentials", "id": "one", "fields": [
            { "name": "account", "label": "Account ID" },
            { "name": "key", "label": "API key", "secret": true }] }),
        _ => Value::Null,
    };
    json!({ "phase": "waiting", "flowId": "flow", "interaction": interaction })
}

fn config() -> Value {
    let on = |driver: &str| json!({ "driver": driver, "enabled": true });
    json!({
        "environment": { "capabilities": {} },
        "scratchWorkspaceRoot": "/home/dev/.t3/scratch",
        "providers": providers(),
        "settings": { "providerInstances": {
            "claudeAgent": on("claudeAgent"), "codex": on("codex"),
            "antigravity": on("antigravity"), "opencode": on("opencode"), "cursor": on("cursor"),
        } },
        "keybindings": [],
    })
}

fn providers() -> Value {
    let one = |id: &str, installed: bool, status: &str, auth: Value, setup: Value| {
        json!({ "instanceId": id, "driver": id, "enabled": true, "installed": installed,
            "status": status, "auth": auth, "setup": setup, "models": [] })
    };
    let out = || json!({ "status": "unauthenticated" });
    let can = || json!({ "canInstall": true, "canAuthenticate": true });
    let (none, terminal) = (scene() == "none", scene() == "terminal");
    let codex = if none || scene() == "device" {
        one("codex", !none, "error", out(), can())
    } else {
        one(
            "codex",
            true,
            "ready",
            json!({ "status": "authenticated", "label": "ChatGPT Plus" }),
            can(),
        )
    };
    json!([
        one("claudeAgent", !none, "error", out(), if terminal { Value::Null } else { can() }),
        codex,
        one("antigravity", scene() == "keys", "error", out(), can()),
        one("opencode", !none, "error", out(), can()),
        one("cursor", !none, "error", out(), Value::Null),
        one("kiro", false, "error", out(), can()),
        one("pi", false, "error", out(), can()),
        one("muse", false, "error", out(), can()),
    ])
}

fn candidates() -> Value {
    if scene() == "none" {
        return json!([]);
    }
    let days_ago = |days: i64| {
        let now = i64::try_from(std::time::UNIX_EPOCH.elapsed().expect("a clock").as_millis());
        t3_store::Timestamp(now.expect("this century") - days * 86_400_000).to_iso()
    };
    let one = |name: &str, sources: Value, threads: u64, days: i64, remote: Option<&str>| {
        json!({ "path": format!("/home/dev/{name}"), "title": name, "projectId": null,
            "sources": sources, "threadCount": threads, "lastActiveAt": days_ago(days),
            "git": remote.map(|it| json!({ "remoteKey": format!("github.com/{it}"), "repository": it })) })
    };
    json!([
        one("atlas", json!(["claudeAgent", "codex"]), 42, 0, Some("acme/atlas")),
        one("atlas-search", json!(["claudeAgent"]), 8, 2, Some("acme/atlas")),
        one("billing", json!(["codex"]), 17, 3, Some("acme/billing")),
        one(
            "a-prototype-with-a-very-long-folder-name-that-has-to-fit-somewhere",
            json!(["codex"]),
            6,
            9,
            None
        ),
        one("notes", json!(["claudeAgent"]), 1, 60, None),
        one("old-site", json!(["claudeAgent"]), 2, 190, Some("acme/site")),
    ])
}
