//! The browser panel with real pages, from a made-up shop inside this program:
//! `cargo run -p t3-preview --example browser -- --realtime`.
//!
//! On a Mac it opens the shop, uses the panel by itself and prints what it checked, in about
//! fifteen seconds. Then the panel is yours. `STAY=1` only opens the shop, `T3_MODE=light` draws
//! it on the light theme, and `WIDTH` and `HEIGHT` size the window.
//!
//! Elsewhere a stand-in takes the place of the web view and shows no page, so only the panel's own
//! part is checked. `SHOW` stops there at `failed`, `find`, `phone`, `mark`, `tabs` or `start`.

mod server;

use std::cell::Cell;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rune::{Cx, El, Tx};
use serde_json::json;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::client::{self, BrowserProfile, BrowserProfileKind, BrowserViewport};
use t3_preview::scene::{self, tab};
use t3_settings_appearance::library::{Mode, set_mode};

/// How long one thing may take before it counts as not working.
const PATIENCE: Duration = Duration::from_secs(4);
const REAL: bool = cfg!(target_os = "macos");
const FILL: BrowserViewport = BrowserViewport::Fill;
const PHONE: BrowserViewport = BrowserViewport::Freeform { width: 390.0, height: 700.0 };

static SHOP: OnceLock<String> = OnceLock::new();
static NOWHERE: OnceLock<String> = OnceLock::new();

struct Step {
    /// What `SHOW` calls it.
    name: &'static str,
    checks: &'static str,
    /// Needs a page that really loads.
    real: bool,
    act: fn(&mut App, &mut Tx),
    holds: fn(&App) -> bool,
}

const fn step(checks: &'static str, act: fn(&mut App, &mut Tx), holds: fn(&App) -> bool) -> Step {
    Step { name: "", checks, real: false, act, holds }
}

const fn real(checks: &'static str, act: fn(&mut App, &mut Tx), holds: fn(&App) -> bool) -> Step {
    Step { name: "", checks, real: true, act, holds }
}

fn on(app: &App, path: &str) -> bool {
    tab(app).is_some_and(|tab| tab.is_open && tab.url == at(path))
}

fn at(path: &str) -> String {
    format!("{}{path}", SHOP.get().expect("the shop"))
}

fn titled(app: &App, title: &str) -> bool {
    tab(app).is_some_and(|tab| tab.title == title)
}

fn width() -> Option<f64> {
    server::said("width").and_then(|width| width.parse().ok())
}

/// A number to compare with after something changed.
fn before() -> &'static Cell<f64> {
    thread_local!(static BEFORE: &'static Cell<f64> = Box::leak(Box::new(Cell::new(0.0))));
    BEFORE.with(|before| *before)
}

fn steps() -> Vec<Step> {
    let nothing: fn(&mut App, &mut Tx) = |_, _| {};
    vec![
        step("opens a page and shows its address", nothing, |app| on(app, "/")),
        real("shows the page's title", nothing, |app| titled(app, "Atlas shop")),
        real("the page has the theme of the app", nothing, |app| {
            let wanted = if app.colors.is_dark() { "dark" } else { "light" };
            server::said("scheme").as_deref() == Some(wanted)
        }),
        real(
            "the page turns light from the menu",
            |app, _| scene::adjust(app, json!({ "colorScheme": "light" })),
            |_| server::said("scheme").as_deref() == Some("light"),
        ),
        real(
            "the page turns dark from the menu",
            |app, _| scene::adjust(app, json!({ "colorScheme": "dark" })),
            |_| server::said("scheme").as_deref() == Some("dark"),
        ),
        real("a page cannot open a tab by itself", nothing, |app| {
            scene::tabs(app) == 1 && server::asked("/basket?by-itself").is_empty()
        }),
        step(
            "goes to the address typed, and can go back",
            |app, tx| scene::enter(app, tx, &at("/basket")),
            |app| on(app, "/basket") && tab(app).is_some_and(|tab| tab.can_go_back),
        ),
        real("the page has the keyboard after that", nothing, |app| {
            scene::page(app).is_some_and(t3_web_view::WebView::is_focused)
        }),
        real("the page's cookie came along", nothing, |_| {
            server::asked("/basket").iter().any(|cookies| cookies.contains("basket=3"))
        }),
        step(
            "goes back",
            |app, tx| scene::go_through_history(app, tx, -1),
            |app| on(app, "/") && tab(app).is_some_and(|tab| tab.can_go_forward),
        ),
        step(
            "goes forward",
            |app, tx| scene::go_through_history(app, tx, 1),
            |app| on(app, "/basket"),
        ),
        real(
            "reloads",
            |app, _| {
                before().set(server::asked("/basket").len() as f64);
                scene::reload(app);
            },
            |app| on(app, "/basket") && server::asked("/basket").len() as f64 > before().get(),
        ),
        Step {
            name: "failed",
            ..step(
                "says why a page did not open",
                |app, tx| {
                    scene::enter(app, tx, NOWHERE.get().expect("an address"));
                    stand_in::fail(app);
                },
                |app| {
                    let failed = tab(app).and_then(|tab| tab.failed);
                    if let Some(why) = failed.as_ref().filter(|_| REAL) {
                        println!("      it says: {why}");
                    }
                    failed.is_some_and(|why| !why.is_empty())
                },
            )
        },
        step(
            "goes back from there to the page before",
            |app, tx| scene::go_through_history(app, tx, -1),
            |app| on(app, "/basket"),
        ),
        step("opens the shop again", |app, tx| scene::enter(app, tx, &at("/")), |app| on(app, "/")),
        Step {
            name: "find",
            ..step(
                "finds a word on the page",
                |app, tx| {
                    scene::find(app, tx, "teapot");
                    stand_in::found(app);
                },
                |app| scene::found(app) == Some(true),
            )
        },
        real(
            "says when a word is not there",
            |app, tx| scene::find(app, tx, "zebra"),
            |app| scene::found(app) == Some(false),
        ),
        real(
            "zooms in",
            |app, _| {
                scene::close_find(app);
                before().set(width().unwrap_or_default());
                scene::adjust(app, json!({ "zoomFactor": 1.5 }));
            },
            |_| width().is_some_and(|now| (before().get() / now - 1.5).abs() < 0.02),
        ),
        Step {
            name: "phone",
            ..step(
                "gives the page the width of a phone",
                |app, _| {
                    scene::close_find(app);
                    scene::adjust(app, json!({ "zoomFactor": 1.0 }));
                    scene::resize(app, &PHONE);
                },
                |_| !REAL || width().is_some_and(|now| (now - 390.0).abs() < 2.0),
            )
        },
        Step {
            name: "mark",
            ..step(
                "takes a picture of the page to mark",
                |app, tx| {
                    scene::resize(app, &FILL);
                    scene::mark(app, tx, [24.0, 90.0], [320.0, 180.0]);
                },
                |app| {
                    let size = scene::marked(app);
                    if let Some((width, height)) = size {
                        println!("      {width} by {height} pixels");
                    }
                    !REAL || size.is_some()
                },
            )
        },
        real(
            "a private tab has no cookies of the others",
            |app, tx| {
                scene::unmark(app);
                before().set(server::asked("/basket").len() as f64);
                client::update(app, tx, |settings| {
                    settings.browser_default_profile_id = "private".into();
                });
                scene::new_tab(app, tx);
                scene::enter(app, tx, &at("/basket"));
            },
            |app| {
                let asked = server::asked("/basket");
                on(app, "/basket")
                    && scene::tabs(app) == 2
                    && asked.len() as f64 > before().get()
                    && asked.last().is_some_and(String::is_empty)
            },
        ),
        Step {
            name: "tabs",
            ..step(
                "a second tab opens beside the first",
                |app, tx| {
                    scene::unmark(app);
                    if !REAL {
                        scene::new_tab(app, tx);
                        scene::enter(app, tx, &at("/basket"));
                    }
                },
                |app| scene::tabs(app) == 2,
            )
        },
        step(
            "closing a tab shows the one before it, still loaded",
            |app, tx| {
                before().set(server::asked("/").len() as f64);
                if let Some(tab) = tab(app) {
                    scene::close(app, tx, &tab.id);
                }
            },
            |app| {
                on(app, "/")
                    && scene::tabs(app) == 1
                    && server::asked("/").len() as f64 == before().get()
            },
        ),
        Step {
            name: "start",
            ..step(
                "an empty tab lists the pages opened before",
                |app, tx| {
                    client::update(app, tx, |settings| {
                        settings.browser_default_profile_id = "default".into();
                    });
                    scene::new_tab(app, tx);
                },
                |app| tab(app).is_none(),
            )
        },
    ]
}

fn main() {
    let side = |name| std::env::var(name).ok().and_then(|side| side.parse().ok());
    let size = (side("WIDTH").unwrap_or(820.0), side("HEIGHT").unwrap_or(760.0));
    t3_core::demo::run("Browser", size, setup, view);
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    match &app.route {
        Route::Thread(thread) => t3_preview::panel(app, cx, thread),
        _ => rune::el(),
    }
}

fn setup(app: &mut App) {
    stand_in::use_it();
    let state = std::env::temp_dir().join(format!("t3-browser-{}", std::process::id()));
    t3_store::register(app);
    t3_prefs::register_in(app, &state);
    t3_ui::register(app);
    t3_thread_find::register(app);
    t3_preview::register(app);
    t3_settings_appearance::register(app);
    if std::env::var("T3_MODE").is_ok_and(|mode| mode == "light") {
        set_mode(app, &mut Tx::default(), Mode::Light);
    }
    app.on_key = Some(t3_prefs::keys::on_key);
    client::update(app, &mut Tx::default(), |settings| {
        settings.browser_profiles.push(BrowserProfile {
            id: "private".into(),
            name: "Private".into(),
            kind: BrowserProfileKind::Incognito,
        });
    });
    SHOP.set(server::start()).expect("one shop");
    NOWHERE.set(server::nowhere()).expect("one address");
    let thread = t3_store::fixtures::fill(app).long;
    scene::own(app, thread.environment.clone());
    app.route = Route::Thread(thread.clone());
    let handle = app.handle.clone().expect("the demo gives the app a handle");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        open(app, tx, &thread);
        if std::env::var_os("STAY").is_none() {
            let steps: Vec<Step> = steps().into_iter().filter(|step| REAL || !step.real).collect();
            run(app, tx, steps.leak(), Instant::now(), true);
        }
    });
}

fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    t3_preview::open_url(app, tx, thread, &at("/"));
}

/// Goes on once a step holds, or its time is up.
fn run(app: &mut App, tx: &mut Tx, steps: &'static [Step], since: Instant, begins: bool) {
    let Some((step, rest)) = steps.split_first() else {
        println!("Done. What is left to try by hand: the links, buttons and fields of the shop.");
        return;
    };
    if begins {
        (step.act)(app, tx);
    }
    let holds = !begins && (step.holds)(app);
    let next = if holds || since.elapsed() > PATIENCE {
        println!("{}  {}", if holds { "ok  " } else { "FAIL" }, step.checks);
        if std::env::var("SHOW").is_ok_and(|show| show == step.name) {
            return;
        }
        (rest, Instant::now(), true)
    } else {
        (steps, since, false)
    };
    t3_ui::after(app, Duration::from_millis(100), move |app, tx| {
        run(app, tx, next.0, next.1, next.2);
    });
}

#[cfg(target_os = "macos")]
mod stand_in {
    use super::App;

    pub fn use_it() {}
    pub fn fail(_: &App) {}
    pub fn found(_: &App) {}
}

/// Does what a page would, where there is no web view.
#[cfg(not(target_os = "macos"))]
mod stand_in {
    use t3_web_view::{Event, State};

    use super::{App, NOWHERE, at, scene};

    pub fn use_it() {
        println!(
            "There is no web view here. A stand-in shows no pages: only the panel is checked."
        );
        t3_web_view::pretend();
    }

    fn act(app: &App, event: Event) {
        if let Some(page) = scene::page(app) {
            page.act(event);
        }
    }

    pub fn fail(app: &App) {
        let url = NOWHERE.get().cloned().unwrap_or_default();
        // The web view stays on the page it had.
        let before = State { url: at("/basket"), can_go_back: true, ..State::default() };
        act(app, Event::State(before));
        act(app, Event::Failed { url, message: "Could not connect to the server.".into() });
    }

    pub fn found(app: &App) {
        act(app, Event::Found(true));
    }
}
