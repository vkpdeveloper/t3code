//! The browser panel alone, on the server `scripts/test-server.sh` starts (run with `--realtime`).
//! `OPEN` is the address to open. Without a server it shows a thread of the fixtures.

use rune::{Cx, El};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, demo, intent};
use t3_store::*;

fn main() {
    demo::run("Browser", (760.0, 640.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    match &app.route {
        Route::Thread(thread) => t3_preview::panel(app, cx, thread),
        _ => rune::el(),
    }
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("browser-scene-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_ui::register(app);
    t3_preview::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<intent::AttachFiles>(|_, _, it| eprintln!("attach {:?}", it.paths));
    app.on::<intent::AddContext>(|_, _, it| eprintln!("context [{}]\n{}", it.label, it.body));
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        return live(app, url, &token, &folder);
    }
    app.route = Route::Thread(fixtures::fill(app).long);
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
            let thread = ThreadRef { environment: environment.clone(), thread: new_id() };
            let new = NewThread {
                project,
                title: "Check the shop".into(),
                model_selection: ModelSelection {
                    instance_id: "codex".into(),
                    model: "gpt-5".into(),
                    ..ModelSelection::default()
                },
                id: Some(thread.thread.clone()),
                ..NewThread::default()
            };
            create_thread(app, tx, &environment, new, move |app, tx, result| {
                result.expect("a thread");
                app.route = Route::Thread(thread.clone());
                if let Ok(url) = std::env::var("OPEN") {
                    t3_preview::open_url(app, tx, &thread, &url);
                }
            });
        });
        *project.borrow_mut() = Some(id);
    });
}
