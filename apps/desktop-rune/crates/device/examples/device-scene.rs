//! The device panel over a made-up server and its generated video:
//! `cargo run -p t3-device --example device-scene -- --settle --snap out.png`.
//! `SCENE=list|empty|setup|failed|notices|ios|android|loading|refused` picks the state, and
//! `HEARD=file` writes down what the server was asked.

mod server;

use std::sync::{Arc, OnceLock};

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, Environment, ThreadRef, intent::Connected};

static SERVER: OnceLock<Arc<server::Fake>> = OnceLock::new();

fn main() {
    let scene = std::env::var("SCENE").unwrap_or_else(|_| "list".into());
    let fake = server::start(state(&scene), if scene == "loading" { 0 } else { 40 });
    if scene == "refused" {
        let body = json!({ "error": "No such simulator." }).to_string();
        *fake.refuse.lock().unwrap() = Some((404, body));
    }
    let _ = SERVER.set(fake);
    t3_core::demo::run("Devices", (480.0, 860.0), setup, view);
    if let Ok(path) = std::env::var("HEARD") {
        let heard = SERVER.get().unwrap().heard.lock().unwrap().join("\n");
        std::fs::write(path, heard).unwrap();
    }
}

fn thread() -> ThreadRef {
    ThreadRef { environment: "studio".into(), thread: "thread-1".into() }
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("device-scene"));
    t3_device::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    el().w_full().h_full().on_mount(connect).child(t3_device::panel(app, cx, &thread()))
}

fn connect(app: &mut App, _: &mut Tx) {
    let address = &SERVER.get().unwrap().address;
    let client = t3_rpc::Client::connect(&format!("ws://{address}/ws"), |_| {}).unwrap();
    let environment = Environment {
        label: "Studio".into(),
        http_base: format!("http://{address}"),
        access_token: "token".into(),
        client,
    };
    app.environments.insert(thread().environment, environment);
    app.handle.as_ref().unwrap().update(|app: &mut App, tx: &mut Tx| {
        app.emit(tx, Connected(thread().environment));
    });
}

fn state(scene: &str) -> Value {
    let mut state = json!({
        "supportsHostRetry": true, "hostStatus": "ready", "hostStatusDetail": null,
        "hostStatuses": { "local": { "status": "ready" }, "mini": { "status": "ready" } },
        "onboardingCompleted": true, "agentAccessEnabled": false, "hubBasePath": "/api/device-hub",
        "devices": [
            device("local", "pro", "ios", "iPhone 17 Pro", "iOS 26.1", true),
            device("local", "air", "ios", "iPhone Air with a longer name than fits in a row", "iOS 26.1", false),
            device("mini", "pad", "ios", "iPad mini", "iOS 18.6", false),
            device("local", "pixel", "android", "Pixel 9", "Android 16", true),
        ],
        "sessions": [], "bootingDevices": [], "easHosts": [], "simlockHosts": [],
        "hosts": [
            { "id": "local", "label": "Studio", "kind": "local", "agentDeviceInstalled": true, "platforms": [
                { "platform": "ios", "available": true, "reason": null },
                { "platform": "android", "available": true, "reason": null } ] },
            { "id": "mini", "label": "Mac mini", "kind": "ssh", "agentDeviceInstalled": false, "platforms": [
                { "platform": "ios", "available": true, "reason": null },
                { "platform": "android", "available": false, "reason": "The Android SDK was not found." } ] },
        ],
    });
    match scene {
        "empty" => state["devices"] = json!([]),
        "setup" => {
            state["hostStatus"] = json!("disabled");
            state["hostStatuses"] = json!({});
            state["onboardingCompleted"] = json!(false);
        }
        "failed" => {
            state["hostStatus"] = json!("failed");
            state["hostStatusDetail"] = json!("npm was not found on the server's PATH.");
            state["hostStatuses"] = json!({});
            state["devices"] = json!([]);
        }
        "notices" => {
            state["hostStatuses"] = json!({
                "local": { "status": "ready", "detail": "adb: device offline\nadb: retrying", "incompletePlatforms": ["android"] },
                "mini": { "status": "failed", "detail": null },
            });
            state["bootingDevices"] = json!([{ "threadId": "thread-1", "name": "iPhone Air" }]);
        }
        "ios" | "loading" | "refused" => open(&mut state, "pro", "ios"),
        "android" => open(&mut state, "pixel", "android"),
        _ => {}
    }
    state
}

fn open(state: &mut Value, device: &str, platform: &str) {
    state["sessions"] = json!([{ "threadId": "thread-1", "hostId": "local", "deviceId": device,
        "platform": platform, "openedAt": "2026-12-25T09:41:00.000Z" }]);
}

fn device(host: &str, id: &str, platform: &str, name: &str, version: &str, on: bool) -> Value {
    json!({ "hostId": host, "id": id, "platform": platform, "name": name, "version": version,
        "booted": on, "physical": false })
}
