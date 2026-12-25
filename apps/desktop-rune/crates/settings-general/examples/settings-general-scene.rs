//! The settings window on one page:
//! `PAGE=labs cargo run -p t3-settings-general --example settings-general-scene -- --settle --snap out.png`.
//! Under `scripts/test-server.sh` it shows that server (`--realtime --at 6` instead of
//! `--settle`), and `SEED=1` puts a project with an archived thread there. Otherwise projects are
//! made up. `DESKTOP=1` adds the app's own update state. `MIC=ask` or `MIC=denied` is the system's
//! answer about the microphone.

use rune::privacy::{self, Permission, PermissionStatus};
use rune::{Cx, El, Tx, el};
use t3_core::intent::Navigate;
use t3_core::{App, Route, Slot, ThreadRef, demo};
use t3_store::{Id, ModelSelection, NewProject, NewThread, archive, create_project, create_thread};

fn main() {
    demo::run("Settings", (1100.0, 780.0), setup, view);
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-general-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    let served = std::env::var_os("T3_URL").is_some();
    if served {
        t3_backend::register(app);
    } else {
        t3_store::fixtures::fill(app);
    }
    t3_sidebar_chrome::register(app);
    t3_native::register(app);
    t3_settings_general::register(app);
    if std::env::var_os("DESKTOP").is_some() {
        t3_desktop::register(app);
    }
    if let Ok(answer) = std::env::var("MIC") {
        let asks = answer == "ask";
        let status = if asks { PermissionStatus::NotDetermined } else { PermissionStatus::Denied };
        privacy::set_headless_status(Permission::Microphone, status);
        privacy::set_headless_request_result(Permission::Microphone, PermissionStatus::Granted);
    }
    let page = std::env::var("PAGE").unwrap_or_else(|_| "general".into());
    let route = Route::Settings(page.leak());
    app.modal = Some(route.clone());
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, Navigate(route));
        // There is no sidebar here for its button to sit on.
        t3_sidebar_chrome::toggle(app, tx);
        if let Ok(id) = std::env::var("OPEN") {
            t3_settings_general::open_setting(app, tx, id.leak());
        }
    });
    if served && std::env::var_os("SEED").is_some() {
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(2));
            handle.update(seed);
        });
    }
}

fn seed(app: &mut App, tx: &mut Tx) {
    let here = app.environments.keys().next().expect("a server").clone();
    let folder =
        std::env::temp_dir().join(format!("settings-general-{}/atlas", std::process::id()));
    let project = NewProject {
        title: "Atlas".into(),
        workspace_root: folder.display().to_string(),
        create_folder: true,
        ..NewProject::default()
    };
    let made = std::rc::Rc::new(std::cell::OnceCell::new());
    let id = made.clone();
    let new = create_project(app, tx, &here.clone(), project, move |app, tx, result| {
        result.expect("creates a project");
        let project: Id = id.get().cloned().expect("its id");
        for title in ["Fix the login redirect", "Try the new release notes"] {
            let at = ThreadRef { environment: here.clone(), thread: t3_store::new_id() };
            let model = ModelSelection {
                instance_id: "codex".into(),
                model: "gpt-5".into(),
                ..ModelSelection::default()
            };
            let thread = NewThread {
                project: project.clone(),
                title: title.into(),
                model_selection: model,
                id: Some(at.thread.clone()),
                ..NewThread::default()
            };
            create_thread(app, tx, &here, thread, move |app, tx, result| {
                result.expect("creates a thread");
                archive(app, tx, &at, |app, tx, result| {
                    result.expect("archives it");
                    app.emit(tx, Navigate(Route::Settings("archived")));
                });
            });
        }
    });
    let _ = made.set(new);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Some(Route::Settings(page)) = app.modal else { return el() };
    let content = app.slot(&Slot::Settings(page), cx).unwrap_or_else(el);
    t3_settings_general::frame(app, cx, page, content)
}
