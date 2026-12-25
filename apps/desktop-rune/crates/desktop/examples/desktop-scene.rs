//! The parts around the window over a plain page, with the app's own wiring:
//! `T3_URL=http://127.0.0.1:9 T3_TOKEN=x cargo run -p t3-desktop --example desktop-scene -- --snap out.png`.
//! `SCENE=news` runs against a stand-in server in this process whose thread finishes, fails and
//! then asks for approval. It needs `--realtime`. Answers given to it are printed as `COMMAND ..`,
//! so run it without `--snap` to try the buttons of a system notification.

use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use rune::{AppSpec, Cx, El, KeyEvent, TextEdit, Tx, col, text};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Navigate};
use t3_core::{App, Environment, Route};
use t3_ui::font;
use tungstenite::{Message, WebSocket};

const AT: &str = "2026-01-01T09:00:00.000Z";

struct Scene(TextEdit);

fn main() {
    // Otherwise this page would start a server of its own.
    assert!(std::env::var_os("T3_URL").is_some(), "set T3_URL and T3_TOKEN, to a dead port too");
    let app = rune::App::new(AppSpec::new("Desktop", (900.0, 620.0), App::default, view));
    let app =
        t3_desktop::configure(app).on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            app.on_key.is_some_and(|f| f(app, key, tx))
        });
    let handle = app.handle();
    app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        setup(&mut app);
        app
    })
    .run();
}

fn setup(app: &mut App) {
    t3_store::register(app);
    t3_prefs::register(app);
    t3_ui::register(app);
    t3_backend::register(app);
    t3_sidebar_chrome::register(app);
    t3_desktop::register(app);
    app.insert(Scene(TextEdit::default()));
    app.on::<Navigate>(|_, _, page| eprintln!("PAGE {:?}", page.0));
    if std::env::var("SCENE").is_ok_and(|scene| scene == "news") {
        connect(app);
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let input = t3_ui::text_area(&app.get::<Scene>().0, "Message", 1, 5)
        .on_edit(|app: &mut App| &mut app.get_mut::<Scene>().0)
        .build(&app.kit)
        .key("composer");
    let page = col()
        .w_full()
        .h_full()
        .fill(app.colors.canvas)
        .padding(24.0)
        .gap(16.0)
        .justify_end()
        .child(text(format!("{:?}", app.route)).font(font::BODY).color(app.colors.text))
        .child(input);
    app.compose(page, cx)
}

fn connect(app: &mut App) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        serve(tungstenite::accept(stream).expect("a WebSocket"));
    });
    let environment = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client: t3_rpc::Client::connect(&url, |_| {}).expect("the stand-in server is up"),
    };
    app.environments.insert("stand-in".into(), environment);
    let handle = app.handle.clone().expect("a handle");
    handle.update(|app: &mut App, tx: &mut Tx| {
        t3_prefs::client::update(app, tx, |settings| settings.in_app_notifications_enabled = true);
        app.emit(tx, Connected("stand-in".into()));
        app.emit(tx, Navigate(Route::Home));
    });
}

fn serve(mut socket: WebSocket<TcpStream>) {
    while let Ok(message) = socket.read() {
        let Message::Text(frame) = message else { continue };
        let request: Value = serde_json::from_str(&frame).expect("JSON");
        if request["tag"] == "orchestration.dispatchCommand" {
            eprintln!("COMMAND {}", request["payload"]);
            continue;
        }
        let asks = request["tag"] == "orchestration.subscribeThread";
        if !asks && request["tag"] != "orchestration.subscribeShell" {
            continue;
        }
        let mut send = |value: Value| {
            let chunk = json!({ "_tag": "Chunk", "requestId": request["id"], "values": [value] });
            socket.send(Message::text(chunk.to_string())).expect("the app listens");
        };
        if asks {
            let shown =
                json!({ "snapshotSequence": 9, "kind": "snapshot", "projection": asking() });
            send(shown);
            continue;
        }
        let threads = json!([thread("running", None, false)]);
        let snapshot = json!({ "snapshotSequence": 1, "projects": [], "threads": threads });
        send(json!({ "kind": "snapshot", "snapshot": snapshot }));
        let news = [
            thread("completed", Some("2026-01-01T09:01:00.000Z"), false),
            thread("running", None, false),
            thread("failed", Some("2026-01-01T09:02:00.000Z"), false),
            thread("running", None, true),
        ];
        for (at, thread) in news.into_iter().enumerate() {
            std::thread::sleep(Duration::from_millis(1000));
            send(
                json!({ "kind": "thread.updated", "location": "active", "sequence": at + 2, "thread": thread }),
            );
        }
    }
}

fn thread(status: &str, completed_at: Option<&str>, asks: bool) -> Value {
    let request = json!({ "id": "r1", "kind": "command", "createdAt": AT });
    json!({
        "id": "one", "projectId": "p", "createdAt": AT, "updatedAt": AT, "status": status,
        "title": "Fix the billing export", "latestRunId": completed_at.unwrap_or("now"),
        "latestRunCompletedAt": completed_at,
        "modelSelection": { "instanceId": "codex", "model": "gpt" },
        "lineage": { "rootThreadId": "one" },
        "pendingRuntimeRequest": asks.then_some(request),
    })
}

/// The whole thread, at its approval.
fn asking() -> Value {
    let item = json!({
        "id": "i1", "threadId": "one", "runId": "now", "type": "approval_request",
        "status": "waiting", "ordinal": 1, "createdAt": AT, "updatedAt": AT, "requestId": "r1",
        "requestKind": "command", "prompt": "bun run export:billing --month december",
    });
    let request = json!({
        "id": "r1", "nodeId": "n1", "kind": "command", "status": "pending", "createdAt": AT,
        "responseCapability": { "type": "live" },
    });
    json!({
        "thread": thread("running", None, true), "updatedAt": AT, "runtimeRequests": [request],
        "visibleTurnItems": [{ "item": item }],
    })
}
