//! Works the rows with a pointer and keys against a throwaway server, without a window:
//! `scripts/test-server.sh cargo run -p t3-sidebar-row --example rows_live`.

use std::time::{Duration, Instant};

use rune::{AppSpec, Cx, El, Env, Ime, Key, KeyEvent, Mods, Runtime, Tx, col, el};
use t3_core::{App, Environment, EnvironmentId, ThreadRef, intent, session::Session};
use t3_sidebar_row::{Place, RowLook, lazy_row, row_key};
use t3_store::*;

type Error = Box<dyn std::error::Error + Send + Sync>;

const MANY: usize = 200;

struct Shown(Vec<ThreadRef>);

struct Run(Runtime<App>);

impl Run {
    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            std::thread::sleep(Duration::from_millis(4));
            self.0.frame(0.016);
        }
    }

    fn wait(&mut self, what: &str, ready: impl Fn(&Store) -> bool) -> Result<(), Error> {
        let started = Instant::now();
        while !ready(self.0.state.get::<Store>()) {
            if started.elapsed() > Duration::from_secs(20) {
                return Err(format!("still waiting: {what}").into());
            }
            self.frames(1);
        }
        println!("{:>5} ms  {what}", started.elapsed().as_millis());
        self.frames(30);
        Ok(())
    }

    fn at(&self, thread: &ThreadRef) -> Result<(f32, f32), Error> {
        self.0.find(&row_key(thread)).ok_or_else(|| "the row is not on screen".into())
    }

    /// Presses a button that shows under the pointer.
    fn button(&mut self, thread: &ThreadRef, name: &str) -> Result<(), Error> {
        let (x, y) = self.at(thread)?;
        self.0.pointer_move(x, y);
        self.frames(20);
        self.0.click_by_role_in(&row_key(thread), "button", name);
        self.frames(30);
        Ok(())
    }

    fn click(&mut self, role: &str, name: &str) {
        self.0.click_by_role(role, name);
        self.frames(30);
    }

    fn menu(&mut self, thread: &ThreadRef, item: &str) -> Result<(), Error> {
        let (x, y) = self.at(thread)?;
        self.0.secondary_down(x, y);
        self.0.secondary_up(x, y);
        self.frames(30);
        self.click("menuitem", item);
        Ok(())
    }

    fn key(&mut self, key: Key, cmd: bool) {
        self.0.key(KeyEvent { key, mods: Mods { cmd, ..Mods::default() } });
        self.frames(3);
    }
}

thread_local!(static BUILT: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::ZERO) });

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let started = Instant::now();
    let rows = app.get::<Shown>().0.iter().map(|thread| {
        lazy_row(app, thread, RowLook { selected: false, marked: false, place: Place::List })
    });
    let rows: Vec<El> = rows.collect();
    BUILT.set(BUILT.get() + started.elapsed());
    let page = el().w_full().h_full().child(col().w(280.0).children(rows));
    app.compose(page, cx)
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("sidebar-row-live-{}", std::process::id()));
    let home = EnvironmentId::from("local");

    let app = rune::App::new(AppSpec::new("live", (900.0, 900.0), App::default, view));
    let handle = app.handle();
    let session = Session::sign_in(&url, &token)?;
    let client = session.connect(|_| {})?;
    let mut rt = app.headless_runtime((900.0, 900.0), Env::default());
    let state = &mut rt.state;
    state.handle = Some(handle.clone());
    t3_ui::register(state);
    t3_store::register(state);
    t3_prefs::register_in(state, &folder.join("prefs"));
    t3_sidebar_row::register(state);
    state.insert(Shown(Vec::new()));
    let environment = Environment {
        label: "Test".into(),
        http_base: url,
        access_token: session.access_token.clone(),
        client,
    };
    state.environments.insert(home.clone(), environment);
    let mut run = Run(rt);

    let id = home.clone();
    handle.update(move |app: &mut App, tx| app.emit(tx, intent::Connected(id)));
    run.wait("the snapshot arrives", |store| {
        store.shell("local").is_some_and(|shell| shell.is_loaded())
    })?;
    let (id, root) = (home.clone(), folder.join("demo").display().to_string());
    handle.update(move |app: &mut App, tx| {
        let new = NewProject {
            title: "Demo".into(),
            workspace_root: root,
            create_folder: true,
            ..NewProject::default()
        };
        create_project(app, tx, &id, new, |_, _, result| assert!(result.is_ok()));
    });
    run.wait("the project arrives", |store| store.projects().count() == 1)?;
    let project = run.0.state.get::<Store>().projects().next().map(|(_, it)| it.id.clone());
    let project = project.ok_or("no project")?;

    let threads: Vec<ThreadRef> =
        (0..MANY).map(|_| ThreadRef { environment: home.clone(), thread: new_id() }).collect();
    let made = threads.clone();
    handle.update(move |app: &mut App, tx| {
        for (at, thread) in made.iter().enumerate() {
            let new = NewThread {
                project: project.clone(),
                title: format!("Thread {at}"),
                model_selection: ModelSelection {
                    instance_id: "codex".into(),
                    model: "gpt-5".into(),
                    ..ModelSelection::default()
                },
                id: Some(thread.thread.clone()),
                ..NewThread::default()
            };
            create_thread(app, tx, &thread.environment, new, quiet);
        }
        app.get_mut::<Shown>().0 = made;
    });
    let all = threads.clone();
    run.wait("the threads arrive", move |store| all.iter().all(|it| store.thread(it).is_some()))?;

    let one = threads[0].clone();
    let is = |thread: &ThreadRef, check: fn(&Thread) -> bool| {
        let thread = thread.clone();
        move |store: &Store| store.thread(&thread).is_some_and(|it| check(it))
    };

    let followed = |thread: &ThreadRef| {
        let thread = thread.clone();
        move |store: &Store| store.detail(&thread).is_some()
    };
    let (first, second) = (threads[5].clone(), threads[6].clone());
    let (x, y) = run.at(&first)?;
    run.0.pointer_move(x, y);
    let loaded = first.clone();
    run.wait("a resting pointer loads", move |store| store.is_in_memory(&loaded))?;
    let (x, y) = run.at(&second)?;
    run.0.pointer_move(x, y);
    run.wait("the next row takes over", followed(&second))?;
    assert!(!followed(&first)(run.0.state.get()), "two rows are followed at once");
    run.0.pointer_move(800.0, 800.0);
    let left = followed(&second);
    run.wait("leaving lets go", move |store| !left(store))?;
    assert!(run.0.state.get::<Store>().is_in_memory(&first), "the loaded thread was dropped");

    let (x, y) = run.at(&one)?;
    for _ in 0..2 {
        run.0.pointer_move(x, y);
        run.0.pointer_down(x, y);
        run.0.pointer_up(x, y);
    }
    run.frames(10);
    run.key(Key::Command('a'), true);
    run.0.ime(Ime::Commit("Typed in the row".into()));
    run.frames(3);
    run.key(Key::Enter, false);
    run.wait("a double click renames", is(&one, |it| it.title == "Typed in the row"))?;

    run.menu(&one, "Pin")?;
    run.wait("the menu pins", is(&one, Thread::is_pinned))?;
    run.click("button", "Unpin thread");
    let asked = run.0.a11y_json().contains("Unpin this thread?");
    if asked {
        run.click("button", "Unpin");
    }
    run.wait("the pin mark unpins", is(&one, |it| !it.is_pinned()))?;

    let two = threads[1].clone();
    run.button(&two, "Snooze thread")?;
    run.click("menuitem", "In 1 hour");
    run.wait("the snooze button snoozes", is(&two, |it| it.snoozed_until.is_some()))?;
    run.button(&two, "Wake thread now")?;
    run.wait("the same place wakes it", is(&two, |it| it.snoozed_until.is_none()))?;

    run.button(&two, "Settle")?;
    run.wait("the settle button settles", is(&two, Thread::is_settled))?;
    run.button(&two, "Un-settle thread")?;
    run.wait("and brings it back", is(&two, |it| !it.is_settled()))?;

    let id = home.clone();
    handle.update(move |app: &mut App, tx| {
        t3_prefs::server::update(app, tx, &id, |it| it.thread_groups_enabled = true);
    });
    let enabled = Instant::now();
    while !t3_prefs::server::settings(&run.0.state, &home).thread_groups_enabled {
        assert!(enabled.elapsed() < Duration::from_secs(10), "thread groups did not turn on");
        run.frames(1);
    }
    run.menu(&threads[2], "Add to group…")?;
    run.0.ime(Ime::Commit("Release".into()));
    run.frames(3);
    run.key(Key::Enter, false);
    run.wait("a new group takes it", is(&threads[2], |it| it.group.is_some()))?;

    let three = threads[4].clone();
    run.menu(&three, "Archive")?;
    if run.0.a11y_json().contains("alertdialog") {
        run.click("button", "Archive");
    }
    let gone = three.clone();
    run.wait("the menu archives", move |store| store.thread(&gone).is_none())?;

    std::thread::sleep(Duration::from_secs(1));
    run.frames(10);
    let kept = [
        is(&one, |it| it.title == "Typed in the row" && !it.is_pinned()),
        is(&two, |it| it.snoozed_until.is_none() && !it.is_settled()),
        is(&threads[2], |it| it.group.is_some()),
    ];
    run.wait("the server refused none of it", move |store| kept.iter().all(|it| it(store)))?;

    let time = |run: &mut Run, what: &str, change: fn(&mut App, &mut Tx)| {
        let mut spent = Duration::ZERO;
        BUILT.set(Duration::ZERO);
        for _ in 0..20 {
            handle.update(change);
            let started = Instant::now();
            run.0.frame(0.016);
            spent += started.elapsed();
        }
        println!(
            "{:>8.2?}  a frame of {MANY} rows, {what}, of which building rows {:.2?}",
            spent / 20,
            BUILT.get() / 20
        );
    };
    time(&mut run, "nothing changed in them", |_, tx| tx.animated());
    time(&mut run, "the list turned over", |app, tx| {
        let shown = &mut app.get_mut::<Shown>().0;
        shown.reverse();
        tx.animated();
    });
    std::fs::remove_dir_all(folder)?;
    Ok(())
}
