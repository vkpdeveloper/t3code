//! The app's places in the system around it: the Dock's menu, a menu bar icon, Spotlight, folders
//! opened with it, opening at login and a shortcut that works from any app.

mod dock;
mod folder;
mod hotkey;
mod login;
mod overview;
mod spotlight;
mod tray;

use rune::{PowerEvent, Tx};
use t3_core::App;
use t3_prefs::ui_state;

pub use folder::OpenFolder;
pub use hotkey::{problem as shortcut_problem, set as set_shortcut, shortcut};
pub use login::{Login, login, look as look_at_login, open_system_settings, set as set_login};
pub use spotlight::set as set_spotlight;
pub use tray::set as set_menu_bar_icon;

/// Whether the system has a menu bar icon and Spotlight.
pub const MAC: bool = cfg!(target_os = "macos");

const MENU_BAR_ICON: &str = "desktop.menuBarIcon";
const SPOTLIGHT: &str = "desktop.spotlight";

/// The system takes none of this before the app runs.
#[derive(Default)]
struct Started(bool);

pub fn register(app: &mut App) {
    app.insert(Started::default());
    folder::register(app);
    hotkey::register(app);
    login::register(app);
    overview::register(app);
    spotlight::register(app);
    tray::register(app);
}

pub fn configure(app: rune::App<App>) -> rune::App<App> {
    let handle = app.handle();
    #[cfg(any(windows, target_os = "linux"))]
    let app = app.on_close_request(tray::close);
    app.on_ready(move |_| {
        handle.update_if(|app: &mut App, _| {
            start(app);
            false
        });
    })
    .on_power(|app: &mut App, event, _| {
        if matches!(event, PowerEvent::DidWake { .. }) {
            t3_backend::wake(app);
        }
    })
    .on_open_files(folder::open)
    .on_spotlight_open(|app: &mut App, id, tx| spotlight::open(app, tx, &id))
}

/// Runs for each window that opens.
fn start(app: &mut App) {
    if std::mem::replace(&mut app.get_mut::<Started>().0, true) {
        return;
    }
    hotkey::listen(app);
    login::look(app);
    tray::show(app);
    overview::refresh(app);
}

/// Runs a link of this crate's own, such as "New thread" in the Dock's menu. False for others.
pub fn receive_link(app: &mut App, tx: &mut Tx, link: &str) -> bool {
    let ours = link == dock::NEW_THREAD;
    if ours {
        t3_prefs::keys::run(app, tx, "chat.new");
    }
    ours
}

pub fn menu_bar_icon(app: &App) -> bool {
    ui_state::get(app, MENU_BAR_ICON).unwrap_or(false)
}

pub fn spotlight(app: &App) -> bool {
    ui_state::get(app, SPOTLIGHT).unwrap_or(false)
}
