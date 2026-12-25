//! The pages over a made-up server that runs inside this program:
//! `cargo run -p t3-workflows --example workflows-scene -- --realtime --at 1.5 --snap out.png`.
//! `SCENE` picks the page and what is open on it, see [`act`].

mod automations;
#[path = "../../../images/examples/support/pictures.rs"]
mod pictures;
mod server;
mod tasks;
mod workflows;

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::{App, Environment, EnvironmentId, Slot, intent};
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn main() {
    t3_core::demo::run("Workflows", (1280.0, 860.0), setup, view);
}

fn scene() -> String {
    std::env::var("SCENE").unwrap_or_default()
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("workflows-scene"));
    // The scene has no sidebar, so its bars make room for the button that brings one back.
    if t3_sidebar_chrome::is_open(app) {
        t3_sidebar_chrome::toggle(app, &mut Tx::default());
    }
    t3_store::register(app);
    t3_markdown::register(app);
    t3_issues::register(app);
    t3_pr_code::register(app);
    t3_pr_detail::register(app);
    t3_workflows::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut Tx::default(), light);
    }
    t3_store::fixtures::fill(app);
    for (id, label) in [("fixtures", "studio"), ("rack", "build-rack")] {
        let environment = Environment {
            label: label.into(),
            http_base: pictures::base().into(),
            access_token: String::new(),
            client: server::start(id),
        };
        let scopes: &[&str] =
            if std::env::var("READ_ONLY").is_ok_and(|value| value == id || value == "all") {
                &[]
            } else {
                &["orchestration:operate"]
            };
        t3_settings_connections::set_demo_permissions(app, id, scopes);
        app.environments.insert(id.into(), environment);
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = scene();
    let page = match scene.split('-').next() {
        Some("workflows") => "workflows",
        Some("tasks") => "tasks",
        _ => "automations",
    };
    let page = app.slot(&Slot::Page(page), cx).unwrap_or_else(el);
    el().w_full().h_full().on_mount(connect).child(page)
}

fn connect(app: &mut App, tx: &mut Tx) {
    t3_prefs::server::set_primary_environment(app, tx, "fixtures".into());
    for id in ["fixtures", "rack"] {
        app.emit(tx, intent::Connected(id.into()));
    }
    t3_ui::after(app, std::time::Duration::from_millis(500), act);
}

/// Opens what the scene shows, once the lists are in.
fn act(app: &mut App, tx: &mut Tx) {
    let home = EnvironmentId::from("fixtures");
    match &*scene() {
        "automations-new" => t3_workflows::create(app, tx, None),
        "automations-edit" => t3_workflows::edit(app, tx, &home, &"triage".into()),
        "automations-webhook" => t3_workflows::edit(app, tx, &home, &"deploys".into()),
        "automations-deliveries" => {
            t3_workflows::open_deliveries(app, tx, &home, &"deploys".into());
        }
        scene => {
            // `workflows-run:nightly` opens that run.
            if let Some(run) = scene.strip_prefix("workflows-run:") {
                t3_workflows::open_run(app, tx, &home, run.into());
            }
        }
    }
}

/// What the server answers: `Some(Ok)` for a value, None for a method it does not have.
fn answer(environment: &str, method: &str, payload: &Value) -> Option<Value> {
    match method {
        "subscribeServerConfig" => Some(config(environment)),
        "assets.createUrl" => Some(pictures::icon(payload["resource"]["cwd"].as_str()?)),
        _ => automations::answer(environment, method, payload)
            .or_else(|| workflows::answer(environment, method, payload))
            .or_else(|| tasks::answer(environment, method, payload)),
    }
}

fn from_now(ms: i64) -> String {
    Timestamp(Timestamp::now().0 + ms).to_iso()
}

fn config(environment: &str) -> Value {
    let effort = json!({ "type": "select", "id": "effort", "label": "Effort", "options": [
        { "id": "low", "label": "Low" }, { "id": "high", "label": "High", "isDefault": true } ] });
    let model = |slug: &str, name: &str, default: bool| {
        json!({ "slug": slug, "name": name, "isDefault": default, "isCustom": false,
            "capabilities": { "optionDescriptors": [effort] } })
    };
    let provider = |id: &str, name: &str, models: Value| {
        json!({ "instanceId": id, "driver": id, "displayName": name, "enabled": true,
            "installed": true, "status": "ready", "auth": { "status": "authenticated" },
            "checkedAt": from_now(0), "models": models })
    };
    let machine = if environment == "rack" { "server" } else { "laptop" };
    json!({ "type": "snapshot", "config": {
        "environment": { "environmentId": environment, "platform": { "machine": machine },
            "capabilities": { "issues": true, "scheduledTaskThreadModes": true,
                "scheduledTaskSendMode": true, "oneTimeSchedules": true,
                "scheduledTaskGateScripts": true } },
        "keybindings": [],
        "settings": { "workflowsEnabled": true },
        "providers": [
            provider("claudeAgent", "Claude", json!([
                model("claude-sonnet-4-5", "Sonnet 4.5", true), model("claude-haiku-4-5", "Haiku 4.5", false) ])),
            provider("codex", "Codex", json!([model("gpt-5-codex", "GPT-5 Codex", true)])),
        ],
    } })
}
