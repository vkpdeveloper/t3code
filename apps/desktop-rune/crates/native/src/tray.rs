//! The system tray on Windows and Linux, and the thread menu in the Mac menu bar.

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use t3_core::{App, ThreadRef};
use t3_prefs::{LanguageChanged, client, t, t_in, ui_state};

use crate::overview::{Overview, Row};
use crate::{MAC, MENU_BAR_ICON};

const MOST: usize = 10;
const NEW: &str = "new";
const OPEN: &str = "open";
const QUIT: &str = "quit";
const THREAD: &str = "thread:";

#[derive(Default)]
struct State {
    tray: Option<Tray>,
    shown: Vec<TrayItem>,
    waiting: usize,
}

pub fn register(app: &mut App) {
    app.insert(State::default());
    if cfg!(any(windows, target_os = "linux")) {
        app.on::<client::ClientSettingsChanged>(|app, _, change| {
            if change.before.keep_running_in_tray != client::settings(app).keep_running_in_tray {
                show(app);
            }
        });
        app.on::<LanguageChanged>(|app, _, _| update(app, Overview::default()));
    }
}

pub fn set(app: &mut App, on: bool) {
    ui_state::set(app, MENU_BAR_ICON, &on);
    show(app);
    crate::overview::refresh(app);
}

#[cfg(any(windows, target_os = "linux"))]
pub fn close(app: &mut App, tx: &mut Tx) -> rune::CloseResponse {
    // On Linux the icon can exist without a desktop panel to display it.
    let shown = app.get::<State>().tray.as_ref().and_then(Tray::host_shown);
    if shown == Some(true)
        && let Some(handle) = &app.handle
    {
        handle.hide();
        t3_desktop::closed(app, tx);
        return rune::CloseResponse::Defer;
    }
    rune::CloseResponse::Close
}

fn restore_hidden(app: &App) {
    if let Some(handle) = &app.handle
        && !handle.is_visible()
    {
        handle.open();
    }
}

/// Adds or removes the icon, as the setting says.
pub fn show(app: &mut App) {
    let enabled = if MAC {
        crate::menu_bar_icon(app)
    } else {
        cfg!(any(windows, target_os = "linux")) && client::settings(app).keep_running_in_tray
    };
    if !enabled {
        if !MAC && app.get::<State>().tray.is_some() {
            restore_hidden(app);
        }
        *app.get_mut::<State>() = State::default();
        return;
    }
    if app.get::<State>().tray.is_some() || rune::is_headless() {
        return;
    }
    let Some(handle) = app.handle.clone() else { return };
    let png: &[u8] = if MAC {
        include_bytes!("../assets/menu-bar.png")
    } else {
        include_bytes!("../../../../../assets/prod/t3-black-web-favicon-32x32.png")
    };
    let Ok(icon) = TrayIcon::from_png(png) else { return };
    let icon = if MAC { icon.template(true).point_size(20.0, 12.0) } else { icon };
    let spec = TraySpec::new("t3code", if MAC { "" } else { "T3 Code" }, icon)
        .tooltip("T3 Code")
        .menu(menu(app, &Overview::default()))
        .menu_on_primary_click(MAC);
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Menu(id) => handle.update(move |app, tx| pick(app, tx, &id)),
        TrayEvent::Activate { token: Some(token) } => handle.activate(token),
        TrayEvent::Activate { token: None } => handle.open(),
        TrayEvent::HostChanged(false) => handle.update(|app, _| restore_hidden(app)),
        _ => {}
    });
    app.get_mut::<State>().tray = tray.ok();
}

pub fn update(app: &mut App, overview: Overview) {
    let menu = menu(app, &overview);
    let state = app.get_mut::<State>();
    let Some(tray) = &state.tray else { return };
    let count = overview.waiting.len();
    if state.waiting != count {
        tray.set_title(if count == 0 { String::new() } else { count.to_string() });
        state.waiting = count;
    }
    if state.shown != menu {
        tray.set_menu(menu.clone());
        state.shown = menu;
    }
}

fn menu(app: &App, overview: &Overview) -> Vec<TrayItem> {
    let status = |status| t_in(app, "thread status", status, &[]);
    let waiting = t_in(app, "thread status, waiting on the user", "Needs you", &[]);
    let mut items = Vec::new();
    for (title, rows) in [(waiting, &overview.waiting), (status("Working"), &overview.working)] {
        if rows.is_empty() {
            continue;
        }
        let item = |row: &Row| {
            let id = format!("{THREAD}{}/{}", row.thread.environment, row.thread.thread);
            TrayItem::action(id, row.title.clone())
        };
        items.push(TrayItem::action("", title).enabled(false));
        items.extend(rows.iter().take(MOST).map(item));
        items.push(TrayItem::Separator);
    }
    if MAC {
        items.push(TrayItem::action(NEW, t(app, "New thread", &[])));
    }
    items.push(TrayItem::action(OPEN, t(app, "Open T3 Code", &[])));
    items.push(TrayItem::Separator);
    items.push(TrayItem::action(QUIT, t(app, "Quit T3 Code", &[])));
    items
}

fn pick(app: &mut App, tx: &mut Tx, id: &str) {
    match id {
        QUIT => tx.request_quit(),
        OPEN => t3_desktop::raise(app),
        NEW => {
            t3_desktop::raise(app);
            t3_prefs::keys::run(app, tx, "chat.new");
        }
        _ => {
            let place = id.strip_prefix(THREAD).and_then(|place| place.split_once('/'));
            if let Some((environment, thread)) = place {
                let thread = ThreadRef { environment: environment.into(), thread: thread.into() };
                t3_desktop::show_thread(app, tx, thread);
            }
        }
    }
}
