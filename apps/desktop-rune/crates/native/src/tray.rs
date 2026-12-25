//! An icon in the menu bar with how many threads wait for the user, and a menu of those and the
//! ones at work.

use rune::{Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in, ui_state};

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
}

pub fn set(app: &mut App, on: bool) {
    ui_state::set(app, MENU_BAR_ICON, &on);
    show(app);
    crate::overview::refresh(app);
}

/// Adds or removes the icon, as the setting says.
pub fn show(app: &mut App) {
    if !MAC || !crate::menu_bar_icon(app) {
        *app.get_mut::<State>() = State::default();
        return;
    }
    if app.get::<State>().tray.is_some() || rune::is_headless() {
        return;
    }
    let Some(handle) = app.handle.clone() else { return };
    let Ok(icon) = TrayIcon::from_png(include_bytes!("../assets/menu-bar.png")) else { return };
    let icon = icon.template(true).point_size(20.0, 12.0);
    let spec = TraySpec::new("t3code", "", icon)
        .tooltip("T3 Code")
        .menu(menu(app, &Overview::default()))
        .menu_on_primary_click(true);
    let tray = Tray::new(spec, move |event| {
        if let TrayEvent::Menu(id) = event {
            handle.update(move |app: &mut App, tx: &mut Tx| pick(app, tx, &id));
        }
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
    items.push(TrayItem::action(NEW, t(app, "New thread", &[])));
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
