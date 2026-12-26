//! The card beside a conversation: `cargo run -p t3-thread-details --example thread-details-scene -- --realtime`.
//! `SCENE=busy` puts many of everything on the
//! thread, `ALL=1` turns on the parts that are off by default, and `THREAD` names another thread of
//! the fixtures. Calls to the stand-in server are printed. `STATE` names a folder that keeps the
//! folds between runs. Under `scripts/test-server.sh` it shows a new thread on that server instead.

mod answers;
mod live;
mod server;

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::{App, Environment, Route, demo, intent};
use t3_store::fixtures;
use t3_ui::{Button, ButtonKind, Icon, font};

fn main() {
    demo::run("Thread details", (1180.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    let name = format!("thread-details-scene-{}", std::process::id());
    let folder = std::env::temp_dir().join(std::env::var("STATE").unwrap_or(name));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    t3_workflows::register(app);
    t3_thread_details::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut rune::Tx::default(), light);
    }
    app.on::<intent::Navigate>(|app, _, to| {
        eprintln!("navigate {:?}", to.0);
        app.route = to.0.clone();
    });
    app.on::<intent::OpenPanel>(|_, _, open| eprintln!("open {:?}", open.panel));
    app.on::<intent::InsertText>(|_, _, insert| eprintln!("insert {:?}", insert.text));
    if let (Ok(url), Ok(token)) = (std::env::var("T3_URL"), std::env::var("T3_TOKEN")) {
        return live::connect(app, url, &token, &folder);
    }
    let shown = fixtures::fill(app);
    let mut thread = shown.long;
    if let Ok(other) = std::env::var("THREAD") {
        thread.thread = other.as_str().into();
    }
    let home = thread.environment.clone();
    app.route = Route::Thread(thread);
    let environment = Environment {
        label: "Studio".into(),
        http_base: "http://127.0.0.1:1".into(),
        access_token: String::new(),
        client: server::start(),
    };
    app.environments.insert(home.clone(), environment);
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        show_all(app, tx);
        app.emit(tx, intent::Connected(home));
    });
}

fn show_all(app: &mut App, tx: &mut Tx) {
    if std::env::var_os("ALL").is_some() {
        t3_prefs::client::update(app, tx, |settings| {
            settings.thread_details_usage_enabled = true;
            settings.thread_details_items.insert("tasks".into(), true);
            settings.thread_details_items.insert("machineLoad".into(), true);
        });
    }
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let Route::Thread(thread) = &app.route else { return el() };
    let toggled = thread.clone();
    let button = Button::icon(Icon::SquareMenu, "Toggle thread details")
        .key("toggle")
        .kind(ButtonKind::GhostMuted)
        .pressed(t3_thread_details::is_open(app, thread))
        .on_press(move |app, tx| t3_thread_details::toggle(app, tx, &toggled))
        .build(app);
    let header = row()
        .key("thread-header")
        .w_full()
        .h(52.0)
        .px(12.0)
        .items_center()
        .justify_end()
        .child(button);
    let line = "The conversation stays where it is while the card floats over it. ".repeat(6);
    let words = text(line).font(font::BODY).color(app.colors.text_prose).wrap();
    let lane = col().w_full().max_w(768.0).child(words);
    let conversation = col().w_full().px(24.0).items_center().child(lane);
    col().key("thread").w_full().h_full().child(header).child(conversation)
}
