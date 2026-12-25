//! The bots page over a made-up server that runs inside this program:
//! `cargo run -p t3-bots --example bots-scene -- --realtime --at 1.5 --snap out.png`.
//! `SCENE` picks what is open, see [`act`]; `NO_BOTS=1` starts without any.
//! Under `scripts/test-server.sh` it shows that empty server instead.

mod chat;
mod lists;
mod server;

use rune::{Cx, El, Tx, col, el};
use serde_json::{Value, json};
use t3_core::{App, Environment, EnvironmentId, Slot, ThreadRef, intent};
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const HOME: &str = t3_store::fixtures::ENVIRONMENT;

fn main() {
    t3_core::demo::run("Bots", (1280.0, 860.0), setup, view);
}

fn scene() -> String {
    std::env::var("SCENE").unwrap_or_default()
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("bots-scene"));
    // The scene has no sidebar, so its bars make room for the button that brings one back.
    if t3_sidebar_chrome::is_open(app) {
        t3_sidebar_chrome::toggle(app, &mut Tx::default());
    }
    t3_store::register(app);
    t3_markdown::register(app);
    t3_attachments::register(app);
    t3_timeline_user::register(app);
    t3_requests::register(app);
    t3_model_picker::register(app);
    t3_workflows::register(app);
    t3_bots::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut Tx::default(), light);
    }
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        let session = t3_core::session::Session::sign_in(&url, &token).expect("signs in");
        let client = session.connect(|_| {}).expect("connects");
        let access_token = session.access_token.clone();
        let live = Environment { label: "Test".into(), http_base: url, access_token, client };
        app.environments.insert(HOME.into(), live);
        return;
    }
    t3_store::fixtures::fill(app);
    let environment = Environment {
        label: "studio".into(),
        http_base: "http://127.0.0.1:4100".into(),
        access_token: String::new(),
        client: server::start(HOME),
    };
    app.environments.insert(HOME.into(), environment);
}

fn thread(id: &str) -> ThreadRef {
    ThreadRef { environment: HOME.into(), thread: id.into() }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let page = if scene().starts_with("list") {
        let list = t3_bots::sidebar_section(app);
        let list =
            col().w(255.0).h_full().px(8.0).pt(t3_sidebar_chrome::TOP_BAR_HEIGHT).children(list);
        rune::row().h_full().child(list)
    } else if scene() == "tags" {
        let threads = ["long", "asking"].map(thread);
        let tags = threads.iter().filter_map(|it| t3_bots::started_by_tag(app, it));
        let marks = threads.iter().filter_map(|it| t3_bots::started_by_mark(app, it));
        col().px(40.0).pt(40.0).gap(16.0).children(tags).children(marks)
    } else {
        app.slot(&Slot::Page("bots"), cx).unwrap_or_else(el)
    };
    el().w_full().h_full().on_mount(connect).child(page)
}

fn connect(app: &mut App, tx: &mut Tx) {
    let home = EnvironmentId::from(HOME);
    t3_prefs::server::set_primary_environment(app, tx, home.clone());
    app.emit(tx, intent::Connected(home));
    t3_ui::after(app, std::time::Duration::from_millis(500), act);
}

/// Opens what the scene shows, once the lists are in.
fn act(app: &mut App, tx: &mut Tx) {
    let home = EnvironmentId::from(HOME);
    match &*scene() {
        "create" => t3_bots::open_create(app, tx),
        "settings" => t3_bots::open_settings(app, tx, &home, "bolt"),
        "watch" => t3_bots::open_watch(app, tx, &thread("asking")),
        "tags" | "list" => {}
        "list-open" => t3_bots::open(app, tx, &home, "scout"),
        scene => t3_bots::open(app, tx, &home, scene.strip_prefix("bot:").unwrap_or("bolt")),
    }
}

/// What the server answers, or None for a method it does not have.
fn answer(_: &str, method: &str, payload: &Value) -> Option<Value> {
    match method {
        "subscribeServerConfig" => Some(config()),
        "orchestration.subscribeShell" => Some(chat::shell()),
        "orchestration.subscribeThread" => chat::thread(payload["threadId"].as_str()?),
        "orchestration.dispatchCommand" => Some(json!({ "sequence": 1 })),
        _ => lists::answer(method, payload),
    }
}

fn from_now(ms: i64) -> String {
    Timestamp(Timestamp::now().0 + ms).to_iso()
}

fn config() -> Value {
    let model = |slug: &str, name: &str, default: bool| {
        json!({ "slug": slug, "name": name, "isDefault": default, "isCustom": false,
            "capabilities": { "optionDescriptors": [] } })
    };
    let provider = |id: &str, name: &str, models: Value| {
        json!({ "instanceId": id, "driver": id, "displayName": name, "enabled": true,
            "installed": true, "status": "ready", "auth": { "status": "authenticated" },
            "checkedAt": from_now(0), "models": models })
    };
    json!({ "type": "snapshot", "config": {
        "environment": { "environmentId": HOME, "platform": { "machine": "laptop" },
            "capabilities": { "botCare": true, "scheduledTaskThreadModes": true } },
        "keybindings": [],
        "settings": { "botsEnabled": true },
        "providers": [
            provider("claudeAgent", "Claude", json!([
                model("claude-sonnet-4-5", "Sonnet 4.5", true),
                model("claude-haiku-4-5", "Haiku 4.5", false) ])),
            provider("codex", "Codex", json!([model("gpt-5-codex", "GPT-5 Codex", true)])),
        ],
    } })
}
