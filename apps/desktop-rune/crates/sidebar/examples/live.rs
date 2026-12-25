//! Works the sidebar over a throwaway server full of threads, without a window, and times frames:
//! `MANY=2000 scripts/test-server.sh cargo run -p t3-sidebar --example live`.

use std::time::{Duration, Instant};

use rune::{AppSpec, Cx, El, Env, Runtime, row};
use t3_core::intent::{Connected, Navigate};
use t3_core::session::Session;
use t3_core::{App, Environment, EnvironmentId, Route, Slot, ThreadRef};
use t3_store::*;

type Error = Box<dyn std::error::Error + Send + Sync>;

const SIZE: (f32, f32) = (1000.0, 900.0);
const FRAME: f64 = 1.0 / 60.0;

fn wait(rt: &mut Runtime<App>, what: &str, ready: impl Fn(&App) -> bool) -> Result<(), Error> {
    let started = Instant::now();
    while !ready(&rt.state) {
        if started.elapsed() > Duration::from_secs(20) {
            return Err(format!("still waiting: {what}").into());
        }
        std::thread::sleep(Duration::from_millis(4));
        rt.frame(0.004);
    }
    println!("{:>6} ms  {what}", started.elapsed().as_millis());
    Ok(())
}

/// Draws `count` frames, with `before` run ahead of each, and prints how long they took.
fn time(rt: &mut Runtime<App>, what: &str, count: usize, before: impl Fn(&mut Runtime<App>)) {
    let mut took: Vec<f64> = (0..count)
        .map(|_| {
            before(rt);
            let started = Instant::now();
            rt.frame(FRAME);
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    took.sort_by(f64::total_cmp);
    println!("{what}: median {:.1} ms, slowest {:.1} ms", took[count / 2], took[count - 1]);
}

fn rest(rt: &mut Runtime<App>) {
    let _ = (0..300).find(|_| !rt.frame(FRAME));
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let sidebar = app.slot(&Slot::Sidebar, cx);
    app.compose(row().w_full().h_full().children(sidebar), cx)
}

fn rect(rt: &Runtime<App>, thread: &ThreadRef) -> Result<[f32; 4], Error> {
    let key = t3_sidebar_row::row_key(thread);
    let found = rt.elements().into_iter().find(|it| it.key.as_deref() == Some(&key));
    Ok(found.ok_or("the row is not drawn")?.rect)
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let many: usize = std::env::var("MANY").ok().and_then(|it| it.parse().ok()).unwrap_or(200);
    let folder = std::env::temp_dir().join(format!("sidebar-live-{}", std::process::id()));
    let home = EnvironmentId::from("local");

    let app = rune::App::new(AppSpec::new("live", SIZE, App::default, view));
    let handle = app.handle();
    let session = Session::sign_in(&url, &token)?;
    let client = session.connect(|why| println!("closed: {why}"))?;
    let mut rt = app.headless_runtime(SIZE, Env::default());
    rt.state.handle = Some(handle);
    t3_store::register(&mut rt.state);
    t3_prefs::register_in(&mut rt.state, &folder);
    t3_ui::register(&mut rt.state);
    t3_bots::register(&mut rt.state);
    t3_branch::register(&mut rt.state);
    t3_composer_menus::register(&mut rt.state);
    t3_model_picker::register(&mut rt.state);
    t3_attachments::register(&mut rt.state);
    t3_queue::register(&mut rt.state);
    t3_requests::register(&mut rt.state);
    t3_composer::register(&mut rt.state);
    t3_machines::register(&mut rt.state);
    t3_thread_find::register(&mut rt.state);
    t3_sidebar_row::register(&mut rt.state);
    t3_sidebar_chrome::register(&mut rt.state);
    t3_sidebar::register(&mut rt.state);
    let access_token = session.access_token.clone();
    let server = Environment { label: "Test".into(), http_base: url, access_token, client };
    rt.state.environments.insert(home.clone(), server);

    let id = home.clone();
    rt.update(move |app, tx| app.emit(tx, Connected(id)));
    wait(&mut rt, "connected", |app| {
        app.get::<Store>().shell("local").is_some_and(|shell| shell.is_loaded())
    })?;
    let (id, root) = (home.clone(), folder.join("demo").display().to_string());
    rt.update(move |app, tx| {
        let new = NewProject {
            title: "Demo".into(),
            workspace_root: root,
            create_folder: true,
            ..NewProject::default()
        };
        create_project(app, tx, &id, new, |_, _, result| result.expect("creates the project"));
    });
    wait(&mut rt, "one project", |app| app.get::<Store>().projects().count() == 1)?;
    let project = rt.state.get::<Store>().projects().next().ok_or("no project")?.1.id.clone();
    for batch in (0..many).collect::<Vec<_>>().chunks(50) {
        let (id, project, batch) = (home.clone(), project.clone(), batch.to_vec());
        let last = batch[batch.len() - 1] + 1;
        rt.update(move |app, tx| {
            for number in batch {
                let new = NewThread {
                    project: project.clone(),
                    title: format!("Thread number {number}"),
                    model_selection: ModelSelection {
                        instance_id: "codex".into(),
                        model: "gpt-5".into(),
                        ..ModelSelection::default()
                    },
                    ..NewThread::default()
                };
                create_thread(app, tx, &id, new, |_, _, result| result.expect("creates a thread"));
            }
        });
        while rt.state.get::<Store>().threads().count() < last {
            std::thread::sleep(Duration::from_millis(4));
            rt.frame(0.004);
        }
    }
    wait(&mut rt, &format!("{many} threads are listed"), |app| {
        t3_sidebar::listed_threads(app).len() == many
    })?;
    rest(&mut rt);
    let drawn = rt.elements();
    let keys = drawn.iter().filter_map(|it| it.key.as_deref());
    let rows = keys.filter(|key| key.starts_with("thread-row-"));
    println!("{} rows are drawn", rows.count());

    time(&mut rt, "scrolling", 120, |rt| rt.wheel(120.0, 500.0, 40.0));
    time(&mut rt, "flinging", 60, |rt| rt.wheel(120.0, 500.0, 900.0));
    rt.wheel(120.0, 500.0, -1e6);
    rest(&mut rt);
    println!("draws nothing at rest: {}", !rt.frame(FRAME));

    let first = t3_sidebar::listed_threads(&rt.state)[0].clone();
    let started = Instant::now();
    rt.update(move |app, tx| rename(app, tx, &first, "Renamed", quiet));
    t3_sidebar::listed_threads(&rt.state);
    println!(
        "a rename and arranging the list again: {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    rest(&mut rt);

    let before = t3_sidebar::listed_threads(&rt.state);
    let to = before[3].clone();
    rt.update(move |app, tx| app.emit(tx, Navigate(Route::Thread(to))));
    time(&mut rt, "opening a thread", 30, |_| {});
    rt.update(|app, tx| {
        app.run_command("thread.next", tx);
    });
    rest(&mut rt);
    println!("next opens the one below: {}", rt.state.route == Route::Thread(before[4].clone()));
    rt.update(|app, tx| {
        app.run_command("thread.jump.2", tx);
    });
    rt.update(t3_sidebar_chrome::go_back);
    rest(&mut rt);
    println!("back returns to it: {}", rt.state.route == Route::Thread(before[4].clone()));

    let (from, over) = (rect(&rt, &before[6])?, rect(&rt, &before[3])?);
    let (x, start, end) = (from[0] + 60.0, from[1] + 20.0, over[1] + 4.0);
    rt.pointer_move(x, start);
    rt.pointer_down(x, start);
    for step in 1..=20 {
        rt.pointer_move(x, start + (end - start) * step as f32 / 20.0);
        rt.frame(FRAME);
    }
    time(&mut rt, "dragging", 30, |_| {});
    rt.pointer_up(x, end);
    rest(&mut rt);
    let moved = before[6].clone();
    let place = |app: &App| t3_sidebar::listed_threads(app).iter().position(|it| *it == moved);
    println!("dropped at {:?}", place(&rt.state));
    let id = before[6].clone();
    wait(&mut rt, "the server has its place", move |app| {
        app.get::<Store>().thread(&id).is_some_and(|it| it.active_order_key.is_some())
    })?;
    println!("and stays at {:?}", place(&rt.state));

    let open = before[4].clone();
    rt.update(move |app, tx| t3_sidebar::settle(app, tx, &[open]));
    rest(&mut rt);
    println!("settling the open thread moves on: {:?}", rt.state.route);
    let id = before[4].clone();
    let settled = move |app: &App| app.get::<Store>().thread(&id).is_some_and(|it| it.is_settled());
    wait(&mut rt, "it is settled", &settled)?;
    // Long enough for the server to answer before the settling is taken back.
    std::thread::sleep(Duration::from_millis(500));
    rt.update(t3_sidebar_chrome::undo);
    wait(&mut rt, "undo brings it back", |app| !settled(app))?;
    std::thread::sleep(Duration::from_millis(500));
    rest(&mut rt);
    println!("and it stays: {}", !settled(&rt.state));

    let left = |rt: &Runtime<App>| {
        let panel = rt.elements().into_iter().find(|it| it.key.as_deref() == Some("sidebar-panel"));
        panel.map(|panel| panel.rect[0])
    };
    rt.update(t3_sidebar_chrome::toggle);
    rest(&mut rt);
    println!("hidden at {:?}", left(&rt));
    rt.pointer_move(2.0, 400.0);
    rest(&mut rt);
    println!("peeking at {:?}", left(&rt));
    rt.pointer_move(700.0, 400.0);
    rest(&mut rt);
    std::thread::sleep(Duration::from_millis(400));
    rest(&mut rt);
    println!("hidden again at {:?}", left(&rt));
    std::fs::remove_dir_all(folder)?;
    Ok(())
}
