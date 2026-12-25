//! Every kind of work item, as a stand-in server in this process sends them, so output streams and
//! held back parts load through the real calls.
//!
//! `cargo run -p t3-timeline-work --example timeline-work-scene -- --settle --snap out.png`
//! `SHOW=rows|group|live` picks what is drawn, and `T3_MODE=light` draws it on the light theme.

mod server;

use std::sync::Arc;

use rune::{Cx, El, ScrollSpec, Tx, col, text};
use rune_kit::ScrollBar;
use t3_core::intent::{Connected, Navigate, OpenPanel};
use t3_core::{App, Environment, ThreadRef};
use t3_store::{Store, fixtures};
use t3_ui::font;

struct Scene {
    thread: ThreadRef,
    show: String,
    asked: Option<String>,
}

fn main() {
    t3_core::demo::run("Timeline work", (860.0, 900.0), setup, view);
}

fn setup(app: &mut App) {
    t3_store::register(app);
    let state = std::env::temp_dir().join(format!("t3-timeline-work-{}", std::process::id()));
    t3_prefs::register_in(app, &state);
    t3_ui::register(app);
    t3_markdown::register(app);
    t3_timeline_work::register(app);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        use t3_settings_appearance::library::{Mode, set_mode};
        t3_settings_appearance::register(app);
        set_mode(app, &mut Tx::default(), Mode::Light);
    }
    // The fixture thread, whose items the server's snapshot replaces.
    let thread = fixtures::fill(app).long;
    let show = std::env::var("SHOW").unwrap_or_else(|_| "rows".into());
    app.insert(Scene { thread: thread.clone(), show: show.clone(), asked: None });
    app.on::<OpenPanel>(|app, _, open| {
        app.get_mut::<Scene>().asked = Some(format!("{:?}", open.panel));
    });
    app.on::<Navigate>(|app, _, Navigate(route)| {
        app.get_mut::<Scene>().asked = Some(format!("{route:?}"));
    });

    let client = t3_rpc::Client::connect(&server::start(show), |_| {}).expect("the server is up");
    let environment = thread.environment.clone();
    let connected = Environment {
        label: "This computer".into(),
        http_base: String::new(),
        access_token: String::new(),
        client,
    };
    app.environments.insert(environment.clone(), connected);
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, Connected(environment));
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let scene = app.get::<Scene>();
    let thread = &scene.thread;
    let items = app.get::<Store>().detail(thread).into_iter().flat_map(|detail| detail.items());
    let ids: Vec<Arc<str>> = items.map(|item| Arc::clone(&item.id)).collect();
    let rows = match scene.show.as_str() {
        "rows" => ids.iter().map(|id| t3_timeline_work::row(app, cx, thread, id)).collect(),
        _ if ids.is_empty() => Vec::new(),
        show => vec![t3_timeline_work::group(app, cx, thread, &ids, show == "live")],
    };
    let prose = |words: &'static str| text(words).font(font::BODY).color(app.colors.text_prose);
    let asked =
        scene.asked.clone().map(|asked| text(asked).font(font::SMALL).color(app.colors.link));
    let column = col()
        .w_full()
        .max_w(768.0)
        .gap(6.0)
        .child(prose("I'll look at how the search index is built first."))
        .children(rows)
        .child(prose("The index now loads once per workspace."))
        .children(asked);
    let page = col().w_full().items_center().padding(24.0).child(column);
    let scroller = col().key("page").w_full().h_full().scroll(ScrollSpec::default());
    scroller.child(page).scroll_bar(&app.kit)
}
