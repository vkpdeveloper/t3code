//! One settings page on the throwaway server, with a project and some settings to show:
//! `PAGE=tools scripts/test-server.sh <this example> --realtime --at 5 --snap out.png`.
//! `EMPTY=1` leaves the server as it starts.

use rune::{Cx, El, ScrollSpec, col, row};
use serde_json::{Value, json};
use t3_core::{App, Environment, EnvironmentId, Route, Slot, demo, intent};
use t3_settings_general::scope::{self, Selection};

fn main() {
    demo::run("Settings", (1100.0, 900.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Route::Settings(page) = app.route else { return col() };
    let page = app.slot(&Slot::Settings(page), cx).unwrap_or_else(col);
    let page = col().w_full().max_w(832.0).padding(24.0).child(page);
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .child(row().w_full().justify_center().child(page.shrink().grow(1.0)))
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-tools-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_settings_general::register(app);
    t3_settings_tools::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<intent::Navigate>(|app, _, to| app.route = to.0.clone());
    app.on::<t3_prefs::SaveFailed>(|_, _, failed| eprintln!("save failed: {}", failed.message));
    app.route = Route::Settings(match std::env::var("PAGE").as_deref() {
        Ok("keybindings") => "keybindings",
        Ok("source-control") => "source-control",
        Ok("scheduled-tasks") => "scheduled-tasks",
        Ok("secrets") => "secrets",
        _ => "tools",
    });
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        connect(app, url, &token, folder.join("project"));
    }
}

fn connect(app: &mut App, url: String, token: &str, root: std::path::PathBuf) {
    let home = EnvironmentId::from("local");
    let session = t3_core::session::Session::sign_in(&url, token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Test".into(), http_base: url, access_token, client };
    app.environments.insert(home.clone(), environment);
    std::fs::create_dir_all(&root).expect("a temp folder");
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx| {
        app.emit(tx, intent::Connected(home.clone()));
        if std::env::var_os("EMPTY").is_some() {
            return;
        }
        let new = t3_store::NewProject {
            title: "Atlas".into(),
            workspace_root: root.display().to_string(),
            ..t3_store::NewProject::default()
        };
        let id = std::rc::Rc::new(std::cell::RefCell::new(None::<t3_store::Id>));
        let (made, environment) = (id.clone(), home.clone());
        let project = t3_store::create_project(app, tx, &home, new, move |app, tx, result| {
            result.expect("a project");
            let Some(project) = made.borrow_mut().take() else { return };
            fill(app, &environment, &format!("{project}"));
            if std::env::var_os("IN_PROJECT").is_some() {
                let project = scope::projects(app).first().map(|group| group.key.clone());
                scope::select(app, tx, Selection { project, ..Selection::default() });
            }
        });
        *id.borrow_mut() = Some(project);
    });
}

fn fill(app: &App, environment: &str, project: &str) {
    let ask = |method: &str, input: Value| {
        let name = method.to_owned();
        app.call(environment, method, input, move |_, _, answer| {
            if let Err(why) = answer {
                eprintln!("{name}: {why}");
            }
        });
    };
    let secret = |name: &str| json!({"name": name, "value": "not-a-real-one", "sensitive": true});
    ask(
        "server.updateSettings",
        json!({"patch": {
            "mcpServers": {
                "docs": {"enabled": true, "transport": {"type": "stdio", "command": "docs-server",
                    "args": ["--root", "/srv/docs"], "env": [secret("DOCS_TOKEN")]}},
                "tracker": {"enabled": true, "transport": {"type": "http",
                    "url": "http://127.0.0.1:1/a/rather/long/address/that/does/not/fit/on/one/line/mcp",
                    "headers": [secret("Authorization")]}},
                "old-search": {"enabled": false, "transport": {"type": "stdio", "command": "search",
                    "args": [], "env": []}},
            },
            "secretProviders": {
                "personal": {"kind": "one_password", "label": "Personal",
                    "config": {"account": "my.1password.com"}},
            },
            "sourceControlWritingStyle": {"mode": "custom", "customInstructions": "Keep it short."},
            "branchNamingMode": "custom",
        }}),
    );
    ask(
        "server.updateSettings",
        json!({"patch": {"setProjectMcpServer": {
        "projectId": project, "name": "atlas-db", "server": {"enabled": true,
        "transport": {"type": "stdio", "command": "atlas-db", "args": [], "env": []}}}}}),
    );
    let task = |title: &str, prompt: &str, schedule: Value| {
        json!({"title": title, "prompt": prompt, "enabled": false, "schedule": schedule,
            "projectId": project, "threadId": null, "workspaceStrategy": {"type": "root"},
            "modelSelection": {"instanceId": "codex", "model": "gpt-5"},
            "runtimeMode": "full-access", "interactionMode": "default", "creationSource": "web"})
    };
    let hook = task(
        "Triage alerts",
        "Handle this webhook:\n{{body}}",
        json!({"type": "webhook", "signature": null, "maxDeliveryAgeMinutes": null}),
    );
    let first = task(
        "Nightly dependency check",
        "Update outdated dependencies and open a PR if tests pass.",
        json!({"type": "fixed_time", "timeOfDay": "02:00", "weekdays": [1, 2, 3, 4, 5]}),
    );
    let base = app.environments[environment].http_base.clone();
    let home = environment.to_owned();
    app.call(environment, "scheduledTasks.upsert", hook, move |app, _, answer| {
        let made = answer.expect("a webhook task");
        let path = made["task"]["webhook"]["path"].as_str().expect("a path").to_owned();
        // The task is paused, so the server only writes down that this came in.
        std::thread::spawn(move || post(&base, &path));
        app.call(&home, "scheduledTasks.upsert", first, |_, _, answer| {
            answer.expect("a task");
        });
    });
}

fn post(base: &str, path: &str) {
    use std::io::{Read, Write};
    let host = base.trim_start_matches("http://").trim_end_matches('/');
    let body = r#"{"action": "opened", "alert": {"title": "Disk is almost full"}}"#;
    let mut stream = std::net::TcpStream::connect(host).expect("the test server");
    let length = body.len();
    write!(
        stream,
        "POST {path}?from=scene HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n\
         Content-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )
    .expect("sends");
    let _ = stream.read_to_string(&mut String::new());
}
