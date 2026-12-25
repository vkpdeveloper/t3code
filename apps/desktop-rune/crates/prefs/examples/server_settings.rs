//! Follows a real server's settings with no window: reads them, changes one, waits for the server
//! to confirm, and has a refused change undone. Run it against the throwaway server:
//! `scripts/test-server.sh cargo run -p t3-prefs --example server_settings`.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::{AppSpec, Chord, Env, Runtime, Tx, el};
use t3_core::{App, Environment, EnvironmentId, intent, session::Session};
use t3_prefs::{SaveFailed, client, keys, server, tr, ui_state};

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Default)]
struct Seen {
    settings: u32,
    failures: Vec<String>,
}

fn wait(rt: &mut Runtime<App>, what: &str, done: impl Fn(&App) -> bool) -> Result<(), Error> {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(10) {
        rt.frame(started.elapsed().as_secs_f64());
        if done(&rt.state) {
            println!("ok: {what} ({} ms)", started.elapsed().as_millis());
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Err(format!("timed out: {what}").into())
}

fn main() -> Result<(), Error> {
    type Change = Box<dyn FnOnce(&mut App, &mut Tx, &str) + Send>;

    let (base, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let dir = std::env::temp_dir().join(format!("t3-prefs-example-{}", std::process::id()));
    let env: EnvironmentId = Arc::from("test");

    let session = Session::sign_in(&base, &token)?;
    let connection = session.connect(|why| eprintln!("closed: {why}"))?;
    let app = rune::App::new(AppSpec::new("prefs", (200.0, 200.0), App::default, |_, _| el()));
    let handle = app.handle();
    let (updates, home, id) = (app.handle(), dir.clone(), env.clone());
    let app = app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        t3_prefs::register_in(&mut app, &home);
        app.insert(Seen::default());
        app.on::<server::ServerSettingsChanged>(|app, _, _| app.get_mut::<Seen>().settings += 1);
        app.on::<SaveFailed>(|app, _, failed| {
            app.get_mut::<Seen>().failures.push(failed.message.clone());
        });
        let environment = Environment {
            label: "Test".into(),
            http_base: base,
            access_token: session.access_token.clone(),
            client: connection,
        };
        app.environments.insert(id, environment);
        app
    });
    let mut rt = app.headless_runtime((200.0, 200.0), Env::default());
    let change = |run: Change| {
        let env = env.clone();
        updates.update(move |app: &mut App, tx: &mut Tx| run(app, tx, &env));
    };
    let e = env.clone();
    change(Box::new(move |app, tx, _| app.emit(tx, intent::Connected(e))));
    wait(&mut rt, "snapshot arrives", |app| server::is_loaded(app, "test"))?;

    let settings = server::settings(&rt.state, "test");
    println!(
        "   git name prefix {:?}, runtime {:?}, {} snooze presets, retention {}",
        settings.branch_name_prefix,
        settings.default_runtime_mode,
        settings.snooze_presets.len(),
        settings.usage_history_retention_days
    );
    println!(
        "   {} keybindings, defaults {}",
        keys::bindings(&rt.state).len(),
        keys::defaults().len()
    );
    println!("   same as the built-in defaults: {}", keys::bindings(&rt.state) == keys::defaults());
    for provider in server::providers(&rt.state, "test") {
        println!(
            "   provider {} {:?}, {} models",
            provider.instance_id,
            provider.status,
            provider.models.len()
        );
    }
    let config = server::config(&rt.state, "test").ok_or("no config")?;
    println!("   config fields {:?}", config.keys().collect::<Vec<_>>());

    change(Box::new(|app, tx, env| {
        app.get_mut::<Seen>().settings = 0;
        server::update(app, tx, env, |settings| {
            settings.default_auto_pull = true;
            settings.storage_cleanup.worktrees.worktree_on_merge = true;
            settings.usage_model_aliases.insert("a".into(), "b".into());
        });
        assert!(server::settings(app, env).default_auto_pull, "shows before the server answers");
        server::update_project(app, tx, env, "project-1", |s| s.default_auto_pull = false);
    }));
    wait(&mut rt, "both changes confirmed", |app| app.get::<Seen>().settings >= 6)?;
    let state = &rt.state;
    let saved = server::settings(state, "test");
    assert!(saved.default_auto_pull && saved.storage_cleanup.worktrees.worktree_on_merge);
    assert!(!server::project_settings(state, "test", "project-1").default_auto_pull);

    change(Box::new(|app, tx, env| {
        server::update(app, tx, env, |settings| {
            settings.sidebar_auto_settle_after_days = Some(-1.0)
        });
    }));
    wait(&mut rt, "a refused change comes back", |app| !app.get::<Seen>().failures.is_empty())?;
    println!("   {}", rt.state.get::<Seen>().failures[0].lines().next().unwrap_or_default());
    assert_eq!(server::settings(&rt.state, "test").sidebar_auto_settle_after_days, Some(7.0));

    change(Box::new(|app, tx, _| {
        let chord = Chord::parse("mod+shift+arrowup").expect("a valid chord");
        let rule = keys::Binding { command: "sidebar.toggle".into(), chord, when: None };
        keys::save(app, tx, &rule, None);
    }));
    wait(&mut rt, "a new shortcut is in effect", |app| {
        keys::label(app, "sidebar.toggle").is_some_and(|label| label.contains("Shift"))
    })?;

    change(Box::new(|app, tx, _| {
        client::update(app, tx, |settings| settings.language = "de".into());
        ui_state::set(app, "sidebar.width", &240.0);
    }));
    wait(&mut rt, "German is loaded", |app| tr(app).code() == "de")?;
    println!("   {}", t3_prefs::t!(&rt.state, "New thread in {project}", project = "demo"));
    t3_prefs::flush(&rt.state);
    println!("   {}", std::fs::read_to_string(dir.join("client-settings.json"))?.replace('\n', ""));
    println!("   {}", std::fs::read_to_string(dir.join("rune-ui-state.json"))?.replace('\n', ""));
    drop(rt);
    Ok(std::fs::remove_dir_all(dir)?)
}
