//! Any settings page in the window's own frame, over a made-up page behind it:
//! `PAGE=providers LOOK=grove MODE=light cargo run --example settings-window-scene -- --settle --snap page.png`.
//! Under `scripts/test-server.sh` it shows that server (`--realtime --at 5` instead of `--settle`).
//! `PAGE=usage` is the usage page. `UNDER=1` opens a menu on the page behind first, and `REOPEN=1`
//! opens the window again a second after it closes.

use rune::{AppHandle, Cx, El, Tx, col, el, text};
use t3_core::intent::{ModalChanged, Navigate};
use t3_core::{App, Route, Slot, demo};
use t3_settings_appearance::library;
use t3_ui::{Button, MenuItem, menu};

fn main() {
    demo::run("Settings", (1440.0, 900.0), setup, |app, cx| {
        library::themed(app, cx, |cx| view(app, cx))
    });
}

fn setup(app: &mut App) {
    let folder = std::env::temp_dir().join(format!("settings-window-{}", std::process::id()));
    t3_ui::register(app);
    t3_store::register(app);
    t3_prefs::register_in(app, &folder);
    if std::env::var_os("T3_URL").is_some() {
        t3_backend::register(app);
    } else {
        t3_store::fixtures::fill(app);
    }
    t3_sidebar_chrome::register(app);
    t3_sidebar_row::register(app);
    t3_settings_general::register(app);
    t3_settings_appearance::register(app);
    t3_settings_providers::register(app);
    t3_settings_tools::register(app);
    t3_settings_system::register(app);
    t3_settings_connections::register(app);
    t3_usage::register(app);
    let tx = &mut Tx::default();
    if let Ok(theme) = std::env::var("LOOK") {
        library::set_theme(app, tx, Some(theme.as_str()));
    }
    if std::env::var("MODE").as_deref() == Ok("light") {
        library::set_mode(app, tx, library::Mode::Light);
    }
    let page = std::env::var("PAGE").unwrap_or_else(|_| "general".into());
    let under = std::env::var_os("UNDER").is_some();
    let route = if page == "usage" { Route::Page("usage") } else { Route::Settings(page.leak()) };
    if std::env::var_os("REOPEN").is_some() {
        let again = route.clone();
        app.on::<ModalChanged>(move |app, _, to| {
            let (None, Some(handle)) = (&to.0, app.handle.clone()) else { return };
            show_after(handle, 1000, again.clone());
        });
    }
    let handle = app.handle.clone().expect("a running app");
    handle.update(move |app: &mut App, tx: &mut Tx| {
        if under {
            t3_ui::open(app, tx, "under");
        }
        show_after(app.handle.clone().expect("a running app"), if under { 1000 } else { 0 }, route);
    });
}

fn show_after(handle: AppHandle<App>, wait: u64, route: Route) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(wait));
        handle.update(move |app: &mut App, tx: &mut Tx| app.emit(tx, Navigate(route)));
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let under = Button::new("Under").key("under-button").build(app);
    let under = menu(app, "under", under, |menu| {
        (0..12).fold(menu, |menu, at| menu.item(MenuItem::new(format!("Behind {at}"))))
    });
    let page = col().w_full().h_full().padding(48.0).gap(12.0).fill(app.colors.canvas);
    let page = page.child(under).child(text("The page behind").color(app.colors.text));
    let modal = match app.modal {
        Some(Route::Settings(section)) => {
            let content = app.slot(&Slot::Settings(section), cx).unwrap_or_else(el);
            let content = t3_settings_general::frame(app, cx, section, content);
            t3_ui::page_modal(app, cx, "settings", "Settings", content)
        }
        Some(Route::Page(page)) => {
            let content = app.slot(&Slot::Page(page), cx).unwrap_or_else(el);
            t3_ui::page_modal(app, cx, page, "Usage", content)
        }
        _ => el(),
    };
    el().w_full().h_full().child(page).child(modal)
}
