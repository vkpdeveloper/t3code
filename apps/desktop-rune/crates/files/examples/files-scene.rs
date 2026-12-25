//! The panel over a real folder on a throwaway server:
//! `scripts/test-server.sh cargo run -p t3-files --example files-scene -- --realtime ...` with the
//! folder's path in `FOLDER`. `REMOTE=1` treats the server as one on another machine.

use rune::{Cx, El, Tx, el};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent, session::Session};
use t3_settings_appearance::library::Mode;
use t3_store::{
    ModelSelection, NewProject, NewThread, Store, create_project, create_thread, new_id,
};

struct Live(ThreadRef);

fn main() {
    t3_core::demo::run("Files", (360.0, 720.0), setup, view);
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn setup(app: &mut App) {
    let state = t3_prefs::state_dir();
    assert!(state.starts_with(std::env::temp_dir()), "{} is not a test folder", state.display());
    // Folders opened in an earlier run would be open again.
    if std::env::var("KEEP").is_err() {
        let _ = std::fs::remove_dir_all(&state);
    }
    std::fs::create_dir_all(&state).expect("makes the state folder");
    let id = if std::env::var("REMOTE").is_ok() { "elsewhere" } else { "local" };
    std::fs::write(state.join("environment-id"), id).expect("writes the id");
    t3_ui::register(app);
    t3_prefs::register_in(app, &state);
    t3_store::register(app);
    t3_files::register(app);
    t3_settings_appearance::register(app);
    let light = std::env::var("THEME").is_ok_and(|theme| theme == "light");
    let mode = if light { Mode::Light } else { Mode::Dark };
    t3_settings_appearance::library::set_mode(app, &mut Tx::default(), mode);
    app.on::<t3_files::PreviewFile>(|_, _, file| println!("preview: {}", file.path));
    app.on::<intent::OpenPanel>(|_, _, open| println!("open: {:?}", open.panel));
    app.on::<intent::InsertText>(|_, _, insert| println!("insert: {:?}", insert.text));

    let session = Session::sign_in(&var("T3_URL"), &var("T3_TOKEN")).expect("signs in");
    let client = session.connect(|why| println!("closed: {why}")).expect("connects");
    let home = EnvironmentId::from("local");
    let environment = Environment {
        label: "Test".into(),
        http_base: var("T3_URL"),
        access_token: session.access_token.clone(),
        client,
    };
    app.environments.insert(home.clone(), environment);
    let thread = ThreadRef { environment: home, thread: new_id() };
    app.route = Route::Thread(thread.clone());
    app.insert(Live(thread));
}

fn begin(app: &mut App, tx: &mut Tx) {
    let home = app.get::<Live>().0.environment.clone();
    app.emit(tx, intent::Connected(home.clone()));
    let new = NewProject {
        title: "Atlas".into(),
        workspace_root: var("FOLDER"),
        ..NewProject::default()
    };
    create_project(app, tx, &home, new, |_, _, result| result.expect("makes the project"));
}

fn add_thread(app: &mut App, tx: &mut Tx) {
    let thread = app.get::<Live>().0.clone();
    let project = app.get::<Store>().projects().next().map(|(_, project)| project.id.clone());
    let new = NewThread {
        project: project.expect("the project is there"),
        title: "Live".into(),
        model_selection: ModelSelection {
            instance_id: "codex".into(),
            model: "gpt-5".into(),
            ..ModelSelection::default()
        },
        id: Some(thread.thread.clone()),
        ..NewThread::default()
    };
    create_thread(app, tx, &thread.environment, new, |_, _, result| {
        result.expect("makes the thread");
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let thread = app.get::<Live>().0.clone();
    let store = app.get::<Store>();
    let page = el().w_full().h_full().on_mount(begin);
    if store.thread(&thread).is_some() {
        return page.child(t3_files::panel(app, cx, &thread));
    }
    let has_project = store.projects().next().is_some();
    page.children(has_project.then(|| el().key("project").on_mount(add_thread)))
}
