//! The issues page against a stand-in tracker held in memory; nothing here reaches a real one.
//! `SCENE` picks what it answers: `empty`, `signed-out`, `failing` or `slow` (never).
//! `PANEL=1` draws the thread's side panel instead of the page.

#[path = "../../../images/examples/support/pictures.rs"]
mod pictures;
mod server;

use rune::{Cx, El, Tx, el};
use t3_core::{App, Environment, Route, Slot, demo, intent};

const ISSUE: &str = "https://github.com/acme/field-notes/issues/31";

fn main() {
    demo::run("Issues", (1200.0, 760.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    if std::env::var_os("PANEL").is_some() {
        let environment = t3_store::fixtures::ENVIRONMENT.into();
        return t3_issues::panel(app, cx, &environment, ISSUE);
    }
    app.slot(&Slot::Page("issues"), cx).unwrap_or_else(el)
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("issues-scene-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    t3_ui::register(app);
    t3_sidebar_chrome::register(app);
    // The scene has no sidebar, so its bars make room for the button that brings one back.
    if t3_sidebar_chrome::is_open(app) {
        t3_sidebar_chrome::toggle(app, &mut Tx::default());
    }
    t3_markdown::register(app);
    t3_pr_code::register(app);
    t3_pr_detail::register(app);
    t3_issues::register(app);
    if std::env::var("THEME").is_ok_and(|theme| theme == "light") {
        t3_settings_appearance::register(app);
        let light = t3_settings_appearance::library::Mode::Light;
        t3_settings_appearance::library::set_mode(app, &mut Tx::default(), light);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    app.on::<intent::Navigate>(|_, _, to| eprintln!("goes to {:?}", to.0));
    app.on::<intent::OpenPanel>(|_, _, _| eprintln!("opens a panel"));
    let environment = t3_store::fixtures::fill(app).long.environment;
    let client = t3_rpc::Client::connect(&server::serve(), |_| {}).expect("the server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: pictures::base().into(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    app.route = Route::Page("issues");
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, intent::Connected(environment.clone()));
    });
}
