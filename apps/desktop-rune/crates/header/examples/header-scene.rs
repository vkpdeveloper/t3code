//! The header alone. `SCENE` names another thread of the fixtures; with `T3_URL` and `T3_TOKEN` set by
//! `scripts/test-server.sh` it shows a project on that server instead of the fixtures (add
//! `--realtime`).

use rune::{Cx, El, KeyEvent, Tx, col, el, row};
use t3_core::{App, Environment, EnvironmentId, Route, Slot, ThreadRef, demo, intent};
use t3_store::*;

fn main() {
    demo::run("Header", (1200.0, 700.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let header = app.slot(&Slot::Header, cx).unwrap_or_else(el);
    let line = el().w_full().h(1.0).fill(app.colors.hairline);
    let panel = app.slot(&Slot::RightPanel, cx).unwrap_or_else(el);
    // Stands in for the sidebar, whose button is drawn over the window's corner.
    let sidebar = el().w(240.0).h_full().fill(app.colors.surface);
    let thread = col().key("thread").grow(1.0).min_w(0.0).h_full().child(header).child(line);
    // The demo window does not pass keys to `app.on_key`, as the app's own does.
    row()
        .w_full()
        .h_full()
        .key("window")
        .focusable(true)
        .on_key(|app: &mut App, key: &KeyEvent, tx: &mut Tx| t3_prefs::keys::on_key(app, key, tx))
        .child(sidebar.key("sidebar"))
        .child(thread)
        .child(panel)
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("header-scene-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_git_actions::register(app);
    t3_terminal::register(app);
    t3_right_panel::register(app);
    t3_thread_details::register(app);
    t3_header::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    app.on::<intent::Navigate>(|app, _, to| app.route = to.0.clone());
    app.on::<t3_prefs::SaveFailed>(|_, _, failed| eprintln!("save failed: {}", failed.message));
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        return live(app, url, &token, &folder);
    }
    let found = fixtures::fill(app);
    let thread = std::env::var("SCENE").map_or(found.long.thread, Id::from);
    app.route = Route::Thread(ThreadRef { environment: found.long.environment, thread });
}

fn live(app: &mut App, url: String, token: &str, folder: &std::path::Path) {
    let home = EnvironmentId::from("local");
    let session = t3_core::session::Session::sign_in(&url, token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Test".into(), http_base: url, access_token, client };
    app.environments.insert(home.clone(), environment);

    let root = folder.join("project");
    std::fs::create_dir_all(&root).expect("a temp folder");
    std::fs::write(root.join("t3.json"), T3_JSON).expect("a temp file");
    let thread = ThreadRef { environment: home.clone(), thread: new_id() };
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx| {
        app.emit(tx, intent::Connected(home.clone()));
        let new = NewProject {
            title: "Atlas".into(),
            workspace_root: root.display().to_string(),
            ..NewProject::default()
        };
        let project = std::rc::Rc::new(std::cell::RefCell::new(None));
        let (made, environment) = (project.clone(), home.clone());
        let id = create_project(app, tx, &home, new, move |app, tx, result| {
            result.expect("a project");
            let Some(project) = made.borrow_mut().take() else { return };
            let new = NewThread {
                project,
                title: "Speed up the importer".into(),
                model_selection: ModelSelection {
                    instance_id: "codex".into(),
                    model: "gpt-5".into(),
                    ..ModelSelection::default()
                },
                id: Some(thread.thread.clone()),
                ..NewThread::default()
            };
            t3_prefs::server::update(app, tx, &environment, |settings| {
                settings.thread_groups_enabled = true;
            });
            app.route = Route::Thread(thread.clone());
            create_thread(app, tx, &environment, new, |_, _, result| result.expect("a thread"));
        });
        *project.borrow_mut() = Some(id);
    });
}

const T3_JSON: &str = r#"{
  // Shared with everyone who clones this.
  "scripts": [
    { "name": "Dev server", "command": "tail -f /dev/null", "icon": "play" },
    { "name": "Test", "command": "bun test", "icon": "test" },
  ],
}"#;
