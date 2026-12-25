//! The "Share with guest" dialog on a stand-in server that makes a link:
//! `cargo run -p t3-guest-share --example guest-share-scene`. `SCENE=shared` shows a shared thread's
//! line in the header, with and without room, and the messages that wait.

use std::net::TcpListener;

use rune::{Cx, El, col};
use serde_json::{Value, json};
use t3_core::{App, Environment, Route, demo, intent};
use t3_rpc::Client;
use tungstenite::Message;

fn main() {
    demo::run("Guest link", (900.0, 600.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let page = col().w_full().h_full().padding(24.0).gap(24.0);
    let Route::Thread(thread) = &app.route else { return page };
    let wide = t3_guest_share::indicator(app, cx, thread, false);
    let compact = t3_guest_share::indicator(app, cx, thread, true);
    page.child(col().key("wide").children(wide))
        .child(col().key("compact").children(compact))
        .children(t3_guest_share::waiting(app, thread))
}

fn setup(app: &mut App) {
    t3_store::register(app);
    let name = format!("guest-share-scene-{}", std::process::id());
    t3_prefs::register_in(app, &std::env::temp_dir().join(name));
    t3_ui::register(app);
    t3_guest_share::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    let thread = t3_store::fixtures::fill(app).long;
    let environment = Environment {
        label: "Studio".into(),
        http_base: "http://127.0.0.1:1".into(),
        access_token: String::new(),
        client: server(),
    };
    app.environments.insert(thread.environment.clone(), environment);
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx| {
        if std::env::var("SCENE").is_ok_and(|scene| scene == "shared") {
            app.emit(tx, intent::Connected(thread.environment.clone()));
            t3_store::open_thread(app, &thread);
            app.route = Route::Thread(thread);
        } else {
            t3_guest_share::open(app, tx, &thread);
        }
    });
}

fn server() -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!("ws://{}/ws?wsTicket=t", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("the client");
        let mut socket = tungstenite::accept(stream).expect("a socket");
        while let Ok(message) = socket.read() {
            let Message::Text(text) = message else { continue };
            let request: Value = serde_json::from_str(&text).unwrap_or_default();
            if request["tag"] == "orchestration.subscribeThread" {
                let event = json!({ "kind": "snapshot", "snapshotSequence": 2,
                    "projection": shared(&request["payload"]["threadId"]) });
                let reply =
                    json!({ "_tag": "Chunk", "requestId": request["id"], "values": [event] });
                let _ = socket.send(Message::text(reply.to_string()));
            }
            if request["tag"] != "guestShare.create" {
                continue;
            }
            eprintln!("called {}", request["payload"]);
            let url = "https://studio.example/guest/5f0c1d2e#a-key-only-the-guest-gets-to-see-once";
            let exit = json!({ "_tag": "Success", "value": { "url": url, "share": {} } });
            let reply = json!({ "_tag": "Exit", "requestId": request["id"], "exit": exit });
            let _ = socket.send(Message::text(reply.to_string()));
        }
    });
    Client::connect(&url, |_| {}).expect("a connection")
}

fn shared(thread: &Value) -> Value {
    const AT: &str = "2026-01-05T09:00:00.000Z";
    let message = |id: &str, text: &str| json!({ "id": id, "text": text, "status": "pending" });
    json!({
        "thread": { "id": thread, "projectId": "atlas", "title": "Faster search",
            "createdAt": AT, "updatedAt": AT,
            "modelSelection": { "instanceId": "codex", "model": "gpt-5" },
            "guestShare": { "id": "share", "host": "studio.example", "createdAt": AT,
                "expiresAt": "2099-01-01T00:00:00.000Z", "guestName": "Mira",
                "messages": [
                    message("m1", "Can you try it with the large workspace too?"),
                    message("m2", "The second search still feels slow on my side. It pauses for about a second before the first result shows, and only when the index is cold."),
                ] } },
        "runs": [], "messages": [], "turnItems": [], "visibleTurnItems": [], "updatedAt": AT,
    })
}
