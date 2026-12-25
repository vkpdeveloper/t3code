//! Follows a throwaway server through the store, without a window:
//! `scripts/test-server.sh cargo run -p t3-store --example store-live`.

use std::time::{Duration, Instant};

use rune::{AppSpec, Env, Runtime, el};
use t3_core::{App, Environment, EnvironmentId, ThreadRef, intent, session::Session};
use t3_store::*;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Runs the app until `ready` says so.
fn wait(rt: &mut Runtime<App>, what: &str, ready: impl Fn(&Store) -> bool) -> Result<(), Error> {
    let started = Instant::now();
    while !ready(rt.state.get::<Store>()) {
        if started.elapsed() > Duration::from_secs(15) {
            return Err(format!("still waiting: {what}").into());
        }
        std::thread::sleep(Duration::from_millis(4));
        rt.frame(0.004);
    }
    println!("{:>5} ms  {what}", started.elapsed().as_millis());
    Ok(())
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("store-live-{}", std::process::id()));
    let home = EnvironmentId::from("local");

    let app = rune::App::new(AppSpec::new("live", (320.0, 240.0), App::default, |_, _| el()));
    let handle = app.handle();
    let session = Session::sign_in(&url, &token)?;
    let client = {
        let (handle, home) = (handle.clone(), home.clone());
        session.connect(move |_| {
            handle.update(move |app: &mut App, tx| app.emit(tx, intent::Disconnected(home)));
        })?
    };
    let mut rt = app.headless_runtime((320.0, 240.0), Env::default());
    rt.state.handle = Some(handle.clone());
    register(&mut rt.state);
    let environment = Environment {
        label: "Test".into(),
        http_base: url,
        access_token: session.access_token.clone(),
        client,
    };
    rt.state.environments.insert(home.clone(), environment);
    let run = |then: Box<dyn FnOnce(&mut App, &mut rune::Tx) + Send>| handle.update(then);

    let id = home.clone();
    run(Box::new(move |app, tx| app.emit(tx, intent::Connected(id))));
    wait(&mut rt, "the snapshot arrives", |store| {
        store.shell("local").is_some_and(|shell| shell.is_loaded())
    })?;

    let (id, root) = (home.clone(), folder.display().to_string());
    run(Box::new(move |app, tx| {
        let new = NewProject {
            title: "Demo".into(),
            workspace_root: root,
            create_folder: true,
            ..NewProject::default()
        };
        create_project(app, tx, &id, new, |_, _, result| println!("          create: {result:?}"));
    }));
    wait(&mut rt, "the project arrives on the stream", |store| store.projects().count() == 1)?;
    let project = rt.state.get::<Store>().projects().next().map(|(_, it)| it.id.clone());
    let project = project.ok_or("no project")?;

    let thread = ThreadRef { environment: home.clone(), thread: new_id() };
    let (target, owner) = (thread.clone(), project.clone());
    run(Box::new(move |app, tx| {
        let new = NewThread {
            project: owner,
            title: "First".into(),
            model_selection: ModelSelection {
                instance_id: "codex".into(),
                model: "gpt-5".into(),
                ..ModelSelection::default()
            },
            id: Some(target.thread.clone()),
            ..NewThread::default()
        };
        create_thread(app, tx, &target.environment, new, quiet);
        open_thread(app, &target);
    }));
    wait(&mut rt, "the thread arrives", |store| store.thread(&thread).is_some())?;
    // It was opened before the server had it, which the store recovers from by itself.
    wait(&mut rt, "its detail is live", |store| {
        store.detail(&thread).is_some_and(|detail| detail.state == DetailState::Live)
    })?;

    let target = thread.clone();
    run(Box::new(move |app, tx| {
        rename(app, tx, &target, "Renamed", |_, _, result| {
            println!("          rename: {result:?}")
        });
        let shown = app.get::<Store>().thread(&target).map(|it| it.title.clone());
        println!("          shown at once: {shown:?}");
        pin(app, tx, &target, None, quiet);
        mark_unread(app, tx, &target, |_, _, result| {
            println!("          refused, as nothing has run: {}", result.is_err());
        });
        archive(app, tx, &target, quiet);
    }));
    wait(&mut rt, "rename and pin reach the open thread", |store| {
        store.detail(&thread).is_some_and(|it| {
            it.thread.title == "Renamed" && it.thread.is_pinned() && it.thread.is_archived()
        })
    })?;
    wait(&mut rt, "the archived thread leaves the list", |store| store.thread(&thread).is_none())?;

    let id = home.clone();
    run(Box::new(move |app, _| load_archived(app, &id)));
    wait(&mut rt, "the archive has it", |store| {
        let archived = store.shell("local").and_then(Shell::archived);
        archived.is_some_and(|mut threads| threads.any(|it| it.id == thread.thread))
    })?;

    let (id, target) = (home.clone(), project.clone());
    run(Box::new(move |app, tx| {
        let confirmed = app.get::<Store>().threads_to_confirm(&id, &target);
        delete_project(app, tx, &id, &target, confirmed.as_ref(), |_, _, result| {
            println!("          delete: {result:?}");
        });
    }));
    wait(&mut rt, "the project is gone", |store| store.project("local", &project).is_none())?;

    rt.state.environments.clear();
    wait(&mut rt, "a lost connection marks it stale", |store| {
        store.shell("local").is_some_and(|shell| shell.is_stale())
    })?;
    std::fs::remove_dir_all(folder)?;
    Ok(())
}
