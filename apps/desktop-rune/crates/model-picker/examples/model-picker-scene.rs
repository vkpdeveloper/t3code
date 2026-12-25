//! The composer's model controls and the select for settings pages, over the store's fixtures and
//! a stand-in server in this process that lists made-up providers.
//!
//! `cargo run -p t3-model-picker --example model-picker-scene -- --realtime --at 2 --snap out.png --script s.json`
//! `STATE=draft|gone|signed-out|none|asking` picks the conversation or the providers,
//! `SCENE=select` shows the select, and `WIDTH=360` narrows the composer.

use std::net::{TcpListener, TcpStream};

use rune::{AppSpec, Cx, El, KeyEvent, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Navigate};
use t3_core::{App, Environment, Route, ThreadRef};
use t3_model_picker::ModelSelect;
use t3_prefs::types::ModelSelection;
use t3_ui::font;
use tungstenite::{Message, WebSocket};

struct Scene {
    thread: ThreadRef,
    selected: Option<ModelSelection>,
}

fn state() -> String {
    std::env::var("STATE").unwrap_or_default()
}

/// As `t3_core::demo::run`, with the app's shortcuts.
fn main() {
    let window = |app: &App, cx: &mut Cx<App>| {
        let body = view(app, cx).fill(app.colors.canvas);
        app.compose(body, cx)
    };
    let spec = AppSpec::new("Model picker", (900.0, 640.0), App::default, window);
    let app = rune::App::new(spec).on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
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
    let dir = std::env::temp_dir().join(format!("t3-model-picker-{}", std::process::id()));
    t3_prefs::register_in(app, &dir);
    t3_ui::register(app);
    t3_model_picker::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<Navigate>(|_, _, Navigate(route)| eprintln!("navigate {route:?}"));

    let shown = t3_store::fixtures::fill(app);
    let environment = shown.long.environment.clone();
    let thread = match state().as_str() {
        "draft" => {
            let draft =
                ThreadRef { environment: environment.clone(), thread: "not-sent-yet".into() };
            t3_model_picker::start_draft(app, &draft, &shown.project, None);
            draft
        }
        "asking" => shown.asking,
        _ => shown.long,
    };
    app.route = Route::Thread(thread.clone());
    app.insert(Scene { thread, selected: None });

    let handle = app.handle.clone().expect("the demo gives the app a handle");
    let client = t3_rpc::Client::connect(&serve(), |_| {}).expect("the stand-in server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(environment)));
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    let page = col().w_full().h_full().padding(24.0).gap(16.0);
    if std::env::var("SCENE").is_ok_and(|it| it == "select") {
        return page.child(selects(app, scene));
    }
    let c = &app.colors;
    let width = std::env::var("WIDTH").ok().and_then(|it| it.parse().ok()).unwrap_or(720.0);
    let footer = row()
        .w_full()
        .items_center()
        .child(t3_model_picker::control(app, cx, &scene.thread))
        .child(el().grow(1.0));
    let composer = col()
        .w(width)
        .padding(10.0)
        .gap(28.0)
        .radius(16.0)
        .fill(c.raised)
        .border(1.0, c.hairline)
        .child(text("Ask for follow-up changes").font(font::BODY).color(c.text_faint))
        .child(footer);
    page.items_center().child(el().grow(1.0)).child(composer)
}

fn selects(app: &App, scene: &Scene) -> El {
    let environment = scene.thread.environment.to_string();
    let gone = ModelSelection {
        instance_id: "removed".into(),
        model: "some-old-model".into(),
        options: None,
    };
    let select = ModelSelect::new("one", &environment).current(scene.selected.as_ref()).on_change(
        |app, _, picked| {
            eprintln!("{}", serde_json::to_string(&picked).expect("JSON"));
            app.get_mut::<Scene>().selected = Some(picked);
        },
    );
    let title = ModelSelect::new("two", &environment).for_text().placeholder("Same as the thread");
    let removed = ModelSelect::new("three", &environment).current(Some(&gone));
    let off =
        ModelSelect::new("four", &environment).current(scene.selected.as_ref()).disabled(true);
    let fields = [select, title, removed, off].map(|it| row().child(it.build(app)));
    col().gap(12.0).children(fields)
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        while let Ok(message) = socket.read() {
            if let Message::Text(frame) = message {
                let request: Value = serde_json::from_str(&frame).expect("JSON");
                if request["_tag"] == "Request" {
                    answer(&mut socket, &request);
                }
            }
        }
    });
    url
}

fn answer(socket: &mut WebSocket<TcpStream>, request: &Value) {
    let id = &request["id"];
    let mut send = |message: Value| {
        let _ = socket.send(Message::text(message.to_string()));
    };
    let ok = |value: Value| json!({ "_tag": "Exit", "requestId": id, "exit": { "_tag": "Success", "value": value } });
    match request["tag"].as_str().unwrap_or_default() {
        "subscribeServerConfig" => send(json!({ "_tag": "Chunk", "requestId": id,
            "values": [{ "version": 1, "type": "snapshot", "config": config() }] })),
        "server.getProviderRuntimeModeLimits" => {
            send(ok(json!({ "limits": [{ "mode": "auto", "reason": "user-settings" }] })))
        }
        tag if tag.starts_with("subscribe") || tag.contains(".subscribe") => {}
        tag => {
            eprintln!("{tag} {}", request["payload"]);
            send(ok(json!({})));
        }
    }
}

fn config() -> Value {
    let key = |command: &str, key: &str, shift: bool| {
        json!({ "command": command, "shortcut": { "key": key, "modKey": true, "shiftKey": shift,
            "metaKey": false, "ctrlKey": false, "altKey": false } })
    };
    let providers = if state() == "none" { json!([]) } else { providers() };
    let instances: serde_json::Map<_, _> = providers
        .as_array()
        .into_iter()
        .flatten()
        .map(|it| {
            let id = it["instanceId"].as_str().expect("an id").to_owned();
            let long = "my-tuned-model-with-a-very-long-name-that-does-not-fit";
            let custom = if id == "claudeAgent" { vec![long] } else { Vec::new() };
            let config = json!({ "customModels": custom });
            (id, json!({ "driver": it["driver"], "enabled": true, "config": config }))
        })
        .collect();
    json!({
        "environment": { "capabilities": { "modelCatalogRefresh": true } },
        "providers": providers,
        "settings": {
            "providerInstances": instances,
            "favorites": [
                { "provider": "claudeAgent", "model": "claude-opus-4-8" },
                { "provider": "codex", "model": "gpt-5.4" },
            ],
        },
        "keybindings": [
            key("modelPicker.toggle", "m", true),
            key("composer.effort", "e", true),
            key("composer.mode", "a", true),
            key("modelPicker.jump.1", "1", false),
            key("modelPicker.jump.2", "2", false),
            key("modelPicker.jump.3", "3", false),
            key("modelPicker.nextProvider", "arrowdown", true),
        ],
    })
}

fn providers() -> Value {
    let choice = |(id, label): &(&str, &str), default: &str| json!({ "id": id, "label": label, "isDefault": *id == default });
    let select = |id: &str, label: &str, default: &str, options: &[(&str, &str)]| {
        let options: Vec<_> = options.iter().map(|it| choice(it, default)).collect();
        json!({ "type": "select", "id": id, "label": label, "options": options })
    };
    let levels = [
        ("low", "Low"),
        ("medium", "Medium"),
        ("high", "High"),
        ("xhigh", "Extra High"),
        ("max", "Max"),
    ];
    let claude = json!([
        select("effort", "Reasoning", "high", &levels),
        select("contextWindow", "Context Window", "200k", &[("200k", "200k"), ("1m", "1M")]),
        { "type": "boolean", "id": "fastMode", "label": "Fast Mode" },
        { "type": "boolean", "id": "ultracode", "label": "Ultracode" },
    ]);
    let speeds = [("default", "Standard"), ("priority", "Fast")];
    let codex = json!([
        select("reasoningEffort", "Reasoning", "medium", &levels[..4]),
        select("serviceTier", "Service Tier", "default", &speeds),
    ]);
    let model = |slug: &str, name: &str, options: &Value, more: Value| {
        let mut model =
            json!({ "slug": slug, "name": name, "capabilities": { "optionDescriptors": options } });
        model.as_object_mut().expect("an object").extend(more.as_object().expect("one").clone());
        model
    };
    let plain = json!({});
    let sonnet = if state() == "gone" { "claude-sonnet-4-4" } else { "claude-sonnet-4-5" };
    let thinks =
        json!([{ "type": "boolean", "id": "thinking", "label": "Thinking", "currentValue": true }]);
    let ready = |id: &str, driver: &str, models: Value, more: Value| {
        let mut it = json!({ "instanceId": id, "driver": driver, "enabled": true, "installed": true,
            "status": "ready", "auth": { "status": "authenticated" }, "models": models });
        it.as_object_mut().expect("an object").extend(more.as_object().expect("one").clone());
        it
    };
    let signed_out = json!({ "status": "error", "auth": { "status": "unauthenticated" },
        "setup": { "canAuthenticate": true } });
    let claude_state = if state() == "signed-out" { signed_out.clone() } else { json!({}) };
    let many = (1..=60).map(|at| {
        let service = if at % 2 == 0 { "OpenRouter" } else { "Zen" };
        model(
            &format!("{service}/model-{at}"),
            &format!("Model {at}"),
            &json!([]),
            json!({ "subProvider": service }),
        )
    });
    json!([
        ready(
            "codex",
            "codex",
            json!([
                model("gpt-5.4", "GPT-5.4", &codex, json!({ "isDefault": true, "badge": "new" })),
                model("gpt-5.3-codex", "GPT-5.3 Codex", &codex, plain.clone()),
                model("gpt-5.2", "GPT-5.2", &codex, json!({ "isLegacy": true })),
            ]),
            json!({})
        ),
        ready(
            "codex_work",
            "codex",
            json!([model("gpt-5.4", "GPT-5.4", &codex, json!({ "isDefault": true })),]),
            json!({ "displayName": "Work account", "accentColor": "#e5484d" })
        ),
        ready(
            "claudeAgent",
            "claudeAgent",
            json!([
                model(
                    "claude-opus-4-8",
                    "Claude Opus 4.8",
                    &claude,
                    json!({ "isDefault": true, "badge": "new" })
                ),
                model(sonnet, "Claude Sonnet 4.5", &claude, plain.clone()),
                model("claude-haiku-4-5", "Claude Haiku 4.5", &thinks, plain.clone()),
            ]),
            claude_state
        ),
        ready(
            "opencode",
            "opencode",
            Value::Array(many.collect()),
            json!({
            "subProviders": [{ "name": "Zen" }, { "name": "OpenRouter" }, { "name": "Local", "unavailableReason": "Ollama is not running." }] })
        ),
        ready("cursor", "cursor", json!([]), signed_out),
    ])
}
