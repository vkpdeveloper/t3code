//! One settings page on the throwaway server: `PAGE=maintenance scripts/test-server.sh
//! <this example> --realtime --at 5 --snap out.png`. `PROJECT=1` chooses the project it makes.

use rune::{Cx, El, ScrollSpec, col, row};
use t3_core::{App, Environment, EnvironmentId, Route, Slot, demo, intent};
use t3_settings_general::scope;

const PAGES: [&str; 9] = [
    "maintenance",
    "worktrees",
    "diagnostics",
    "projects",
    "browser",
    "devices",
    "snap-shot",
    "voice",
    "storage",
];

fn main() {
    let width = std::env::var("WIDTH").ok().and_then(|width| width.parse().ok()).unwrap_or(900.0);
    let height = std::env::var("HEIGHT").ok().and_then(|h| h.parse().ok()).unwrap_or(1000.0);
    demo::run("Settings", (width, height), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let Route::Settings(page) = app.route else { return col() };
    let room = std::env::var("ROOM").ok().and_then(|room| room.parse().ok()).unwrap_or(832.0);
    let page = app.slot(&Slot::Settings(page), cx).unwrap_or_else(col);
    let page = col().w_full().max_w(room).padding(16.0).child(page);
    col()
        .key("page")
        .w_full()
        .h_full()
        .scroll(ScrollSpec::default())
        .child(row().w_full().justify_center().child(page.shrink().grow(1.0)))
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-system-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    t3_settings_general::register(app);
    t3_settings_system::register(app);
    app.on::<intent::Navigate>(|app, _, to| app.route = to.0.clone());
    app.on::<t3_prefs::SaveFailed>(|_, _, failed| eprintln!("save failed: {}", failed.message));
    let wanted = std::env::var("PAGE").unwrap_or_default();
    let page = PAGES.iter().find(|page| **page == wanted).unwrap_or(&PAGES[0]);
    app.route = Route::Settings(page);
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        connect(app, url, &token, folder.join("project"));
    }
}

fn connect(app: &mut App, url: String, token: &str, root: std::path::PathBuf) {
    let home = EnvironmentId::from("local");
    let session = t3_core::session::Session::sign_in(&url, token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment =
        Environment { label: "Workshop".into(), http_base: url, access_token, client };
    app.environments.insert(home.clone(), environment);
    std::fs::create_dir_all(&root).expect("a temp folder");
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx| {
        app.emit(tx, intent::Connected(home.clone()));
        let new = t3_store::NewProject {
            title: "Atlas".into(),
            workspace_root: root.display().to_string(),
            ..t3_store::NewProject::default()
        };
        t3_store::create_project(app, tx, &home, new, move |app, _, result| {
            result.expect("a project");
            if std::env::var_os("PROJECT").is_some() {
                t3_ui::after(app, std::time::Duration::from_millis(500), |app, tx| {
                    let project = scope::projects(app).first().map(|group| group.key.clone());
                    let selection = scope::Selection { project, ..scope::Selection::default() };
                    scope::select(app, tx, selection);
                });
            }
        });
    });
}
