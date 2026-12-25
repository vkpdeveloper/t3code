//! The card in its states: `SCENE=secret cargo run -p t3-requests --example requests-scene -- --snap a.png`.
//! Scenes are `asking`, `secret` and `link`, plus `hooks`, `file`, `preview`, `key` and `child`,
//! which run against a stand-in server in this process. It prints what it is sent, and refuses it
//! when `FAIL` is set. `LATE` holds the request back for 1.5 s. Those need `--realtime`.

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

use rune::{Cx, El, TextEdit, Tx, col, el};
use serde_json::{Value, json};
use t3_core::intent::Connected;
use t3_core::{App, Environment, ThreadRef};
use t3_store::Item;
use tungstenite::{Message, WebSocket};

struct Scene {
    thread: ThreadRef,
    items: Vec<Arc<Item>>,
    message: TextEdit,
}

fn main() {
    t3_core::demo::run("Requests", (760.0, 1000.0), setup, view);
}

fn setup(app: &mut App) {
    t3_prefs::register(app);
    t3_ui::register(app);
    t3_store::register(app);
    t3_requests::register(app);
    let shown = t3_store::fixtures::fill(app);
    let scene = std::env::var("SCENE").unwrap_or_default();
    if ["hooks", "file", "preview", "key", "child"].contains(&scene.as_str()) {
        let thread = connect(app, scene);
        app.insert(Scene { thread, items: Vec::new(), message: TextEdit::default() });
        return;
    }
    let items = match scene.as_str() {
        "secret" => vec![
            json!({
                "id": "s1", "type": "secret_request", "label": "STRIPE_API_KEY",
                "reason": "The billing tests call Stripe's test mode, which needs a restricted key.",
                "url": "https://dashboard.stripe.com/test/apikeys", "fields": [],
                "secretStatus": "pending",
            }),
            json!({
                "id": "s2", "type": "secret_request", "label": "Database login", "delivery": "file",
                "reason": "The export runs against the reporting replica.", "secretStatus": "pending",
                "fields": [
                    { "name": "user", "label": "User", "secret": false, "placeholder": "readonly" },
                    { "name": "password", "label": "Password" },
                    { "name": "ca", "label": "Certificate", "optional": true },
                ],
            }),
        ],
        "link" => vec![
            json!({
                "id": "l1", "type": "link_request", "linkStatus": "pending", "hint": "studio",
                "reason": "The iOS build has to run on a Mac, and this machine runs Linux.",
            }),
            json!({
                "id": "l2", "type": "link_request", "linkStatus": "pending",
                "url": "https://studio.tail1234.ts.net/pair", "requestedAccess": "auto",
                "reason": "The build cache lives there.",
            }),
        ],
        _ => Vec::new(),
    };
    let items = items.into_iter().filter_map(item).collect();
    app.insert(Scene { thread: shown.asking, items, message: TextEdit::default() });
}

fn item(mut fields: Value) -> Option<Arc<Item>> {
    fields["threadId"] = "asking".into();
    fields["status"] = "waiting".into();
    Item::from_wire(fields).map(Arc::new)
}

/// Stands where the composer would be until something waits.
fn composer(app: &App) -> El {
    t3_ui::text_area(&app.get::<Scene>().message, "Message", 1, 5)
        .on_edit(|app: &mut App| &mut app.get_mut::<Scene>().message)
        .build(&app.kit)
        .key("composer")
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    let column = col().w_full().max_w(720.0).gap(16.0);
    let content = if scene.items.is_empty() {
        let waiting = t3_requests::waiting(app, &scene.thread);
        let card = t3_requests::card(app, cx, &scene.thread);
        column.child(card).children((!waiting).then(|| composer(app)))
    } else {
        let cards = scene.items.iter().filter_map(|item| {
            let card = t3_requests::item_card(app, &scene.thread, item)?;
            Some(t3_ui::card(app).child(card))
        });
        column.children(cards.collect::<Vec<_>>())
    };
    col().w_full().h_full().padding(16.0).items_center().child(el().grow(1.0)).child(content)
}

fn connect(app: &mut App, scene: String) -> ThreadRef {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        serve(tungstenite::accept(stream).expect("a WebSocket"), &scene);
    });
    let client = t3_rpc::Client::connect(&url, |_| {}).expect("the stand-in server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    let thread = ThreadRef { environment: "stand-in".into(), thread: "parent".into() };
    // Opened before the server is known, so that `Connected` makes the only subscription.
    t3_store::open_thread(app, &thread);
    app.environments.insert(thread.environment.clone(), connected);
    let (handle, id) = (app.handle.clone().expect("a handle"), thread.environment.clone());
    handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(id)));
    thread
}

fn serve(mut socket: WebSocket<TcpStream>, scene: &str) {
    let mut open: HashMap<String, Value> = HashMap::new();
    let mut answered = false;
    while let Ok(message) = socket.read() {
        let Message::Text(frame) = message else { continue };
        let request: Value = serde_json::from_str(&frame).expect("JSON");
        if request["_tag"] != "Request" {
            continue;
        }
        let id = &request["id"];
        let mut send = |message: Value| {
            let _ = socket.send(Message::text(message.to_string()));
        };
        let chunk =
            |id: &Value, it: Value| json!({ "_tag": "Chunk", "requestId": id, "values": [it] });
        match request["tag"].as_str().unwrap_or_default() {
            "orchestration.subscribeShell" => {
                let threads = json!([shell("parent", scene), shell("child", scene)]);
                let snapshot = json!({ "snapshotSequence": 1, "projects": [], "threads": threads });
                send(chunk(id, json!({ "kind": "snapshot", "snapshot": snapshot })));
            }
            "orchestration.subscribeThread" => {
                let thread = request["payload"]["threadId"].as_str().unwrap_or_default().to_owned();
                if std::env::var_os("LATE").is_some() {
                    send(chunk(id, projection(&thread, "", false)));
                    std::thread::sleep(std::time::Duration::from_millis(1500));
                }
                send(chunk(id, projection(&thread, scene, answered)));
                open.insert(thread, id.clone());
            }
            tag if tag.starts_with("subscribe") => {}
            tag => {
                eprintln!("SENT {tag} {}", request["payload"]);
                std::thread::sleep(std::time::Duration::from_millis(150));
                let refused = std::env::var_os("FAIL").is_some();
                let exit = if refused {
                    let error = json!({ "_tag": "Refused", "message": "The agent has moved on." });
                    json!({ "_tag": "Failure", "cause": [{ "_tag": "Fail", "error": error }] })
                } else {
                    json!({ "_tag": "Success", "value": { "sequence": 2 } })
                };
                send(json!({ "_tag": "Exit", "requestId": id, "exit": exit }));
                if !refused && !answered {
                    answered = true;
                    for (thread, id) in &open {
                        send(chunk(id, projection(thread, scene, true)));
                    }
                }
            }
        }
    }
}

fn shell(id: &str, scene: &str) -> Value {
    let child = id == "child";
    let request = json!({ "id": "r1", "kind": "command", "createdAt": AT });
    json!({
        "id": id, "projectId": "p", "createdAt": AT, "updatedAt": AT, "status": "running",
        "title": if child { "Check the billing tests" } else { "Fix the billing export" },
        "modelSelection": { "instanceId": "codex", "model": "gpt" },
        "lineage": { "rootThreadId": "parent", "parentThreadId": child.then_some("parent") },
        "pendingRuntimeRequest": (child && scene == "child").then_some(request),
    })
}

const AT: &str = "2026-01-01T09:00:00.000Z";

fn projection(thread: &str, scene: &str, answered: bool) -> Value {
    let mut fields = match (thread, scene) {
        ("child", "child") => json!({
            "requestKind": "command", "prompt": "rm -rf target && cargo test -p billing",
        }),
        ("parent", "hooks") => json!({
            "requestKind": "command", "prompt": "git push",
            "pushHooks": {
                "branch": "fix/export", "files": [".husky/pre-push"],
                "commands": [{ "name": "hook.lint.command", "command": "bun run lint --max-warnings 0" }],
            },
        }),
        ("parent", "file") => json!({
            "requestKind": "file-change", "prompt": "src/billing/export.ts\nsrc/billing/\u{202e}total.ts",
            "fullAccessOverride": "ask_rule",
            "options": [
                { "decision": "decline", "label": "No" },
                { "decision": "accept", "label": "Yes" },
                { "decision": "acceptForSession", "label": "Always", "scope": "project",
                  "warning": "Also covers files outside this folder" },
            ],
        }),
        ("parent", "preview") => json!({
            "questions": [
                { "id": "q1", "header": "Layout", "question": "Which layout reads best?", "options": [
                    { "label": "Table", "description": "One row each", "value": "table",
                      "preview": "| Month | Total |\n| --- | ---: |\n| May | 1,204 |" },
                    { "label": "Lines", "description": "", "value": "lines",
                      "preview": "```ts\nprint(month, total);\n```" },
                ] },
                { "id": "q2", "header": "Name", "question": "What should the file be called?", "options": [] },
            ],
        }),
        ("parent", "key") => json!({
            "label": "STRIPE_API_KEY", "reason": "The billing tests need a restricted key.",
            "fields": [], "secretStatus": "pending",
        }),
        _ => Value::Null,
    };
    let (item, kind) = match scene {
        "preview" => ("user_input_request", "user_input"),
        "key" => ("secret_request", ""),
        _ => ("approval_request", "command"),
    };
    let mut items = Vec::new();
    let mut requests = Vec::new();
    if fields.is_object() && !answered {
        for (key, value) in
            [("id", "i1"), ("type", item), ("requestId", "r1"), ("status", "waiting")]
        {
            fields[key] = value.into();
        }
        fields["threadId"] = thread.into();
        items.push(fields);
        if !kind.is_empty() {
            requests.push(json!({
                "id": "r1", "nodeId": "n", "kind": kind, "status": "pending", "createdAt": AT,
                "responseCapability": { "type": "live" },
            }));
        }
    }
    let rows = items
        .iter()
        .map(|it| json!({ "item": it, "visibility": "local", "sourceThreadId": thread }));
    let rows: Vec<Value> = rows.collect();
    let settings = json!({
        "id": thread, "projectId": "p", "title": thread, "createdAt": AT, "updatedAt": AT,
        "modelSelection": { "instanceId": "codex", "model": "gpt" },
        "lineage": { "rootThreadId": "parent" },
    });
    json!({
        "kind": "snapshot", "snapshotSequence": if answered { 3 } else { 1 },
        "projection": {
            "thread": settings, "updatedAt": AT, "visibleTurnItems": rows, "turnItems": items,
            "messages": [], "runs": [], "runtimeRequests": requests,
        },
    })
}
