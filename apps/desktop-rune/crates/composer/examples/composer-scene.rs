//! The composer under an empty page, over the store's fixtures. `SCENE` picks what it shows:
//! `home`, `asking`, or by default the long thread. The fixtures have no server, so the send
//! button is off; `examples/live.rs` sends for real.

use rune::{Cx, El, col, el};
use t3_core::{App, Route, Slot};
use t3_store::fixtures;

fn main() {
    t3_core::demo::run("Composer", (900.0, 560.0), setup, view);
}

fn setup(app: &mut App) {
    let folder = format!("composer-scene-{}", std::process::id());
    t3_store::register(app);
    t3_prefs::register_in(app, &std::env::temp_dir().join(folder));
    t3_ui::register(app);
    t3_branch::register(app);
    t3_composer_menus::register(app);
    t3_model_picker::register(app);
    t3_attachments::register(app);
    t3_queue::register(app);
    t3_requests::register(app);
    t3_composer::register(app);
    app.on_key = Some(t3_prefs::keys::on_key);
    let fixtures = fixtures::fill(app);
    app.route = match std::env::var("SCENE").as_deref() {
        Ok("home") => Route::Home,
        Ok("asking") => Route::Thread(fixtures.asking),
        _ => Route::Thread(fixtures.long),
    };
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let composer = app.slot(&Slot::Composer, cx).unwrap_or_else(el);
    let start = app.route == Route::Home && t3_composer::current(app).is_none();
    let page = col().w_full().h_full().child(el().grow(1.0)).child(composer);
    page.children(start.then(|| {
        el().key("start").on_mount(|app: &mut App, tx: &mut rune::Tx| {
            app.emit(tx, t3_core::intent::Navigate(Route::Home));
        })
    }))
}
