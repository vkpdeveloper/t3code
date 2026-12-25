//! An agent's page and a tool's map in the chat, from a made-up server inside this program:
//! `cargo run -p t3-timeline --example pages -- --realtime`.
//!
//! On a Mac both are live. Each tries what it must not be able to do, and the terminal says what
//! came of it within seven seconds. `SHOW=many` has more pages than may run at once, and `SHOW=old`
//! a map from a server that is too old. `THEME=1` changes the theme after nine seconds, `LEAVE=1`
//! opens another page then, and `WIDE=1` lets pages grow wider than the chat.
//!
//! Elsewhere a stand-in takes the place of the web view, so only what is around the pages can be
//! seen. `ACT` picks what it does: `ask`, `full`, `page`, `close` or `leave`.
//! `T3_MODE=light` draws it on the light theme.

mod server;

use std::time::Duration;

use rune::{Cx, El, Tx};
use t3_core::intent::{Connected, Navigate};
use t3_core::{App, Environment, Route, Slot, ThreadRef};
use t3_settings_appearance::library::{Mode, set_mode};

const EXPECTED: [&str; 18] = [
    "page: is told the theme again once it runs",
    "page: has the colours of the theme",
    "page: has no cookies",
    "page: cannot see the side of the app",
    "page: cannot open a window",
    "page: cannot reach the server",
    "page: cannot reach another port",
    "page: cannot reach it by name",
    "page: its frame is as tall as it is",
    "app: is answered over its own port",
    "app: knows its theme and time zone",
    "app: may read from its server",
    "app: cannot open a link by itself",
    "app: cannot go full screen by itself",
    "app: cannot reach the server",
    "app: got what it was called with",
    "app: got the tool's result",
    "app: knows its width",
];

pub fn show() -> String {
    std::env::var("SHOW").unwrap_or_default()
}

fn main() {
    let width = std::env::var("WIDTH").ok().and_then(|width| width.parse().ok());
    t3_core::demo::run("Pages in the chat", (width.unwrap_or(1000.0), 900.0), setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    app.slot(&Slot::Timeline, cx).expect("the timeline fills its slot")
}

fn setup(app: &mut App) {
    #[cfg(not(target_os = "macos"))]
    if std::env::var_os("PLAIN").is_none() {
        t3_web_view::pretend();
    }
    t3_store::register(app);
    let state = std::env::temp_dir().join(format!("t3-pages-{}", std::process::id()));
    t3_prefs::register_in(app, &state);
    t3_ui::register(app);
    t3_markdown::register(app);
    t3_timeline_work::register(app);
    t3_timeline_user::register(app);
    t3_chat_pages::register(app);
    t3_timeline_cards::register(app);
    t3_timeline::register(app);
    t3_thread_find::register(app);
    t3_settings_appearance::register(app);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        set_mode(app, &mut Tx::default(), Mode::Light);
    }
    app.on::<Navigate>(|app, _, Navigate(route)| {
        println!("opened {}", if *route == Route::Home { "home" } else { "a thread" });
        app.route = route.clone();
    });
    t3_store::fixtures::fill(app);
    let environment = Environment {
        label: "This computer".into(),
        http_base: server::files(),
        access_token: String::new(),
        client: server::start(),
    };
    app.environments.insert("fixtures".into(), environment);

    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        app.emit(tx, Connected("fixtures".into()));
        if std::env::var_os("WIDE").is_some() {
            t3_prefs::client::update(app, tx, |settings| {
                settings.html_preview_width = t3_prefs::client::HtmlPreviewWidth::Wide;
            });
        }
        let thread = ThreadRef { environment: "fixtures".into(), thread: "pages".into() };
        app.emit(tx, Navigate(Route::Thread(thread)));
        #[cfg(not(target_os = "macos"))]
        stand_in::start(app);
        if cfg!(target_os = "macos") {
            t3_ui::after(app, Duration::from_secs(7), |_, _| server::finish(&EXPECTED));
        }
        t3_ui::after(app, Duration::from_secs(9), |app, tx| {
            if std::env::var_os("THEME").is_some() {
                println!("the theme changes, and both pages should follow");
                set_mode(app, tx, Mode::Light);
            }
            if std::env::var_os("LEAVE").is_some() {
                app.emit(tx, Navigate(Route::Home));
            }
        });
    });
}

/// Does what the pages would, where there is no web view.
#[cfg(not(target_os = "macos"))]
mod stand_in {
    use serde_json::{Value, json};
    use t3_web_view::Event;

    use super::*;

    pub fn start(app: &App) {
        println!("There is no web view here, so a stand-in is shown and nothing is checked.");
        t3_ui::after(app, Duration::from_millis(500), |app, _| {
            for (key, view) in t3_chat_pages::views(app) {
                view.act(Event::Loaded);
                let say = |message: Value| view.act(Event::Message(message.to_string()));
                if key.contains("map") {
                    let ready = "ui/notifications/initialized";
                    say(json!({ "jsonrpc": "2.0", "id": 1, "method": "ui/initialize" }));
                    say(json!({ "jsonrpc": "2.0", "method": ready }));
                }
                say(json!({ "jsonrpc": "2.0", "method": "ui/notifications/size-changed",
                    "params": { "width": 728, "height": 320 } }));
            }
        });
        t3_ui::after(app, Duration::from_millis(900), act);
    }

    fn act(app: &mut App, _: &mut Tx) {
        let act = std::env::var("ACT").unwrap_or_default();
        let (page, method, params) = match act.as_str() {
            "ask" => {
                let place = json!({ "name": "Kaffa", "at": [59.91, 10.75] });
                ("map", "tools/call", json!({ "name": "save_place", "arguments": place }))
            }
            "full" => ("map", "ui/request-display-mode", json!({ "mode": "fullscreen" })),
            "close" => ("map", "ui/notifications/request-teardown", json!({})),
            _ => ("", "", json!({})),
        };
        for (key, view) in t3_chat_pages::views(app) {
            if act == "page" && key.contains("chart") {
                view.act(Event::Hovered(true));
            }
            if act == "leave" && key.contains("map") {
                view.act(Event::Gone(t3_web_view::Gone::Navigated));
            }
            if !page.is_empty() && key.contains(page) {
                let mut message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
                if !method.contains("notifications") {
                    message["id"] = 9.into();
                }
                view.act(Event::Message(message.to_string()));
            }
        }
    }
}
