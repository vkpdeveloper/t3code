//! Starts, follows up, stops and resumes a real thread on a throwaway server, typing as a person
//! would: `scripts/test-server.sh cargo run -p t3-composer --example live`. The agent is the
//! repository's free replay one; every other provider is off, so nothing reaches a paid model.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use rune::{AppHandle, AppSpec, Env, Ime, Key, KeyEvent, Mods, Runtime, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, Environment, Route, Slot, ThreadRef, intent, session::Session};
use t3_store::{ItemBody, NewProject, Status, Store};

type Error = Box<dyn std::error::Error + Send + Sync>;

const HOME: &str = "local";
const REAL: [&str; 7] = ["codex", "claudeAgent", "cursor", "muse", "pi", "opencode", "antigravity"];

struct Run {
    rt: Runtime<App>,
    handle: AppHandle<App>,
}

impl Run {
    /// The app as it starts, with its preferences in `folder`.
    fn start(url: &str, session: &Session, folder: &Path) -> Result<Self, Error> {
        let size = (900.0, 600.0);
        let app = rune::App::new(AppSpec::new("live", size, App::default, |app: &App, cx| {
            let composer = app.slot(&Slot::Composer, cx).unwrap_or_else(rune::el);
            app.compose(composer, cx)
        }))
        .on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
            app.on_key.is_some_and(|hear| hear(app, key, tx))
        });
        let handle = app.handle();
        let mut rt = app.headless_runtime(size, Env::default());
        let state = &mut rt.state;
        state.handle = Some(handle.clone());
        t3_store::register(state);
        t3_prefs::register_in(state, folder);
        t3_ui::register(state);
        // The sidebar and the timeline do this in the app.
        state.on::<intent::Navigate>(|app, _, to| {
            app.route = to.0.clone();
            if let Route::Thread(thread) = &to.0 {
                t3_store::open_thread(app, thread);
            }
        });
        t3_branch::register(state);
        t3_composer_menus::register(state);
        t3_model_picker::register(state);
        t3_attachments::register(state);
        t3_queue::register(state);
        t3_requests::register(state);
        t3_composer::register(state);
        state.on_key = Some(t3_prefs::keys::on_key);
        let environment = Environment {
            label: "Test".into(),
            http_base: url.into(),
            access_token: session.access_token.clone(),
            client: session.connect(|_| {})?,
        };
        state.environments.insert(HOME.into(), environment);
        let mut run = Self { rt, handle };
        run.update(|app, tx| {
            app.emit(tx, intent::Connected(HOME.into()));
            app.emit(tx, intent::Navigate(Route::Home));
        });
        Ok(run)
    }

    fn update(&mut self, change: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
        self.handle.update(change);
        self.frames(3);
    }

    fn frames(&mut self, count: usize) {
        for _ in 0..count {
            std::thread::sleep(Duration::from_millis(4));
            self.rt.frame(0.016);
        }
    }

    fn wait(&mut self, what: &str, ready: impl Fn(&App) -> bool) -> Result<(), Error> {
        let started = Instant::now();
        while !ready(&self.rt.state) {
            if started.elapsed() > Duration::from_secs(40) {
                println!("{:?} {:?}", self.rt.state.route, self.written());
                return Err(format!("still waiting: {what}").into());
            }
            self.frames(1);
        }
        println!("{:>6} ms  {what}", started.elapsed().as_millis());
        self.frames(20);
        Ok(())
    }

    fn write(&mut self, text: &str) {
        self.rt.ime(Ime::Commit(text.into()));
        self.frames(3);
    }

    fn press(&mut self, key: Key, cmd: bool) {
        self.rt.key(KeyEvent { key, mods: Mods { cmd, ..Mods::default() } });
        self.frames(3);
    }

    fn command(&mut self, id: &'static str) {
        self.update(move |app, tx| assert!(app.run_command(id, tx), "no command {id}"));
    }

    fn click(&mut self, name: &str) {
        self.rt.click_by_role("button", name);
        self.frames(3);
    }

    fn shows(&mut self, name: &str) -> bool {
        self.rt.a11y_json().contains(&format!("\"{name}\""))
    }

    fn written(&self) -> String {
        let app = &self.rt.state;
        t3_composer::current(app).map(|it| t3_composer::text(app, &it)).unwrap_or_default()
    }

    fn open(&self) -> Result<ThreadRef, Error> {
        match &self.rt.state.route {
            Route::Thread(thread) => Ok(thread.clone()),
            _ => Err("no thread is open".into()),
        }
    }

    /// Every message the person sent, with its attachments, as the server has them.
    fn messages(app: &App, thread: &ThreadRef) -> Vec<(String, usize)> {
        let Some(detail) = app.get::<Store>().detail(thread) else { return Vec::new() };
        let sent = detail.items().filter_map(|item| match &item.body {
            ItemBody::UserMessage(it) => Some((it.text.to_string(), it.attachments.len())),
            _ => None,
        });
        sent.collect()
    }

    fn works(app: &App, thread: &ThreadRef) -> bool {
        app.get::<Store>().thread(thread).is_some_and(|it| it.is_working())
    }

    fn status(app: &App, thread: &ThreadRef) -> Option<Status> {
        Some(app.get::<Store>().detail(thread)?.latest_run()?.status)
    }
}

fn say(ok: bool, what: &str) -> Result<(), Error> {
    if !ok {
        return Err(format!("not so: {what}").into());
    }
    println!("       ok  {what}");
    Ok(())
}

fn git(folder: &Path, args: &[&str]) -> Result<(), Error> {
    let author = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    let done = Command::new("git").arg("-C").arg(folder).args(author).args(args).output()?;
    done.status.success().then_some(()).ok_or_else(|| format!("git {args:?} failed").into())
}

fn settings() -> Result<Value, Error> {
    let agent = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../server/scripts/dev-replay-agent.ts")
        .canonicalize()?;
    let off = |driver: &&str| {
        let config =
            if *driver == "codex" { json!({ "binaryPath": "/bin/false" }) } else { json!({}) };
        (driver.to_string(), json!({ "driver": driver, "enabled": false, "config": config }))
    };
    let mut providers: Map<String, Value> = REAL.iter().map(off).collect();
    let replay = json!({ "source": "local", "commandPath": "node", "commandArgs": [agent] });
    providers.insert(
        "devReplay".into(),
        json!({ "displayName": "Replay", "driver": "acpRegistry", "config": replay }),
    );
    let model = json!({ "instanceId": "devReplay", "model": "bench-stream" });
    Ok(json!({ "patch": { "providerInstances": providers, "defaultModelSelection": model } }))
}

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("composer-live-{}", std::process::id()));
    let result = run(&url, &token, &folder);
    if std::env::var_os("SEED_ONLY").is_none() {
        std::fs::remove_dir_all(&folder)?;
    }
    result
}

fn run(url: &str, token: &str, folder: &Path) -> Result<(), Error> {
    let (root, prefs): (PathBuf, PathBuf) = (folder.join("demo"), folder.join("prefs"));
    std::fs::create_dir_all(&root)?;
    std::fs::write(root.join("README.md"), "# demo\n")?;
    git(&root, &["init", "-q", "-b", "main"])?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "-qm", "init"])?;

    let session = Session::sign_in(url, token)?;
    let mut run = Run::start(url, &session, &prefs)?;
    let patch = settings()?;
    run.update(move |app, _| {
        app.call(HOME, "server.updateSettings", patch, |_, _, reply| {
            reply.expect("the settings are taken");
        });
    });
    run.wait("only the replay agent is on", |app| {
        let all = t3_prefs::server::providers(app, HOME);
        let ready = |id: &str| all.iter().any(|it| &*it.instance_id == id && it.enabled);
        ready("devReplay") && !REAL.iter().any(|id| ready(id))
    })?;
    add_project(&mut run, "Demo", &root);
    run.wait("the home page has a thread to write", |app| t3_composer::current(app).is_some())?;
    if std::env::var_os("SEED_ONLY").is_some() {
        return seed(&mut run, &root);
    }

    println!("a new thread, and a restart before it is sent");
    run.write("Say hello to @README.md ");
    run.frames(150);
    drop(run);
    let mut run = Run::start(url, &session, &prefs)?;
    run.wait("the draft survived", |app| {
        let thread = t3_composer::current(app);
        thread.is_some_and(|it| t3_composer::text(app, &it).starts_with("Say hello to "))
    })?;
    println!("           {:?}", run.written());
    run.wait("the agent is ready", |app| {
        let thread = t3_composer::current(app);
        thread.is_some_and(|it| t3_model_picker::choice(app, &it).blocked.is_none())
    })?;
    let picture = folder.join("dot.png");
    std::fs::write(&picture, DOT)?;
    run.update(move |app, tx| {
        let thread = t3_composer::current(app).expect("a thread");
        t3_attachments::attach_files(app, tx, &thread, vec![picture]);
    });
    run.press(Key::Enter, false);
    run.wait("it opens", |app| matches!(app.route, Route::Thread(_)))?;
    let thread = run.open()?;
    say(run.written().is_empty(), "the composer is empty")?;
    let of = thread.clone();
    run.wait("the server has the message and its picture", move |app| {
        matches!(&*Run::messages(app, &of), [(text, 1)] if text.starts_with("Say hello to "))
    })?;
    let of = thread.clone();
    run.wait("the agent runs", move |app| Run::status(app, &of) == Some(Status::Running))?;

    println!("while it runs");
    say(run.shows("Stop generation"), "Stop is offered")?;
    run.write("One more thing");
    say(run.shows("Steer message"), "a message would steer")?;
    run.press(Key::Enter, true);
    say(run.written().is_empty(), "Ctrl+Enter sends it")?;
    run.write("And another");
    run.press(Key::Enter, false);
    say(run.written().is_empty(), "the field kept the cursor, and Enter sends the next")?;
    let of = thread.clone();
    run.wait("one waits in the queue and the other steers", move |app| {
        let detail = app.get::<Store>().detail(&of);
        let queued = |run: &t3_store::Run| run.status == Status::Queued;
        detail.is_some_and(|it| it.runs.iter().filter(|run| queued(run)).count() == 1)
            && Run::messages(app, &of).iter().any(|(text, _)| text == "And another")
    })?;

    println!("stop, look back and go on");
    run.press(Key::Escape, false);
    let of = thread.clone();
    run.wait("Escape stops it", move |app| !Run::works(app, &of))?;
    run.frames(200);
    run.press(Key::Up, false);
    say(run.written() == "And another", "Up brings back the last message")?;
    run.press(Key::Up, false);
    println!("           then {:?}", run.written());
    run.press(Key::Down, false);
    run.press(Key::Down, false);
    say(run.written().is_empty(), "Down returns to the empty field")?;
    run.click("Resume thread");
    let of = thread.clone();
    run.wait("Resume goes on", move |app| Run::works(app, &of))?;
    run.command("thread.stop");
    let of = thread.clone();
    run.wait("it stops again", move |app| !Run::works(app, &of))?;

    println!("a worktree, in the background");
    run.command("chat.new");
    say(run.rt.state.route == Route::Home, "the page is home")?;
    run.click("Where the thread runs");
    run.frames(60);
    run.rt.click_by_role("option", "New worktree");
    run.frames(60);
    run.press(Key::Escape, false);
    run.frames(60);
    run.update(|app, tx| {
        let thread = t3_composer::current(app).expect("a thread");
        t3_composer::focus(app, tx, &thread);
    });
    run.write("Work apart");
    let apart = t3_composer::current(&run.rt.state).ok_or("no thread")?;
    run.command("composer.sendBackground");
    say(run.rt.state.route == Route::Home, "the page stays")?;
    say(run.written().is_empty(), "with an empty composer")?;
    run.wait("the thread has its worktree", |app| {
        let thread = app.get::<Store>().thread(&apart);
        thread.is_some_and(|it| it.worktree_path.is_some())
    })?;
    run.update(move |app, tx| t3_store::interrupt(app, tx, &apart, None, t3_store::quiet));

    println!("a refusal, as another device deletes the project");
    add_project(&mut run, "Other", &folder.join("other"));
    run.wait("there is another project", |app| app.get::<Store>().projects().count() == 2)?;
    let home = t3_composer::current(&run.rt.state).ok_or("no thread")?;
    let project = t3_branch::draft(&run.rt.state, &home).ok_or("no draft")?.project.clone();
    let id = t3_store::new_id();
    let delete =
        json!({ "type": "project.delete", "commandId": id, "projectId": project, "force": true });
    run.write("This cannot start");
    run.handle.update(move |app: &mut App, _: &mut Tx| {
        app.call(HOME, "projects.mutate", delete, |_, _, reply| {
            reply.expect("deleted");
        });
        // The window hears of it only after the message went out.
        std::thread::sleep(Duration::from_millis(2500));
    });
    run.rt.key(KeyEvent { key: Key::Enter, mods: Mods::default() });
    run.wait("the composer is empty at once", |app| matches!(app.route, Route::Thread(_)))?;
    say(run.written() == "This cannot start", "the text comes back")?;
    say(run.rt.state.route == Route::Home, "on the home page")?;
    say(run.shows("Failed to launch thread"), "with the reason")?;

    println!("no connection");
    run.rt.state.environments.clear();
    run.frames(5);
    run.press(Key::Enter, false);
    say(run.written() == "This cannot start", "the text stays")?;
    say(run.shows("Not connected: message not sent"), "and it says why")?;
    Ok(())
}

/// Leaves one thread per replay script behind, for looking at the whole app.
fn seed(run: &mut Run, root: &Path) -> Result<(), Error> {
    std::fs::write(root.join("README.md"), "# demo\n\nChanged, not committed.\n")?;
    std::fs::write(root.join("main.rs"), "fn main() {\n    println!(\"hi\");\n}\n")?;
    let threads = [
        ("bench-heavy", "Fix the flaky reconnect"),
        ("todo-list", "Plan the settings page"),
        ("command-output", "Run the checks"),
        ("approval", "Write the notes file"),
        ("question", "Pick a colour"),
        ("showcase", "Show me everything"),
    ];
    for (model, title) in threads {
        run.update(move |app, tx| {
            let project = app.get::<Store>().projects().next().expect("a project").1.id.clone();
            let new = json!({ "instanceId": "devReplay", "model": model });
            let new = t3_store::NewThread {
                project,
                title: title.into(),
                generate_title: false,
                model_selection: serde_json::from_value(new).expect("a model"),
                runtime_mode: t3_store::RuntimeMode::FullAccess,
                interaction_mode: t3_store::InteractionMode::Default,
                workspace: t3_store::Workspace::Root { branch: None },
                group: None,
                message: Some(t3_store::NewMessage { text: title.into(), ..Default::default() }),
                id: None,
                reuse_existing: false,
            };
            t3_store::launch_thread(app, tx, &HOME.into(), new, |_, _, it| {
                it.expect("launched");
            });
        });
        run.frames(120);
    }
    run.wait("all threads are there", |app| app.get::<Store>().threads().count() == 6)?;
    run.frames(1500);
    Ok(())
}

fn add_project(run: &mut Run, title: &'static str, root: &Path) {
    let workspace_root = root.display().to_string();
    run.update(move |app, tx| {
        let title = title.into();
        let new =
            NewProject { title, workspace_root, create_folder: true, ..NewProject::default() };
        t3_store::create_project(app, tx, &HOME.into(), new, |_, _, result| result.expect("made"));
    });
}

/// One transparent pixel.
const DOT: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0,
    0, 0, 31, 21, 196, 137, 0, 0, 0, 11, 73, 68, 65, 84, 120, 156, 99, 96, 0, 2, 0, 0, 5, 0, 1,
    122, 94, 171, 63, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
