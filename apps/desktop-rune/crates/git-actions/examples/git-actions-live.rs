//! The header button over a real checkout on a throwaway server:
//! `scripts/test-server.sh cargo run -p t3-git-actions --example git-actions-live -- --realtime ...`
//! with the checkout's path in `FOLDER`.

use rune::{Cx, El, Tx, col, el, row};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent, session::Session};
use t3_git_actions::control;
use t3_store::{
    ModelSelection, NewProject, NewThread, Store, create_project, create_thread, new_id,
};

struct Live(ThreadRef);

fn main() {
    t3_core::demo::run("Git actions", (900.0, 640.0), setup, view);
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join("git-actions-live"));
    t3_store::register(app);
    t3_git_actions::register(app);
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
    let thread = app.get::<Live>().0.clone();
    app.emit(tx, intent::Connected(thread.environment.clone()));
    let new =
        NewProject { title: "Demo".into(), workspace_root: var("FOLDER"), ..NewProject::default() };
    create_project(app, tx, &thread.environment.clone(), new, |_, _, result| {
        println!("project: {result:?}");
    });
}

fn add_thread(app: &mut App, tx: &mut Tx) {
    let thread = app.get::<Live>().0.clone();
    let folder = var("FOLDER");
    let project = app
        .get::<Store>()
        .projects()
        .find(|(_, project)| project.workspace_root == folder)
        .map(|(_, project)| project.id.clone())
        .expect("the project is there");
    let new = NewThread {
        project,
        title: "Live".into(),
        model_selection: ModelSelection {
            instance_id: "codex".into(),
            model: "gpt-5".into(),
            ..ModelSelection::default()
        },
        id: Some(thread.thread.clone()),
        ..NewThread::default()
    };
    create_thread(app, tx, &thread.environment, new, |_, _, result| println!("thread: {result:?}"));
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let thread = &app.get::<Live>().0;
    let store = app.get::<Store>();
    let folder = var("FOLDER");
    let has_project = store.projects().any(|(_, project)| project.workspace_root == folder);
    let page = col().w_full().h_full().on_mount(begin);
    if store.thread(thread).is_some() {
        let bar = row().w_full().h(48.0).px(16.0).items_center().child(el().grow(1.0));
        return page.child(bar.child(control(app, cx, thread)));
    }
    page.children(has_project.then(|| el().key("project").on_mount(add_thread)))
}
