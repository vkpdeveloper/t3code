//! The composer under an empty page, over the store's fixtures and a stand-in server. `SCENE` picks
//! what it shows: `home`, `asking`, `done`, or by default the long thread. `T3_MODE=light` turns it light,
//! and `--script` opens what is on it. `examples/live.rs` sends for real.

use rune::{Cx, El, Tx, col, el};
use t3_core::{App, Environment, Route, Slot, ThreadRef, intent};
use t3_settings_appearance::library;
use t3_store::fixtures;

#[path = "../../model-picker/examples/standin/mod.rs"]
mod standin;

fn main() {
    t3_core::demo::run("Composer", (900.0, 560.0), setup, view);
}

fn setup(app: &mut App) {
    let folder = format!("composer-scene-{}", std::process::id());
    t3_store::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join(folder));
    t3_ui::register(app);
    t3_settings_appearance::register(app);
    t3_machines::register(app);
    t3_branch::register(app);
    t3_composer_menus::register(app);
    t3_model_picker::register(app);
    t3_attachments::register(app);
    t3_queue::register(app);
    t3_requests::register(app);
    t3_composer::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        library::set_mode(app, &mut Tx::default(), library::Mode::Light);
    }
    let fixtures = fixtures::fill(app);
    let environment = fixtures.long.environment.clone();
    app.route = match std::env::var("SCENE").as_deref() {
        Ok("home") => Route::Home,
        Ok("asking") => Route::Thread(fixtures.asking),
        Ok("done") => {
            Route::Thread(ThreadRef { environment: environment.clone(), thread: "issue".into() })
        }
        _ => Route::Thread(fixtures.long),
    };
    let client = t3_rpc::Client::connect(&standin::serve(), |_| {}).expect("the server is up");
    let connected = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, intent::Connected(environment));
        if let Route::Thread(thread) = app.route.clone() {
            t3_store::open_thread(app, &thread);
        }
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let composer = app.slot(&Slot::Composer, cx).unwrap_or_else(el);
    let start = app.route == Route::Home && t3_composer::current(app).is_none();
    let page = col().w_full().h_full().child(el().grow(1.0)).child(composer);
    page.children(start.then(|| {
        el().key("start").on_mount(|app: &mut App, tx: &mut Tx| {
            app.emit(tx, intent::Navigate(Route::Home));
        })
    }))
}
