//! The timeline with made-up threads.
//!
//! `cargo run -p t3-timeline --example timeline -- --realtime --at 2 --snap out.png`
//! `SHOW` picks the thread: `long` (the default), `asking`, `empty`, `home`, or `bulk`, which a
//! stand-in server sends with 5000 items and then writes to 60 times a second.
//! With `bulk`, `OLDER=1` leaves the history to load page by page, and `GROW=1` adds a message a
//! second instead of writing. `BACK=1` leaves the thread for another after 4 s and returns.
//! `REVEAL=<item id>` jumps to an item, and `STREAM=1` writes to the long thread.

mod server;

use std::time::Duration;

use rune::{Cx, El, Tx};
use t3_core::intent::{AddContext, Connected, Navigate, RevealItem};
use t3_core::{App, Environment, Route, Slot, ThreadRef};
use t3_store::fixtures;

fn main() {
    t3_core::demo::run("Timeline", (1000.0, 860.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    app.slot(&Slot::Timeline, cx).expect("the timeline fills its slot")
}

fn setup(app: &mut App) {
    t3_store::register(app);
    let state = std::env::temp_dir().join(format!("t3-timeline-{}", std::process::id()));
    t3_prefs::register_in(app, &state);
    t3_ui::register(app);
    t3_markdown::register(app);
    t3_timeline_work::register(app);
    t3_timeline_user::register(app);
    t3_timeline_cards::register(app);
    t3_timeline::register(app);
    t3_thread_find::register(app);
    // The sidebar does this in the app.
    app.on::<Navigate>(|app, _, Navigate(route)| app.route = route.clone());

    app.on::<AddContext>(|_, _, added| println!("cited: {}", added.label));

    let shown = fixtures::fill(app);
    let other = shown.asking.clone();
    let show = std::env::var("SHOW").unwrap_or_default();
    let thread = match show.as_str() {
        "home" => return,
        "asking" => shown.asking,
        "empty" => ThreadRef { thread: "empty".into(), ..shown.long },
        _ => shown.long,
    };
    if show == "bulk" || show == "empty" {
        let client = t3_rpc::Client::connect(&server::start(&thread.thread), |_| {})
            .expect("the server is up");
        let connected = Environment {
            label: "This computer".into(),
            http_base: server::start_history(&thread.thread),
            access_token: String::new(),
            client,
        };
        app.environments.insert(thread.environment.clone(), connected);
    }
    let reveal = std::env::var("REVEAL").ok();
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        if app.environments.contains_key(&thread.environment) {
            app.emit(tx, Connected(thread.environment.clone()));
        }
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
        if let Some(item) = reveal {
            app.emit(tx, RevealItem { thread: thread.clone(), item: item.into() });
        }
        if std::env::var("BACK").is_ok() {
            for (wait, thread) in [(4000, other), (5500, thread.clone())] {
                t3_ui::after(app, Duration::from_millis(wait), move |app, tx| {
                    app.emit(tx, Navigate(Route::Thread(thread)));
                });
            }
        }
        if std::env::var("STREAM").is_ok() {
            write(app, thread, 0);
        }
    });
}

fn write(app: &mut App, thread: ThreadRef, at: usize) {
    t3_ui::after(app, Duration::from_millis(50), move |app, tx| {
        let word = server::WORDS[at % server::WORDS.len()];
        fixtures::stream_text(app, tx, &thread, word);
        write(app, thread, at + 1);
    });
}
