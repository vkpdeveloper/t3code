//! Shows the page over a throwaway server, without a window, and prints what it lists:
//! `scripts/test-server.sh cargo run -p t3-machines --example live`.

use std::time::{Duration, Instant};

use rune::{AppSpec, Env, el};
use t3_core::{App, Environment, EnvironmentId, Slot, intent, session::Session};
use t3_machines::live::Machines;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn main() -> Result<(), Error> {
    let (url, token) = (std::env::var("T3_URL")?, std::env::var("T3_TOKEN")?);
    let folder = std::env::temp_dir().join(format!("machines-live-{}", std::process::id()));
    let home = EnvironmentId::from("local");

    let app = rune::App::new(AppSpec::new("live", (1280.0, 900.0), App::default, |app, cx| {
        let app: &App = app;
        let page = app.slot(&Slot::Page("machines"), cx).unwrap_or_else(el);
        app.compose(page, cx)
    }));
    let handle = app.handle();
    let session = Session::sign_in(&url, &token)?;
    let client = {
        let (handle, home) = (handle.clone(), home.clone());
        session.connect(move |_| {
            handle.update(move |app: &mut App, tx| app.emit(tx, intent::Disconnected(home)));
        })?
    };
    let mut rt = app.headless_runtime((1280.0, 900.0), Env::default());
    rt.state.handle = Some(handle.clone());
    t3_ui::register(&mut rt.state);
    t3_prefs::register_in(&mut rt.state, &folder);
    t3_store::register(&mut rt.state);
    t3_machines::register(&mut rt.state);
    let environment = Environment {
        label: "Test".into(),
        http_base: url,
        access_token: session.access_token.clone(),
        client,
    };
    rt.state.environments.insert(home.clone(), environment);
    let connected = home.clone();
    handle.update(move |app: &mut App, tx| app.emit(tx, intent::Connected(connected)));

    let started = Instant::now();
    let mut last = String::new();
    while started.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(4));
        rt.frame(0.004);
        let machines = rt.state.get::<Machines>();
        let seen: Vec<String> = machines
            .groups
            .iter()
            .map(|machine| {
                let (entry, health) = (&machine.entry, &machine.health);
                let sampled = entry.snapshot().map(|it| (it.cpu.count, it.disks.len()));
                format!(
                    "{} [{}] {:?} {:?} cores and disks {sampled:?}, {} points",
                    entry.label,
                    machine.icon,
                    health.level,
                    health.silence,
                    entry.history.len()
                )
            })
            .collect();
        let seen = format!("{seen:?} {:?}", machines.grants(&home));
        if seen != last {
            println!("{:>5} ms  {seen}", started.elapsed().as_millis());
            last = seen;
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}
