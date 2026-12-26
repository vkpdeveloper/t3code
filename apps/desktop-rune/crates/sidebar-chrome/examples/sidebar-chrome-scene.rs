//! The top and bottom of the sidebar around a plain list, over made-up projects:
//! `SCENE=pressure,undo SIDEBAR=256 cargo run -p t3-sidebar-chrome --example sidebar-chrome-scene -- --settle --snap out.png`.
//! `SCENE` takes any of the words in `act`; the rest opens by `--script`. Under
//! `scripts/test-server.sh` it also connects to that server, which adds the links and the
//! environment filter that need one.

use std::sync::Arc;

use rune::{Cx, El, Tx, col, el, row, text};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Navigate};
use t3_core::session::Session;
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef};
use t3_prefs::server::ServerProvider;
use t3_server_updates::{Progress, Stage};
use t3_sidebar_chrome::*;
use t3_store::Store;
use t3_ui::font;

const GIB: u64 = 1 << 30;

fn main() {
    t3_core::demo::run("Sidebar", (900.0, 640.0), setup, view);
}

fn setup(app: &mut App) {
    let settings = std::env::temp_dir().join(format!("sidebar-chrome-{}", std::process::id()));
    t3_ui::register(app);
    t3_prefs::register_in(app, &settings);
    t3_store::register(app);
    let recent = ["window drag", "billing webhook retries", "flaky"];
    t3_prefs::ui_state::set(app, "sidebar.searchHistory", &recent);
    register(app);
    t3_server_updates::register(app);
    t3_store::fixtures::fill(app);
    provide_results(app, shown);
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        let session = Session::sign_in(&url, &token).expect("signs in");
        let client = session.connect(|why| println!("closed: {why}")).expect("connects");
        let access_token = session.access_token.clone();
        let server = Environment { label: "Test".into(), http_base: url, access_token, client };
        app.environments.insert(Arc::from("local"), server);
    }
}

fn shown(app: &App) -> Vec<ThreadRef> {
    let (scope, query) = (scope(app), search_query(app).to_lowercase());
    let threads = app.get::<Store>().threads();
    let matching = threads.filter(|(environment, thread)| {
        scope.contains(environment, &thread.project_id)
            && thread.title.to_lowercase().contains(&query)
    });
    let refs = matching.map(|(environment, thread)| ThreadRef {
        environment: environment.clone(),
        thread: thread.id.clone(),
    });
    refs.collect()
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let width = std::env::var("SIDEBAR").ok().and_then(|px| px.parse().ok()).unwrap_or(272.0);
    let list = recent_searches(app).unwrap_or_else(|| {
        let highlighted = highlighted_result(app);
        col().w_full().children(shown(app).into_iter().enumerate().map(|(at, thread)| {
            let title = &app.get::<Store>().thread(&thread).unwrap().title;
            let on = highlighted == Some(at);
            let fill = if on { c.row_selected } else { c.canvas };
            let title = text(title.to_string()).font(font::ROW).color(c.text).truncate().shrink();
            row().w_full().h(28.0).px(8.0).center_y().radius(6.0).fill(fill).child(title)
        }))
    });
    let sidebar = is_open(app).then(|| {
        col()
            .w(width)
            .h_full()
            .border_sides([0.0, 1.0, 0.0, 0.0], c.hairline)
            .child(header(app, cx))
            .child(col().w_full().h(0.0).grow(1.0).px(8.0).clip_y().child(list))
            .child(footer(app, cx))
    });
    let route = text(format!("{:?}", app.route)).font(font::ROW).color(c.text_muted);
    let bar = row().h(TOP_BAR_HEIGHT).pl(16.0 + content_inset(app, cx)).center_y().child(route);
    let main = col().grow(1.0).w(0.0).h_full().child(bar);
    el().w_full()
        .h_full()
        .on_mount(act)
        .child(row().w_full().h_full().children(sidebar).child(main))
}

fn act(app: &mut App, tx: &mut Tx) {
    let scene = std::env::var("SCENE").unwrap_or_default();
    let here: EnvironmentId = Arc::from("fixtures");
    for environment in app.environments.keys().cloned().collect::<Vec<_>>() {
        app.emit(tx, Connected(environment));
    }
    for word in scene.split(',') {
        match word {
            "pressure" => {
                let reading = memory(app);
                set_host_pressure(app, tx, &here, Some(&reading));
            }
            "laptop" => {
                let laptop = json!({ "cpu": "severe", "memory": "elevated",
                    "macOSMemory": { "since": "x", "agentBytes": 6 * GIB },
                    "heaviestAgents": [{ "threadId": null, "agent": "codex",
                        "memoryBytes": 3 * GIB, "cpuCores": 2.5 }] });
                set_host_pressure(app, tx, &Arc::from("laptop"), Some(&laptop));
            }
            "updating" => updates(app, tx, "running"),
            "failed" => updates(app, tx, "failed"),
            "unchanged" => updates(app, tx, "unchanged"),
            "updated" => updates(app, tx, "succeeded"),
            "undo" => {
                show_undo(app, tx, UndoAction::Settled, |_, _| {});
                show_undo(app, tx, UndoAction::Settled, |_, _| {});
            }
            "server-updating" => server_update(app, Progress::Running(Stage::Restarting)),
            "server-failed" => server_update(app, Progress::Failed("No room left.")),
            "available" => app_update(app, UpdateStage::Available),
            "downloading" => app_update(app, UpdateStage::Downloading(0.4)),
            "ready" => app_update(app, UpdateStage::Ready),
            "closed" => toggle(app, tx),
            "scoped" => {
                let keys = scope(app).pickable().take(2).map(|group| group.key.clone()).collect();
                set_scope(app, tx, keys);
            }
            "usage" => app.emit(tx, Navigate(Route::Page("usage"))),
            "machines" => app.emit(tx, Navigate(Route::Page("machines"))),
            _ => {}
        }
    }
}

fn memory(app: &App) -> Value {
    let threads = app.get::<Store>().threads().take(2).enumerate();
    let agents = threads.map(|(at, (_, thread))| {
        json!({ "threadId": &*thread.id, "agent": "claude",
            "memoryBytes": (4 - at as u64) * GIB, "cpuCores": null })
    });
    let agents: Vec<Value> = agents.collect();
    json!({ "memory": "severe", "cpu": "none", "io": "none", "disk": "severe",
        "diskFreeBytes": GIB, "heaviestAgents": agents,
        "severeSince": { "memory": "1", "disk": "2" } })
}

fn updates(app: &mut App, tx: &mut Tx, status: &str) {
    let state = json!({ "status": status, "finishedAt": "2026-01-02", "message": null });
    let provider = json!({ "driver": "claudeAgent", "checkedAt": "2026-01-01", "version": "2.1.0",
        "versionAdvisory": { "latestVersion": "2.1.0" }, "updateState": state });
    let provider: ServerProvider = serde_json::from_value(provider).unwrap();
    set_provider_updates(app, tx, &[provider]);
}

fn server_update(app: &mut App, progress: Progress) {
    t3_server_updates::pretend(app, "fixtures", "Workstation", progress);
}

fn app_update(app: &mut App, stage: UpdateStage) {
    let warning = ("Running under emulation".into(), "Get the build made for this chip.".into());
    let warning = (stage == UpdateStage::Available).then_some(warning);
    let label = match stage {
        UpdateStage::Ready => "Restart to update",
        UpdateStage::Downloading(_) => "Downloading update (40%)",
        _ => "Update available",
    };
    app.insert(AppUpdate {
        stage,
        label: label.into(),
        failed: false,
        tooltip: "Update".into(),
        press: |_, _| {},
        warning,
    });
}
