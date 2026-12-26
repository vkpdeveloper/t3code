//! The browser panel. On this computer's own server, the pages the person opens run in the
//! system's web view, right in the window. All others run in the server's own headless browser and
//! arrive as pictures. Agents drive only those, through the server, so this client registers no
//! automation host.

mod address;
mod annotate;
mod capture;
mod chrome;
mod frames;
mod history;
mod keyboard;
mod live;
mod overlays;
mod pages;
#[doc(hidden)]
pub mod scene;
mod sessions;
mod state;
mod stream;
mod surface;
mod toolbar;
mod web_tabs;

use rune::{Cx, El, Tx, col};
use t3_core::intent::{Connected, Disconnected, OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::keys;

pub use state::start_tab;
use state::{Browser, browser};

#[cfg(target_os = "macos")]
pub use web_tabs::clear_profile;

pub fn register(app: &mut App) {
    app.insert(Browser::default());
    app.on(state::profiles_changed);
    app.on::<Connected>(|app, _, Connected(environment)| state::follow(app, environment));
    app.on::<Disconnected>(|app, _, Disconnected(environment)| state::unfollow(app, environment));
    app.on::<OpenPanel>(|app, tx, open| {
        if let Panel::Browser { url: Some(url) } = &open.panel {
            open_url(app, tx, &open.thread, url);
        }
    });
    keys::when(app, "previewOpen", |app, _| browser(app).shown.is_some());
    keys::when(app, "previewFocus", |app, tx| {
        browser(app).shown.is_some()
            && ([surface::PAGE, chrome::ADDRESS].iter().any(|key| tx.focus_within(key))
                || web_tabs::shown(app).is_some_and(t3_web_view::WebView::is_focused))
    });
    app.command("preview.refresh", |app, _| chrome::reload(app, false));
    app.command("preview.find", web_tabs::open_find);
    app.command("preview.focusUrl", chrome::focus_address);
    app.command("preview.zoomIn", |app, _| state::zoom(app, 1));
    app.command("preview.zoomOut", |app, _| state::zoom(app, -1));
    app.command("preview.resetZoom", |app, _| state::zoom(app, 0));
}

/// Opens an address in a new tab of a thread's browser, or in the system browser when the server
/// cannot run pages. Does not open the panel; send [`OpenPanel`] for that.
pub fn open_url(app: &mut App, tx: &mut Tx, thread: &ThreadRef, url: &str) {
    let Ok(url) = address::normalize(url) else {
        return state::failed(
            app,
            tx,
            "Could not open this address",
            "Enter an http or https URL.",
        );
    };
    if state::supported(app, &thread.environment) {
        state::open(app, tx, thread, &url, None);
    } else {
        t3_ui::open_link(app, tx, &url);
    }
}

pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let key = format!("browser-{}-{}", thread.environment, thread.thread);
    let (shown, hidden) = (thread.clone(), thread.clone());
    let root = col()
        .key(key.clone())
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_mount(move |app: &mut App, tx: &mut Tx| state::show(app, tx, &shown))
        .on_unmount(move |app: &mut App, tx: &mut Tx| state::hide(app, tx, &hidden));
    if browser(app).shown.as_ref() != Some(thread) {
        return root;
    }
    let width = cx.layout_with(&key, |rect| rect[2]).unwrap_or(480.0);
    let line = |under: &str| t3_ui::separator(app).key(format!("line-{under}"));
    let mut root = root;
    if let Some(tabs) = chrome::tabs(app) {
        root = root.child(tabs).child(line("tabs"));
    }
    root = root.child(chrome::bar(app)).child(line("bar"));
    if toolbar::is_shown(app) {
        root = root.child(toolbar::view(app, width)).child(line("device"));
    }
    if let Some(control) = pages::control_bar(app) {
        root = root.child(control).child(line("control"));
    }
    root.child(pages::body(app, thread))
}
