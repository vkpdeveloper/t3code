//! The application menu: in the menu bar on macOS, and elsewhere opened in the window with Alt.

use rune::{Cx, El, Key, KeyEvent, Mods, Tx, el};
use t3_core::intent::Navigate;
use t3_core::{App, Command, Route, Slot};
use t3_prefs::{LanguageChanged, t};
use t3_ui::{Menu, MenuItem, context_menu, is_open, open_menu_at};

use crate::{updates, window};

const KEY: &str = "app-menu";
const MAC: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy)]
enum Entry {
    Item(&'static str, &'static str, Command),
    Line,
}
use Entry::{Item, Line};

const FILE: &[Entry] = &[
    Item("Settings...", "mod+,", settings),
    Line,
    Item(if cfg!(windows) { "Exit" } else { "Quit" }, "mod+q", |_, tx| tx.request_quit()),
];

/// macOS adds the usual ones itself.
const EDIT: &[Entry] = &[
    Item("Undo", "mod+z", |_, tx| tx.send_key(command('z', false))),
    Item("Redo", "mod+shift+z", |_, tx| tx.send_key(command('z', true))),
    Line,
    Item("Cut", "mod+x", |_, tx| tx.send_key(command('x', false))),
    Item("Copy", "mod+c", |_, tx| tx.send_key(command('c', false))),
    // Not `request_paste`: that one is dropped when focus leaves the menu.
    Item("Paste", "mod+v", |_, tx| tx.send_key(command('v', false))),
    PASTE_TEXT,
    Item("Delete", "", |_, tx| {
        tx.send_key(KeyEvent { key: Key::Delete, mods: Mods::default() });
    }),
    Line,
    Item("Select All", "mod+a", |_, tx| tx.send_key(command('a', false))),
];

const PASTE_TEXT: Entry =
    Item("Paste as Text", "mod+shift+v", |_, tx| tx.send_key(command('v', true)));

const VIEW: &[Entry] = &[
    Item("Actual Size", "mod+0", window::reset_zoom),
    Item("Zoom In", "mod+=", window::zoom_in),
    Item("Zoom Out", "mod+-", window::zoom_out),
    Line,
    Item("Toggle Full Screen", if MAC { "ctrl+mod+f" } else { "f11" }, |_, tx| {
        tx.toggle_full_screen()
    }),
];

const WINDOW: &[Entry] = &[Item("Minimize", "mod+m", |_, tx| tx.minimize())];

const HELP: &[Entry] = &[Item("Check for Updates...", "", updates::check_from_menu)];

const IN_WINDOW: [(&str, &[Entry]); 5] =
    [("File", FILE), ("Edit", EDIT), ("View", VIEW), ("Window", WINDOW), ("Help", HELP)];

fn command(key: char, shift: bool) -> KeyEvent {
    KeyEvent {
        key: Key::Command(key),
        mods: Mods { cmd: true, ctrl: !MAC, shift, ..Mods::default() },
    }
}

fn settings(app: &mut App, tx: &mut Tx) {
    crate::raise(app);
    app.emit(tx, Navigate(Route::Settings("general")));
}

/// Alt pressed and let go with nothing in between.
#[derive(Clone, Copy, Default, PartialEq)]
enum AltTap {
    #[default]
    Up,
    Alone,
    /// Part of a shortcut, until every modifier is let go.
    Spent,
}

impl AltTap {
    fn modifiers(&mut self, mods: Mods) -> bool {
        let others = mods.shift || mods.cmd || mods.ctrl || mods.logo;
        let next = match *self {
            _ if !mods.alt && !others => Self::Up,
            Self::Spent => Self::Spent,
            _ if others => Self::Spent,
            _ => Self::Alone,
        };
        std::mem::replace(self, next) == Self::Alone && next == Self::Up
    }

    fn spend(&mut self) {
        if *self == Self::Alone {
            *self = Self::Spent;
        }
    }
}

pub(crate) fn register(app: &mut App) {
    app.insert(AltTap::default());
    if MAC {
        app.on::<LanguageChanged>(|app, _, _| install(app));
    } else {
        app.fill(Slot::Overlay("app-menu"), overlay);
    }
}

/// Anything that shows the Alt press was part of something else.
pub(crate) fn disarm(app: &mut App) {
    app.get_mut::<AltTap>().spend();
}

pub(crate) fn on_modifiers(app: &mut App, mods: Mods, tx: &mut Tx) {
    if app.get_mut::<AltTap>().modifiers(mods) && !MAC && !is_open(app, KEY) {
        open_menu_at(app, tx, KEY, [0.0, window::TITLEBAR]);
    }
}

/// The menu's own shortcuts, after everything else had its chance at the key.
pub(crate) fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if MAC {
        // The menu bar answers its own keys, which are Command with an unshifted `=`.
        let zoom = event.is_command('+') && !event.mods.alt && !event.mods.ctrl;
        if zoom {
            window::zoom_in(app, tx);
        }
        return zoom;
    }
    let run: Command = if event.key == Key::Function(11) {
        |_, tx| tx.toggle_full_screen()
    } else if event.mods.alt || !event.mods.cmd {
        return false;
    } else if event.is_command('=') || event.is_command('+') {
        window::zoom_in
    } else if event.is_command('-') {
        window::zoom_out
    } else if event.is_command('0') {
        window::reset_zoom
    } else if event.is_command(',') {
        settings
    } else {
        return false;
    };
    run(app, tx);
    true
}

fn overlay(app: &App, _: &mut Cx<App>) -> El {
    let area = el().absolute(0.0, 0.0).size(0.0, 0.0);
    context_menu(app, KEY, area, |menu| {
        IN_WINDOW.iter().fold(menu, |menu, (title, entries)| {
            let top = MenuItem::new(t(app, title, &[]));
            menu.item(top.submenu(|inner| fill(app, inner, entries)))
        })
    })
}

fn fill(app: &App, menu: Menu, entries: &[Entry]) -> Menu {
    entries.iter().fold(menu, |menu, entry| match *entry {
        Line => menu.separator(),
        Item(label, keys, run) => {
            let item = MenuItem::new(t(app, label, &[])).on_select(run);
            menu.item(if keys.is_empty() { item } else { item.shortcut(keys) })
        }
    })
}

/// Puts the menu in the macOS menu bar. Rune refuses it until the window is there.
pub(crate) fn install(app: &App) {
    let Some(handle) = app.handle.clone().filter(|_| MAC) else { return };
    let updates = Item("Check for Updates...", "", updates::check_from_menu);
    let groups: [(Option<&str>, &[Entry]); 4] = [
        (None, &[updates, Item("Settings...", "mod+,", settings)]),
        (Some("Edit"), &[PASTE_TEXT]),
        (Some("View"), VIEW),
        (Some("Help"), HELP),
    ];
    let mut items = Vec::new();
    for (menu, entries) in groups {
        for entry in entries {
            let item = match *entry {
                Line => rune::MenuItem::separator(),
                Item(label, keys, run) => {
                    let id = format!("{}:{label}", menu.unwrap_or("App"));
                    let item = rune::MenuItem::new(t(app, label, &[]), run).id(id);
                    // The app's own shortcuts come first, as they do elsewhere.
                    match keys.parse() {
                        Ok(keys) => item.key_equivalent(keys).keys_first(),
                        Err(_) => item,
                    }
                }
            };
            items.push(match menu {
                Some(title) => item.menu(t(app, title, &[])),
                None => item,
            });
        }
    }
    if let Err(error) = handle.set_menu(items) {
        eprintln!("The menu could not be installed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lone_alt_opens_the_menu() {
        let alt = Mods { alt: true, ..Mods::default() };
        let none = Mods::default();
        let mut tap = AltTap::default();
        assert!(!tap.modifiers(alt));
        assert!(tap.modifiers(none));
        assert!(!tap.modifiers(none));

        tap.modifiers(alt);
        tap.modifiers(Mods { shift: true, ..alt });
        assert!(!tap.modifiers(none));

        tap.modifiers(Mods { ctrl: true, ..alt });
        tap.modifiers(alt);
        assert!(!tap.modifiers(none), "Ctrl let go before Alt");

        tap.modifiers(alt);
        tap.spend();
        assert!(!tap.modifiers(none));
    }

    #[test]
    fn every_shortcut_in_the_menu_is_a_real_one() {
        for (_, entries) in IN_WINDOW {
            for entry in entries {
                if let Item(label, keys, _) = entry
                    && !keys.is_empty()
                {
                    assert!(keys.parse::<rune::Shortcut>().is_ok(), "{label}: {keys}");
                }
            }
        }
    }
}
