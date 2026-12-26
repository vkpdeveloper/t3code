//! The Usage page over two stand-in servers in this process that report made-up figures.
//!
//! `cargo run -p t3-usage --example usage-scene -- --realtime --at 2 --snap out.png --script s.json`
//! `METRIC=cost|tokens|limits` and `DAYS=1|7|30|90` pick what it opens on. `SCENE=access|failed|
//! denied|mixed|partway|reading|nothing|quiet` changes what the servers say, and `SCENE=meter`
//! shows the small meters instead. `MODE=light` is the light theme. Under `scripts/test-server.sh` it shows that server's figures.

mod server;

use rune::{AppSpec, Cx, El, KeyEvent, Tx, col, el, row};
use serde_json::json;
use t3_core::intent::Connected;
use t3_core::{App, Environment, EnvironmentId, Route, Slot};
use t3_settings_appearance::library;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// As `t3_core::demo::run`, with the app's shortcuts.
fn main() {
    let window = |app: &App, cx: &mut Cx<App>| {
        let body =
            el().w_full()
                .h_full()
                .fill(app.colors.canvas)
                .child(library::themed(app, cx, |cx| view(app, cx)));
        app.compose(body, cx)
    };
    let spec = AppSpec::new("Usage", (1280.0, 900.0), App::default, window);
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
    t3_ui::register(app);
    let dir = std::env::temp_dir().join(format!("t3-usage-{}", std::process::id()));
    t3_prefs::register_in(app, &dir);
    t3_store::register(app);
    let metric = Some(env("METRIC")).filter(|it| !it.is_empty()).unwrap_or("cost".into());
    let days: u32 = env("DAYS").parse().unwrap_or(30);
    let choices = json!({ "metric": metric, "windowDays": days, "hiddenProviders": [] });
    t3_prefs::ui_state::set(app, "usagePage", &choices);
    t3_settings_appearance::register(app);
    t3_usage::register(app);
    if std::env::var("MODE").as_deref() == Ok("light") {
        library::set_mode(app, &mut Tx::default(), library::Mode::Light);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    app.modal = Some(Route::Page("usage"));
    if env("SCENE") == "nothing" {
        return;
    }
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        t3_settings_connections::register(app);
        let session = t3_core::session::Session::sign_in(&url, &token).expect("it lets us in");
        let client = session.connect(|_| {}).expect("it is up");
        let access_token = session.access_token.clone();
        let known = Environment { label: "Test".into(), http_base: url, access_token, client };
        let id = EnvironmentId::from("test");
        app.environments.insert(id.clone(), known);
        handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(id)));
        return;
    }
    for (id, label) in [("desk", "This computer"), ("mini", "Mac mini")] {
        let client = t3_rpc::Client::connect(&server::serve(id), |_| {}).expect("it is up");
        let known = Environment {
            label: label.into(),
            http_base: String::new(),
            access_token: String::new(),
            client,
        };
        let can_edit = env("READ_ONLY") != id;
        let scopes: &[&str] = if can_edit { &["settings:write"] } else { &[] };
        t3_settings_connections::set_demo_permissions(app, id, scopes);
        let id = EnvironmentId::from(id);
        app.environments.insert(id.clone(), known);
        handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Connected(id)));
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    if env("SCENE") != "meter" {
        return app.slot(&Slot::Page("usage"), cx).unwrap_or_else(el);
    }
    let desk = EnvironmentId::from("desk");
    let card = |instance: &str, model: Option<&str>| {
        let meter = t3_usage::limit_meter(app, &desk, instance, model).unwrap_or_else(el);
        col().w(320.0).padding(12.0).radius(12.0).fill(app.colors.raised).child(meter)
    };
    let bars = t3_prefs::server::providers(app, &desk).iter().filter_map(|provider| {
        let limits = provider.rest.get("usageLimits")?;
        t3_usage::limit_bars(app, &provider.driver, provider.accent_color.as_deref(), limits)
    });
    row()
        .padding(24.0)
        .gap(24.0)
        .child(
            col()
                .gap(16.0)
                .child(card("claudeAgent", Some("claude-opus-4-8")))
                .child(card("codex", Some("gpt-5.4")))
                .child(card("cursor", None)),
        )
        .child(col().w(280.0).gap(16.0).children(bars))
}
