//! The toolbar over real checkouts on a throwaway server:
//! `scripts/test-server.sh cargo run -p t3-branch --example branch-scene -- --realtime --snap out.png`.
//! `FOLDER` holds the repositories it makes. `SCENE=thread` shows a thread that is on the server
//! and has a worktree, instead of a draft. Everything else opens by `--script`.

use std::path::{Path, PathBuf};
use std::process::Command;

use rune::{Cx, El, Tx, col, el, row, text};
use t3_branch::{begin_draft, draft, launches, toolbar, workspace};
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent, session::Session};
use t3_store::{
    ModelSelection, NewProject, NewThread, Store, create_project, create_thread, new_id,
    set_workspace,
};
use t3_ui::font;

struct Live {
    folder: PathBuf,
}

fn main() {
    t3_core::demo::run("Branch", (900.0, 640.0), setup, view);
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git").arg("-C").arg(folder).args(args).output().expect("git runs");
    assert!(done.status.success(), "{args:?}: {}", String::from_utf8_lossy(&done.stderr));
}

fn repository(folder: &Path, name: &str, branches: usize) {
    let root = folder.join(name);
    if root.exists() {
        return;
    }
    std::fs::create_dir_all(&root).expect("a folder");
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Test"]);
    git(&root, &["config", "user.email", "test@example.invalid"]);
    git(&root, &["commit", "-q", "--allow-empty", "-m", "First"]);
    let host = std::env::var("HOST_URL").unwrap_or_else(|_| "https://git.invalid/acme".into());
    git(&root, &["remote", "add", "origin", &format!("{host}/{name}.git")]);
    for at in 0..branches {
        git(&root, &["branch", &format!("feat/branch-{at:03}")]);
    }
    git(&root, &["branch", "fix/a-rather-long-branch-name-that-has-to-be-cut-somewhere"]);
    git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(&root, &["update-ref", "refs/remotes/origin/feat/only-remote", "HEAD"]);
    let tree = folder.join(format!("{name}-tree"));
    git(&root, &["worktree", "add", "-q", "-b", "feat/tree", &tree.display().to_string()]);
}

fn setup(app: &mut App) {
    t3_ui::register(app);
    let folder = PathBuf::from(var("FOLDER"));
    t3_prefs::register_in(app, &folder.join("prefs"));
    t3_store::register(app);
    t3_branch::register(app);
    // The app's shell does this.
    app.on::<intent::Navigate>(|app, _, intent::Navigate(route)| app.route = route.clone());
    repository(&folder, "atlas", 130);
    repository(&folder, "harbor", 3);
    let session = Session::sign_in(&var("T3_URL"), &var("T3_TOKEN")).expect("signs in");
    // The same server twice stands in for two machines with the same repositories.
    for (id, label) in [("local", "Local"), ("studio", "Studio")] {
        let client = session.connect(|why| println!("closed: {why}")).expect("connects");
        let environment = Environment {
            label: label.into(),
            http_base: var("T3_URL"),
            access_token: session.access_token.clone(),
            client,
        };
        app.environments.insert(id.into(), environment);
    }
    app.insert(Live { folder });
}

fn begin(app: &mut App, tx: &mut Tx) {
    let folder = app.get::<Live>().folder.clone();
    for id in ["local", "studio"] {
        app.emit(tx, intent::Connected(id.into()));
    }
    for name in ["harbor", "atlas"] {
        let new = NewProject {
            title: name.into(),
            workspace_root: folder.join(name).display().to_string(),
            ..NewProject::default()
        };
        create_project(app, tx, &"local".into(), new, |_, _, result| {
            println!("project: {result:?}");
        });
    }
}

fn start(app: &mut App, tx: &mut Tx) {
    let home = EnvironmentId::from("local");
    let atlas = app.get::<Store>().projects().find(|(_, project)| &*project.title == "atlas");
    let project = atlas.map(|(_, project)| project.id.clone()).expect("the project is there");
    let thread = ThreadRef { environment: home.clone(), thread: new_id() };
    app.emit(tx, intent::Navigate(Route::Thread(thread.clone())));
    if std::env::var("SCENE").as_deref() != Ok("thread") {
        return begin_draft(app, tx, &thread, project);
    }
    let tree = app.get::<Live>().folder.join("atlas-tree").display().to_string();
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
    create_thread(app, tx, &home, new, move |app, tx, result| {
        println!("thread: {result:?}");
        set_workspace(app, tx, &thread, Some("feat/tree"), Some(&tree), |_, _, result| {
            println!("workspace: {result:?}");
        });
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let ready = app.get::<Store>().projects().count() >= 4;
    let mut page = col().w_full().h_full().justify_end().padding(24.0).gap(8.0).on_mount(begin);
    if ready {
        page = page.child(el().key("start").on_mount(start));
    }
    let Route::Thread(thread) = &app.route else { return page };
    // What the composer would send, to see that a pick arrived.
    let says = match workspace(app, thread) {
        Ok(workspace) => format!("{workspace:?}"),
        Err(why) => why,
    };
    let facts = format!("launches: {}\n{:?}\n{says}", launches(app, thread), draft(app, thread));
    let field = row().w_full().h(72.0).radius(12.0).border(1.0, c.hairline).fill(c.surface);
    page.child(text(facts).key("facts").font(font::MONO).color(c.text_faint).wrap())
        .child(field)
        .child(row().w_full().child(toolbar(app, cx, thread)))
}
