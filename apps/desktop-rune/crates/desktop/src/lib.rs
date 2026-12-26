//! What surrounds the window: its frame and place, the application menu, quitting, links,
//! notifications, updates and window snapshots.

mod crash;
mod links;
mod menu;
mod notify;
mod quit;
mod shortcut;
mod snapshot;
mod sound;
mod updates;
mod window;
#[cfg(target_os = "linux")]
mod xauth;

use rune::{Key, KeyEvent, Mods, SharedWindowSpec, Tx};
use t3_core::App;

pub use links::{AppLink, link_prompt, show_thread, take_pairing_link};
pub use menu::keep_from_menu;
pub use shortcut::{GlobalShortcut, listen as listen_everywhere};
pub use snapshot::{capture_window, set_snapshot_target, snapshot_available, snapshot_problem};
pub use sound::{Sound, play as play_sound};
pub use updates::{
    Track, UpdateChanged, UpdateStatus, Updates, check as check_for_updates,
    download as download_update, install as install_update, set_track, track_blocked, updates,
};
pub use window::{reset_zoom, zoom_in, zoom_out};

type OnKey = fn(&mut App, &KeyEvent, &mut Tx) -> bool;

/// The key handler that was there before this crate put its own in front.
struct Keys(Option<OnKey>);

pub fn register(app: &mut App) {
    window::register(app);
    links::register(app);
    sound::register(app);
    notify::register(app);
    snapshot::register(app);
    updates::register(app);
    menu::register(app);
    quit::register(app);
    let previous = app.on_key.replace(on_key);
    app.insert(Keys(previous));
}

/// Window-level wiring that has to happen before the app starts. A second copy of the app ends
/// here, after handing its links to the first.
pub fn configure(app: rune::App<App>) -> rune::App<App> {
    // Before anything here starts a thread.
    #[cfg(target_os = "linux")]
    xauth::prepare();
    #[cfg(target_os = "macos")]
    updates::before_launch();
    let app = links::configure(app);
    #[cfg(target_os = "macos")]
    updates::mark_started();
    let app = crash::configure(app);
    let app = window::configure(app);
    let app = notify::configure(app);
    // On a Mac closing the window is not quitting: agents go on, and the Dock brings it back.
    let app = if cfg!(target_os = "macos") { app.keep_running() } else { app };
    app.standard_menus()
        .on_key_up_capture(quit::on_key_up)
        .on_modifiers(on_modifiers)
        .on_quit_key(quit::on_quit_key)
        .on_focus(on_focus)
        .on_reopen(|app: &mut App, _, _| {
            raise(app);
            true
        })
        .on_close(|app: &mut App, _| {
            // A closed window need not say that it lost the focus.
            app.get_mut::<window::Window>().focused = false;
            window::flush(app);
            t3_prefs::flush(app);
        })
        .on_quit(|app: &mut App, _| {
            notify::forget_all(app);
            window::flush(app);
            t3_prefs::flush(app);
        })
        .on_quit_cleanup(t3_backend::QUIT_LIMIT, t3_backend::quit)
}

/// Brings the window in front of other apps, also when it was closed or minimized.
pub fn raise(app: &App) {
    if let Some(window) = &app.handle {
        window.open();
    }
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !matches!(event.key, Key::Modifier { .. }) {
        menu::disarm(app);
    }
    quit::on_key(app, event, tx)
        || app.get::<Keys>().0.is_some_and(|next| next(app, event, tx))
        || menu::on_key(app, event, tx)
}

fn on_modifiers(app: &mut App, mods: Mods, tx: &mut Tx) {
    quit::on_modifiers(app, mods, tx);
    menu::on_modifiers(app, mods, tx);
}

/// The frame, keys and focus of the main window, for another window of the app.
pub fn configure_window(spec: SharedWindowSpec<App>) -> SharedWindowSpec<App> {
    spec.titlebar(window::titlebar(1.0))
        .on_key_capture(on_key)
        .on_key_up_capture(quit::on_key_up)
        .on_mods(on_modifiers)
        .on_focus(on_focus)
}

fn on_focus(app: &mut App, focused: bool, tx: &mut Tx) {
    // Going from one window to another can report the new focus before the lost one.
    if !focused && !app.is_front() {
        return;
    }
    app.get_mut::<window::Window>().focused = focused;
    if focused {
        app.set_front();
        notify::window_focused(app);
        t3_backend::wake(app);
    } else {
        menu::disarm(app);
        quit::cancel(app, tx);
    }
}
