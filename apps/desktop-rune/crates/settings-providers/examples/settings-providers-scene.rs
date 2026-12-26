//! The Providers page over a stand-in server in this process, so no real provider is started.
//!
//! `cargo run -p t3-settings-providers --example settings-providers-scene -- --realtime --at 2 --snap out.png`
//! `SELECT=codex_work` picks an instance and `STATE=empty|loading` shows those states. `MODE=light` is the light theme.

use std::net::{TcpListener, TcpStream};

use rune::{AppSpec, Cx, El, KeyEvent, ScrollSpec, Tx, col, row};
use serde_json::{Map, Value, json};
use t3_core::intent::Connected;
use t3_core::{App, Environment, EnvironmentId, Route, Slot};
use t3_settings_appearance::library;
use tungstenite::{Message, WebSocket};

fn state() -> String {
    std::env::var("STATE").unwrap_or_default()
}

fn main() {
    let window = |app: &App, cx: &mut Cx<App>| {
        let body = library::themed(app, cx, |cx| view(app, cx)).fill(app.colors.canvas);
        app.compose(body, cx)
    };
    let spec = AppSpec::new("Providers", (1000.0, 1000.0), App::default, window);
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

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let page = app.slot(&Slot::Settings("providers"), cx).unwrap_or_else(col);
    let page = col().w_full().max_w(896.0).padding(24.0).child(page);
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .child(row().w_full().justify_center().child(page.shrink().grow(1.0)))
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-providers-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_model_picker::register(app);
    t3_settings_general::register(app);
    t3_settings_appearance::register(app);
    t3_settings_providers::register(app);
    if std::env::var("MODE").as_deref() == Ok("light") {
        library::set_mode(app, &mut Tx::default(), library::Mode::Light);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<t3_prefs::SaveFailed>(|_, _, failed| eprintln!("save failed: {}", failed.message));
    app.modal = Some(Route::Settings("providers"));

    let home = EnvironmentId::from("local");
    let client = t3_rpc::Client::connect(&serve(), |_| {}).expect("the stand-in server is up");
    let environment = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(home.clone(), environment);
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        if let Ok(id) = std::env::var("SELECT") {
            t3_settings_providers::show(app, tx, &home, &id);
        }
        app.emit(tx, Connected(home));
    });
}

struct Server {
    socket: WebSocket<TcpStream>,
    settings: Map<String, Value>,
    providers: Vec<Value>,
    config_stream: Value,
}

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let empty = state() == "empty";
        let mut server = Server {
            socket: tungstenite::accept(stream).expect("a WebSocket"),
            settings: if empty { Map::new() } else { settings() },
            providers: if empty { Vec::new() } else { providers() },
            config_stream: Value::Null,
        };
        while let Ok(message) = server.socket.read() {
            if let Message::Text(frame) = message {
                let request: Value = serde_json::from_str(&frame).expect("JSON");
                if request["_tag"] == "Request" {
                    server.answer(&request);
                }
            }
        }
    });
    url
}

impl Server {
    fn send(&mut self, message: Value) {
        let _ = self.socket.send(Message::text(message.to_string()));
    }

    fn chunk(&mut self, id: &Value, value: Value) {
        self.send(json!({ "_tag": "Chunk", "requestId": id, "values": [value] }));
    }

    fn ok(&mut self, id: &Value, value: Value) {
        let exit = json!({ "_tag": "Success", "value": value });
        self.send(json!({ "_tag": "Exit", "requestId": id, "exit": exit }));
    }

    fn tell(&mut self, kind: &str, payload: Value) {
        let id = self.config_stream.clone();
        self.chunk(&id, json!({ "version": 1, "type": kind, "payload": payload }));
    }

    fn answer(&mut self, request: &Value) {
        let (id, input) = (&request["id"], &request["payload"]);
        let tag = request["tag"].as_str().unwrap_or_default();
        let instance = input["instanceId"].as_str().unwrap_or_default();
        if !tag.starts_with("subscribe") && !tag.contains(".subscribe") {
            eprintln!("{tag} {input}");
        }
        match tag {
            "subscribeServerConfig" if state() == "loading" => {}
            "subscribeServerConfig" => {
                self.config_stream = id.clone();
                let config = json!({
                    "environment": { "capabilities": { "textGeneratorUpdates": true } },
                    "providers": self.providers,
                    "settings": self.settings,
                    "keybindings": [],
                });
                self.chunk(id, json!({ "version": 1, "type": "snapshot", "config": config }));
            }
            "provider.auth.subscribe" => self.chunk(id, auth(instance)),
            "provider.install.subscribe" => self.chunk(id, install(instance)),
            "server.updateSettings" => self.update(id, input),
            "server.searchAcpRegistry" => self.ok(id, json!({ "agents": agents(input) })),
            "server.prepareAcpRegistryAgent" => {
                let agent = json!({
                    "agentId": input["agentId"], "version": "1.4.0", "distribution": "npx"
                });
                self.ok(id, agent);
            }
            "server.listTextGeneratorModels" => {
                let all = (1..=14)
                    .map(|n| json!({ "id": format!("small-{n}"), "name": format!("Small {n}") }));
                self.ok(id, json!({ "models": all.collect::<Vec<_>>() }));
            }
            tag if tag.starts_with("subscribe") || tag.contains(".subscribe") => {}
            _ => self.ok(id, json!({})),
        }
    }

    fn update(&mut self, id: &Value, input: &Value) {
        let by_entry = ["textGenerators", "usageLimitSources"];
        for (key, value) in input["patch"].as_object().into_iter().flatten() {
            if self.update_models(key, value) {
                continue;
            }
            let Some(entries) = value.as_object().filter(|_| by_entry.contains(&key.as_str()))
            else {
                self.settings.insert(key.clone(), value.clone());
                continue;
            };
            let saved = self.settings.entry(key).or_insert_with(|| json!({}));
            for (id, entry) in entries {
                let entry = entry.get("update").unwrap_or(entry);
                let saved = saved.as_object_mut().expect("entries");
                if entry.is_null() {
                    saved.remove(id);
                } else {
                    saved.insert(id.clone(), entry.clone());
                }
            }
        }
        let change = &input["providerInstanceMutation"];
        if let Some(own) = change["instanceId"].as_str() {
            let all = self.settings.entry("providerInstances").or_insert_with(|| json!({}));
            let all = all.as_object_mut().expect("instances");
            if change["instance"].is_object() {
                all.insert(own.into(), change["instance"].clone());
                if change["operation"] == "create" {
                    let driver = change["instance"]["driver"].as_str().expect("a driver");
                    let more = json!({ "status": "error", "auth": { "status": "unauthenticated" },
                        "setup": { "canAuthenticate": true } });
                    self.providers.push(provider(own, driver, "1.0.0", json!([]), more));
                }
            } else {
                all.remove(own);
                self.providers.retain(|provider| provider["instanceId"] != own);
            }
        }
        self.ok(id, self.settings.clone().into());
        self.tell("settingsUpdated", json!({ "settings": self.settings }));
        self.tell("providerStatuses", json!({ "providers": self.providers }));
    }

    /// Favourites, hidden models and order are sent as changes rather than as whole lists.
    fn update_models(&mut self, key: &str, value: &Value) -> bool {
        fn set(list: &mut Value, member: Value, include: bool) {
            let list = list.as_array_mut().expect("a list");
            list.retain(|it| *it != member);
            if include {
                list.push(member);
            }
        }
        let changes = value.as_array().into_iter().flatten();
        match key {
            "setModelFavorites" => {
                for change in changes {
                    let member =
                        json!({ "provider": change["provider"], "model": change["model"] });
                    set(&mut self.settings["favorites"], member, change["favorite"] == true);
                }
            }
            "setModelsHidden" => {
                for change in changes {
                    let provider = change["provider"].as_str().expect("a provider");
                    let own = &mut self.settings["providerModelPreferences"][provider];
                    if own.is_null() {
                        *own = json!({ "hiddenModels": [], "modelOrder": [] });
                    }
                    set(
                        &mut own["hiddenModels"],
                        change["model"].clone(),
                        change["hidden"] == true,
                    );
                }
            }
            "setProviderModelOrder" => {
                let provider = value["provider"].as_str().expect("a provider");
                self.settings["providerModelPreferences"][provider]["modelOrder"] =
                    value["modelOrder"].clone();
            }
            _ => return false,
        }
        true
    }
}

fn auth(instance: &str) -> Value {
    if instance == "githubCopilot" && matches!(state().as_str(), "plaintext" | "future") {
        let kind = if state() == "plaintext" { "plaintextStorage" } else { "passkey" };
        return json!({"phase":"waiting", "flowId":"flow", "interaction":{"type":kind, "id":"question"}});
    }
    let method = |id: &str, name: &str| json!({ "id": id, "name": name });
    json!({ "phase": "idle", "flowId": null, "authorizationUrl": null, "message": null,
        "methods": match instance {
            "cursor" => json!([method("browser", "Browser"), method("api-key", "API key")]),
            "codex_work" => json!([{ "id": "saved", "name": "ChatGPT", "accountEmail": "work@example.com" }]),
            _ => json!([method("login", "Sign in")]),
        } })
}

fn install(instance: &str) -> Value {
    if instance == "antigravity" {
        return json!({ "phase": "downloading", "operationId": "one", "downloadedBytes": 42_000_000,
            "totalBytes": 180_000_000 });
    }
    json!({ "phase": "idle", "installedVersion": "0.98.0", "version": "0.98.0", "source": "managed" })
}

fn agents(input: &Value) -> Vec<Value> {
    let all = [
        ("goose", "Goose", "An open source, extensible agent that goes beyond code suggestions"),
        ("qwen-code", "Qwen Code", "Alibaba's coding agent"),
        ("kimi", "Kimi CLI", "Moonshot AI's coding assistant"),
        ("mistral-vibe", "Mistral Vibe", "Mistral's open source coding assistant"),
        ("stakpak", "Stakpak", "Infrastructure and operations agent"),
        ("auggie", "Auggie CLI", "Augment Code's agent"),
    ];
    let query = input["query"].as_str().unwrap_or_default().to_lowercase();
    let shown = all.into_iter().filter(|(_, name, _)| name.to_lowercase().contains(&query));
    let agent = |(id, name, about)| {
        json!({ "id": id, "name": name, "version": "1.4.0", "description": about,
            "distribution": "npx", "website": "https://example.com" })
    };
    shown.map(agent).collect()
}

fn settings() -> Map<String, Value> {
    let settings = json!({
        "textGenerationModelSelection": { "instanceId": "openai", "model": "small-1" },
        "providerInstances": {
            "codex": { "driver": "codex", "enabled": true },
            "codex_work": { "driver": "codex", "enabled": true, "displayName": "ChatGPT - Work",
                "accentColor": "#e5484d", "config": { "setupMode": "managed" } },
            "claudeAgent": { "driver": "claudeAgent", "enabled": true,
                "config": { "binaryPath": "/opt/claude/bin/claude", "customModels": ["my-tuned-model"] },
                "environment": [
                    { "name": "ANTHROPIC_API_KEY", "value": "", "sensitive": true, "valueRedacted": true },
                    { "name": "ANTHROPIC_BASE_URL", "value": "https://proxy.example/v1", "sensitive": false },
                ] },
            "opencode": { "driver": "opencode", "enabled": true },
            "githubCopilot": { "driver": "githubCopilot", "enabled": true },
            "cursor": { "driver": "cursor", "enabled": true },
            "antigravity": { "driver": "antigravity", "enabled": true },
            "goose": { "driver": "acpRegistry", "enabled": false, "displayName": "Goose",
                "config": { "agentId": "goose", "distribution": "auto" } },
            "old_agent": { "driver": "someFork", "enabled": true },
        },
        "favorites": [{ "provider": "claudeAgent", "model": "claude-opus" }],
        "providerModelPreferences": { "claudeAgent": { "hiddenModels": ["claude-haiku"], "modelOrder": [] } },
        "textGenerators": {
            "openai": { "kind": "openaiCompatible", "baseUrl": "https://api.openai.com/v1",
                "apiKey": "", "enabled": true },
            "home": { "kind": "openaiCompatible", "label": "Home server",
                "baseUrl": "http://localhost:11434/v1", "apiKey": "", "enabled": false },
        },
        "usageLimitSources": {
            "hub": { "kind": "cliproxy", "label": "Team hub", "url": "https://hub.example.ts.net:8318",
                "managementKey": "", "enabled": true },
        },
    });
    let Value::Object(settings) = settings else { unreachable!() };
    settings
}

fn provider(id: &str, driver: &str, version: &str, models: Value, more: Value) -> Value {
    let mut it = json!({ "instanceId": id, "driver": driver, "enabled": true, "installed": true,
        "version": version, "status": "ready", "auth": { "status": "authenticated" },
        "checkedAt": "2026-01-01T00:00:00.000Z", "models": models });
    it.as_object_mut().expect("an object").extend(more.as_object().expect("one").clone());
    it
}

fn providers() -> Vec<Value> {
    let model = |slug: &str, name: &str| {
        json!({ "slug": slug, "name": name, "isCustom": false, "capabilities": { "optionDescriptors": [
            { "type": "select", "id": "effort", "label": "Reasoning", "options": [
                { "id": "low", "label": "Low" }, { "id": "high", "label": "High", "isDefault": true }] },
        ] } })
    };
    let claude = json!([
        model("claude-opus", "Claude Opus"),
        model("claude-sonnet", "Claude Sonnet"),
        model("claude-haiku", "Claude Haiku"),
        { "slug": "my-tuned-model", "name": "my-tuned-model", "isCustom": true, "capabilities": null },
    ]);
    let many: Vec<Value> =
        (1..=60).map(|n| model(&format!("zen/model-{n}"), &format!("Model {n}"))).collect();
    let update = json!({
        "auth": { "status": "authenticated", "type": "chatgpt", "label": "ChatGPT Plus",
            "email": "someone@example.com" },
        "versionAdvisory": { "status": "behind_latest", "currentVersion": "0.98.0",
            "latestVersion": "0.99.1", "canUpdate": true, "updateCommand": "npm i -g codex",
            "message": "Update available." },
    });
    let signed_out = json!({ "status": "error", "auth": { "status": "unauthenticated" },
        "message": "Not signed in.", "setup": { "canAuthenticate": true, "canInstall": false } });
    let missing = json!({ "installed": false, "version": null, "status": "error",
        "auth": { "status": "unknown" }, "message": "Antigravity is not installed.",
        "setup": { "canAuthenticate": true, "canInstall": true } });
    let managed = json!({ "setup": { "canAuthenticate": true, "canInstall": true },
        "auth": { "status": "authenticated", "email": "work@example.com" } });
    let off = json!({ "enabled": false, "status": "disabled", "auth": { "status": "unknown" } });
    vec![
        provider(
            "githubCopilot",
            "githubCopilot",
            "1.0",
            json!([]),
            json!({
                "setup": { "canAuthenticate": true, "canInstall": false },
                "auth": { "status": "authenticated", "email": "octocat", "canLogout": state() != "borrowed" }
            }),
        ),
        provider("codex", "codex", "0.98.0", json!([model("gpt-large", "GPT Large")]), update),
        provider(
            "codex_work",
            "codex",
            "0.98.0",
            json!([model("gpt-large", "GPT Large")]),
            managed,
        ),
        provider(
            "claudeAgent",
            "claudeAgent",
            "2.1.0",
            claude,
            json!({
            "auth": { "status": "authenticated", "label": "Claude Max", "email": "someone@example.com" } }),
        ),
        provider("opencode", "opencode", "1.2.0", many.into(), json!({})),
        provider("cursor", "cursor", "2.0.0", json!([]), signed_out),
        provider("antigravity", "antigravity", "1.0.0", json!([]), missing),
        provider("goose", "acpRegistry", "1.4.0", json!([]), off),
    ]
}
