//! The whole sidebar beside an empty page, over made-up threads:
//! `SCENE=shelves cargo run -p t3-sidebar --example sidebar-scene -- --settle --snap out.png`.
//! `SCENE` takes any of the words asked for below.

use rune::{Cx, El, Tx, el, row, text};
use t3_core::{App, Route, Slot, ThreadRef};
use t3_prefs::client;
use t3_ui::font;

fn main() {
    t3_core::demo::run("Sidebar", (900.0, 720.0), setup, view);
}

fn scene(word: &str) -> bool {
    std::env::var("SCENE").is_ok_and(|scene| scene.split(',').any(|it| it == word))
}

fn setup(app: &mut App) {
    let settings = std::env::temp_dir().join(format!("sidebar-scene-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &settings);
    t3_ui::register(app);
    client::update(app, &mut Tx::default(), |settings| {
        settings.boring_sidebar_enabled = scene("folders");
        settings.sidebar_working_shelf_enabled = scene("working");
        if scene("manual") {
            settings.sidebar_project_sort_order = client::ProjectSort::Manual;
        }
    });
    let shelves = ["shelf:Working", "shelf:Snoozed", "shelf:Settled"];
    if scene("shelves") {
        t3_prefs::ui_state::set(app, "sidebar.toggled", &shelves);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    t3_sidebar_row::register(app);
    t3_sidebar_chrome::register(app);
    t3_sidebar::register(app);
    if !scene("empty") {
        let shown = t3_store::fixtures::fill(app);
        app.route = Route::Thread(shown.long);
    }
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let sidebar = app.slot(&Slot::Sidebar, cx);
    let page = text(format!("{:?}", app.route)).font(font::ROW).color(app.colors.text_muted).wrap();
    let page = el().grow(1.0).w(0.0).h_full().px(60.0).py(60.0).child(page);
    row().w_full().h_full().on_mount(act).children(sidebar).child(page)
}

fn act(app: &mut App, tx: &mut Tx) {
    if scene("closed") {
        t3_sidebar_chrome::toggle(app, tx);
    }
    if scene("scoped") {
        let scope = t3_sidebar_chrome::scope(app);
        let keys = scope.pickable().take(1).map(|group| group.key.clone()).collect();
        t3_sidebar_chrome::set_scope(app, tx, keys);
    }
    if scene("settle") {
        let first: Vec<ThreadRef> = t3_sidebar::listed_threads(app).into_iter().take(1).collect();
        t3_sidebar::settle(app, tx, &first);
    }
}
