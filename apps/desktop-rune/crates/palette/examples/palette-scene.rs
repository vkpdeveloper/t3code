//! The palette over a plain window with made-up threads:
//! `OPEN=root cargo run -p t3-palette --example palette-scene -- --settle --snap out.png`, then `--script`.
//! `OPEN` is root, new-thread, files, content, add or none, and `TYPED` what is typed. Under
//! `scripts/test-server.sh` it uses that server instead of the made-up threads.

use std::sync::Arc;

use rune::{AppSpec, Cx, El, KeyEvent, Tx, col, text};
use t3_core::intent::{Connected, Navigate, OpenPanel};
use t3_core::session::Session;
use t3_core::{App, Environment, EnvironmentId, Route, Slot};
use t3_ui::font;

/// What the palette asked the rest of the app to do.
#[derive(Default)]
struct Heard(Vec<String>);

fn main() {
    let spec = AppSpec::new("Palette", (1000.0, 720.0), App::default, view);
    let app = rune::App::new(spec).on_key_capture(|app: &mut App, key: &KeyEvent, tx: &mut Tx| {
        app.on_key.is_some_and(|f| f(app, key, tx))
    });
    let handle = app.handle();
    app.init(move || {
        let mut app = App::default();
        app.handle = Some(handle);
        setup(&mut app);
        app
    })
    .run();
}

fn setup(app: &mut App) {
    let settings = std::env::temp_dir().join(format!("palette-{}", std::process::id()));
    t3_ui::register(app);
    t3_prefs::register_in(app, &settings);
    t3_store::register(app);
    t3_bots::register(app);
    t3_sidebar_chrome::register(app);
    t3_machines::register(app);
    t3_branch::register(app);
    t3_composer_menus::register(app);
    t3_model_picker::register(app);
    t3_attachments::register(app);
    t3_queue::register(app);
    t3_requests::register(app);
    t3_composer::register(app);
    t3_settings_general::register(app);
    t3_settings_connections::register(app);
    t3_settings_tools::register(app);
    t3_settings_appearance::register(app);
    t3_palette::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    app.insert(Heard::default());
    app.on::<Navigate>(|app, _, Navigate(route)| {
        if matches!(route, Route::Settings(_)) {
            app.modal = Some(route.clone());
            eprintln!("Opened {route:?}");
        } else {
            app.route = route.clone();
        }
        app.get_mut::<Heard>().0.push(format!("{route:?}"));
    });
    app.on::<OpenPanel>(|app, _, to| app.get_mut::<Heard>().0.push(format!("{:?}", to.panel)));
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        let session = Session::sign_in(&url, &token).expect("signs in");
        let client = session.connect(|why| println!("closed: {why}")).expect("connects");
        let access_token = session.access_token.clone();
        let server = Environment { label: "Test".into(), http_base: url, access_token, client };
        app.environments.insert(Arc::from("local"), server);
    } else {
        let made_up = t3_store::fixtures::fill(app);
        app.route = Route::Thread(made_up.asking);
    }
}

fn open(app: &mut App, tx: &mut Tx) {
    let known: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    for environment in known {
        app.emit(tx, Connected(environment));
    }
    if let Ok(prompt) = std::env::var("PROMPT")
        && let Some(thread) = t3_composer::current(app)
    {
        t3_composer::set_text(app, tx, &thread, &prompt);
    }
    let typed = std::env::var("TYPED").unwrap_or_default();
    match std::env::var("OPEN").as_deref() {
        Ok("new-thread") => t3_palette::open_new_thread_in(app, tx),
        Ok("files") => t3_palette::open_files(app, tx),
        Ok("content") => t3_palette::open_content_search(app, tx, &typed),
        Ok("add") => t3_palette::open_add_project(app, tx),
        Ok("none") => {}
        _ => t3_palette::open_search(app, tx, &typed),
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let heard = app.get::<Heard>().0.iter().rev().take(6);
    let lines = heard.map(|line| text(line.clone()).font(font::SMALL).color(c.text_muted));
    let window = col()
        .key("window")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(4.0)
        .fill(c.canvas)
        .on_mount(open)
        .children(lines);
    let window = if let Some(Route::Settings(section)) = app.modal
        && let Some(content) = app.slot(&Slot::Settings(section), cx)
    {
        t3_settings_general::frame(app, cx, section, content)
    } else {
        window
    };
    app.compose(window, cx)
}
