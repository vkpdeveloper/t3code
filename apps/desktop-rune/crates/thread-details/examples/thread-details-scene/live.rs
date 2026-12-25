//! A thread in a small Git repository on a real, empty server.

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

use rune::Tx;
use t3_core::{App, Environment, EnvironmentId, Route, ThreadRef, intent};
use t3_store::{ModelSelection, NewProject, NewThread, create_project, create_thread, new_id};

pub fn connect(app: &mut App, url: String, token: &str, folder: &Path) {
    let home = EnvironmentId::from("local");
    let session = t3_core::session::Session::sign_in(&url, token).expect("signs in");
    let client = session.connect(|_| {}).expect("connects");
    let access_token = session.access_token.clone();
    let environment = Environment { label: "Test".into(), http_base: url, access_token, client };
    app.environments.insert(home.clone(), environment);

    let root = folder.join("project");
    std::fs::create_dir_all(&root).expect("a temp folder");
    let git = |args: &[&str]| {
        let done = Command::new("git").current_dir(&root).args(args).output().expect("git");
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    git(&["init", "-b", "feat/import"]);
    std::fs::write(root.join("notes.txt"), "one\n").expect("a temp file");
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=scene",
        "-c",
        "user.email=scene@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-m",
        "Start",
    ]);
    std::fs::write(root.join("notes.txt"), "two\nthree\n").expect("a temp file");

    let thread = ThreadRef { environment: home.clone(), thread: new_id() };
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        crate::show_all(app, tx);
        app.emit(tx, intent::Connected(home.clone()));
        let new = NewProject {
            title: "Atlas".into(),
            workspace_root: root.display().to_string(),
            ..NewProject::default()
        };
        let project = Rc::new(RefCell::new(None));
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
            create_thread(app, tx, &environment, new, move |app, tx, result| {
                result.expect("a thread");
                t3_store::open_thread(app, &thread);
                app.route = Route::Thread(thread);
                tx.animated();
            });
        });
        *project.borrow_mut() = Some(id);
    });
}
