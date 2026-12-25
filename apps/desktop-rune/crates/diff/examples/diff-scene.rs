//! The panel over a real checkout on a throwaway server:
//! `FOLDER=/path/to/checkout scripts/test-server.sh cargo run -p t3-diff --example diff-scene -- --realtime ..`.
//! With `INLINE` set, the short diff other features draw, which needs no server.

use rune::{Cx, El, Tx, col, el, text};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent, session::Session};
use t3_diff::InlineDiff;
use t3_settings_appearance::library::Mode;
use t3_store::{
    ModelSelection, NewProject, NewThread, Store, create_project, create_thread, new_id,
};
use t3_ui::font;

struct Live(ThreadRef);

/// What the composer would attach.
#[derive(Default)]
struct Attached(Vec<String>);

fn main() {
    let size = std::env::var("SIZE").ok().and_then(|size| {
        let (width, height) = size.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    });
    t3_core::demo::run("Diff", size.unwrap_or((900.0, 700.0)), setup, view);
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let prefs = std::env::temp_dir().join(format!("diff-scene-{}", std::process::id()));
    t3_prefs::register_in(app, &prefs);
    t3_store::register(app);
    t3_diff::register(app);
    t3_settings_appearance::register(app);
    let light = std::env::var("THEME").is_ok_and(|theme| theme == "light");
    let mode = if light { Mode::Light } else { Mode::Dark };
    t3_settings_appearance::library::set_mode(app, &mut Tx::default(), mode);
    app.insert(Attached::default());
    app.on::<intent::AddContext>(|app, _, context| {
        println!("context: {}\n{}", context.label, context.body);
        app.get_mut::<Attached>().0.push(context.label.clone());
    });
    app.on::<intent::OpenPanel>(|_, _, open| println!("open: {:?}", open.panel));
    if std::env::var("INLINE").is_ok() {
        return;
    }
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
        if let Err(error) = result {
            println!("project: {error}");
        }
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
    create_thread(app, tx, &thread.environment, new, |_, _, result| {
        if let Err(error) = result {
            println!("thread: {error}");
        }
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    if std::env::var("INLINE").is_ok() {
        return inline(app);
    }
    let thread = &app.get::<Live>().0;
    let store = app.get::<Store>();
    let folder = var("FOLDER");
    let has_project = store.projects().any(|(_, project)| project.workspace_root == folder);
    let page = col().key("page").w_full().h_full().on_mount(begin);
    if store.thread(thread).is_some() {
        let attached = app.get::<Attached>().0.iter().map(|label| text(label).font(font::SMALL));
        return page
            .children(attached)
            .child(col().w_full().grow(1.0).min_h(0.0).child(t3_diff::panel(app, cx, thread)));
    }
    page.children(has_project.then(|| el().key("project").on_mount(add_thread)))
}

fn inline(app: &App) -> El {
    let old =
        "use std::fs;\n\nfn main() {\n    let name = \"old\";\n    println!(\"{name}\");\n}\n";
    let new = "use std::fs;\n\nfn main() {\n    let name = \"new\";\n    println!(\"hello {name}\");\n    fs::write(\"out.txt\", name).expect(\"a place to write to that is long enough to be cut off at the right\");\n}\n";
    let one = InlineDiff::between("src/main.rs", old, new);
    let long: String = (0..60).map(|n| format!("export const value{n} = {n};\n")).collect();
    let two = InlineDiff::between("src/values.ts", "", &long);
    col()
        .w_full()
        .padding(16.0)
        .gap(16.0)
        .child(t3_diff::inline(app, "one", &one, 40))
        .child(t3_diff::inline(app, "two", &two, 12))
}
