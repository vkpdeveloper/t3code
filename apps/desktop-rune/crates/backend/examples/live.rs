//! Runs the real thing without the rest of the app and prints what happens, one line per change.
//! Commands come from standard input: see `obey`. It needs a display; `xvfb-run` provides one.

use rune::{AppSpec, Cx, El, Tx, el};
use t3_backend::{Changed, PairingTarget, Phase, SshTarget};
use t3_core::{App, intent};

fn main() {
    let app = rune::App::new(AppSpec::new("Backend", (760.0, 600.0), App::default, view));
    let handle = app.handle();
    let commands = handle.clone();
    app.on_quit_cleanup(t3_backend::QUIT_LIMIT, t3_backend::quit)
        .init(move || {
            let mut app = App::default();
            app.handle = Some(handle);
            t3_prefs::register(&mut app);
            t3_ui::register(&mut app);
            t3_backend::register(&mut app);
            app.insert(Seen::default());
            app.on::<intent::Connected>(|_, _, event| println!("CONNECTED {}", event.0));
            app.on::<intent::Disconnected>(|_, _, event| println!("DISCONNECTED {}", event.0));
            app.on::<Changed>(|app, _, _| print_changes(app));
            std::thread::spawn(move || {
                for line in std::io::stdin().lines().map_while(Result::ok) {
                    commands.update(move |app: &mut App, tx: &mut Tx| obey(app, tx, &line));
                }
            });
            app
        })
        .run();
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    app.compose(el().w_full().h_full().fill(app.colors.canvas), cx)
}

#[derive(Default)]
struct Seen(Vec<String>);

fn print_changes(app: &mut App) {
    let now: Vec<_> = t3_backend::connections(app)
        .map(|info| {
            let server = t3_backend::server(app, &info.id).map(|server| {
                let failure = server.failure.as_ref().map(|f| (f.kind, f.reason.to_string()));
                format!(
                    " | server {:?} pid={} restarts={} {failure:?}",
                    server.phase,
                    server.pid.unwrap_or_default(),
                    server.restarts
                )
            });
            let failure = info.status.failure.as_ref().map(|f| (f.kind, f.message.to_string()));
            format!(
                "{} {:?} {:?} enabled={} attempt={} {failure:?}{}",
                info.id,
                info.label,
                info.status.phase,
                info.enabled,
                info.status.attempt,
                server.unwrap_or_default()
            )
        })
        .collect();
    let seen = std::mem::replace(&mut app.get_mut::<Seen>().0, now.clone());
    for line in now.iter().filter(|line| !seen.contains(line)) {
        println!("{line}");
    }
    for old in seen.iter().filter_map(|line| line.split(' ').next()) {
        if t3_backend::connection(app, old).is_none() {
            println!("GONE {old}");
        }
    }
}

fn obey(app: &mut App, tx: &mut Tx, line: &str) {
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    match command {
        "restart" => t3_backend::restart_server(app, tx, rest),
        "retry" => t3_backend::retry(app, tx, rest),
        "wake" => t3_backend::wake(app),
        "on" => t3_backend::set_enabled(app, tx, rest, true),
        "off" => t3_backend::set_enabled(app, tx, rest, false),
        "remove" => t3_backend::remove(app, tx, rest),
        "log" => println!("{:?}", t3_backend::server_log(app, rest)),
        "network" => t3_backend::update_settings(app, tx, |settings| {
            settings.server_exposure_mode = rest.to_owned();
        }),
        "pair" => match PairingTarget::from_link(rest) {
            Ok(target) => t3_backend::pair(app, target, |_, _, result| println!("PAIR {result:?}")),
            Err(error) => println!("PAIR {error:?}"),
        },
        "move" => {
            let (id, address) = rest.split_once(' ').unwrap_or((rest, ""));
            t3_backend::update_address(app, id, address, |_, _, result| {
                println!("MOVE {result:?}")
            });
        }
        "ssh" => {
            t3_backend::add_ssh(app, SshTarget::new(rest), |_, _, result| {
                println!("SSH {result:?}")
            });
        }
        "call" => {
            let open = t3_backend::connection(app, rest)
                .filter(|info| info.status.phase == Phase::Connected)
                .and_then(|info| info.environment.clone());
            let Some(open) = open else { return println!("CALL not connected") };
            app.call(&open, "server.probe", serde_json::json!({}), |_, _, result| {
                println!("CALL ok={}", result.is_ok());
            });
        }
        "quit" => {
            if let Some(handle) = &app.handle {
                handle.quit();
            }
        }
        _ => println!("unknown command {command}"),
    }
}
