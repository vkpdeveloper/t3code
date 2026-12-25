//! What the app does outside its window: opening at login, a shortcut from any app, the menu bar
//! and Spotlight.

use rune::{El, Key, KeyEvent, KeyPlatform, Tx, text};
use t3_core::intent::ModalChanged;
use t3_core::{App, Route};
use t3_native::Login;
use t3_prefs::types::KeyShortcut;
use t3_prefs::{keys, t};
use t3_ui::{Button, ButtonKind, ButtonSize, Toggle, font};

use super::drift::stored;
use crate::index;
use crate::rows::named;

const RECORDER: &str = "open-shortcut-record";

#[derive(Default)]
struct Recording(bool);

pub fn register(app: &mut App) {
    app.insert(Recording::default());
    keys::suspend(app, |app, tx| app.get::<Recording>().0 && tx.focus_within(RECORDER));
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        app.get_mut::<Recording>().0 = false;
        if *route == Some(Route::Settings("general")) {
            // It can change in the system's own settings.
            t3_native::look_at_login(app);
        }
    });
}

pub fn rows(app: &App) -> Vec<El> {
    let mut rows = Vec::new();
    rows.extend(open_at_login(app));
    rows.push(shortcut(app));
    if t3_native::MAC {
        let on = t3_native::menu_bar_icon(app);
        rows.push(switch(app, "menu-bar-icon", on, |app, on, _| {
            t3_native::set_menu_bar_icon(app, on);
        }));
        let on = t3_native::spotlight(app);
        rows.push(switch(app, "spotlight-threads", on, |app, on, _| {
            t3_native::set_spotlight(app, on);
        }));
    }
    rows
}

fn toggle(app: &App, id: &str, on: bool, change: fn(&mut App, bool, &mut Tx)) -> El {
    Toggle::new(format!("{id}-switch"), index::title(app, id), on)
        .hide_label()
        .on_change(move |app, on, tx| {
            change(app, on, tx);
            tx.animated();
        })
        .switch(app)
}

fn switch(app: &App, id: &str, on: bool, change: fn(&mut App, bool, &mut Tx)) -> El {
    named(app, id).control(toggle(app, id, on, change)).build(app)
}

fn open_at_login(app: &App) -> Option<El> {
    const ID: &str = "open-at-login";
    let now = t3_native::login(app);
    if now == Login::Unknown {
        return None;
    }
    if now != Login::Blocked {
        return Some(switch(app, ID, now == Login::On, set_login));
    }
    let row = named(app, ID).description(t(app, "Turned off in your system's settings.", &[]));
    if !t3_native::MAC {
        return Some(row.build(app));
    }
    let open = Button::new(t(app, "Open System Settings", &[]))
        .key("open-at-login-system")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|_, _| t3_native::open_system_settings());
    Some(row.control(open.build(app)).build(app))
}

fn set_login(app: &mut App, on: bool, tx: &mut Tx) {
    t3_native::set_login(app, tx, on);
}

fn record(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !app.get::<Recording>().0 || matches!(event.key, Key::Tab) {
        return false;
    }
    let mods = event.mods;
    if matches!(event.key, Key::Escape) {
        app.get_mut::<Recording>().0 = false;
    } else if (mods.cmd || mods.ctrl || mods.alt || mods.logo)
        && let Some(shortcut) = stored(event, tx)
    {
        // Shift alone would take a capital letter from every app.
        app.get_mut::<Recording>().0 = false;
        t3_native::set_shortcut(app, Some(shortcut));
    }
    tx.animated();
    true
}

fn shortcut(app: &App) -> El {
    let recording = app.get::<Recording>().0;
    let saved = t3_native::shortcut(app);
    let label = match saved.as_ref().and_then(KeyShortcut::chord) {
        _ if recording => t(app, "Press shortcut…", &[]),
        Some(chord) => chord.label_on(KeyPlatform::current()),
        None => t(app, "Choose shortcut", &[]),
    };
    let record = Button::new(label)
        .key(RECORDER)
        .kind(if recording { ButtonKind::Secondary } else { ButtonKind::Outline })
        .size(ButtonSize::Sm)
        .on_press(|app, tx| {
            let recording = &mut app.get_mut::<Recording>().0;
            *recording = !*recording;
            tx.focus(RECORDER, false);
            tx.animated();
        })
        .build(app)
        .on_key(record)
        .on_focus_lost(|app: &mut App, tx: &mut Tx| {
            app.get_mut::<Recording>().0 = false;
            tx.animated();
        });
    let mut control = rune::row().gap(8.0).items_center();
    if saved.is_some() && !recording {
        let off = Button::new(t(app, "Turn off", &[]))
            .key("open-shortcut-off")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Sm)
            .on_press(|app, tx| {
                t3_native::set_shortcut(app, None);
                tx.animated();
            });
        control = control.child(off.build(app));
    }
    let row = named(app, "open-shortcut").control(control.child(record));
    if recording {
        return row.description(t(app, "Press your shortcut. Esc cancels.", &[])).build(app);
    }
    match t3_native::shortcut_problem(app) {
        Some(problem) => {
            let c = &app.colors;
            row.status(text(problem).font(font::SMALL).color(c.error).wrap()).build(app)
        }
        None => row.build(app),
    }
}
