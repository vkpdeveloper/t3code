//! The application menu: in the menu bar on macOS, and elsewhere opened in the window with Alt.

use rune::{Cx, El, Key, KeyEvent, KeyFallback, Mods, Shortcut, Tx, el};
use t3_core::intent::{ModalChanged, Navigate};
use t3_core::{App, Command, Route, Slot};
use t3_prefs::keys::{self, KeybindingsChanged};
use t3_prefs::{LanguageChanged, t};
use t3_sidebar_chrome as chrome;
use t3_store::{ShellChanged, Store};
use t3_ui::{Menu, MenuItem, context_menu, is_open, open_menu_at};

use crate::{shortcut, updates, window};

const KEY: &str = "app-menu";
const MAC: bool = cfg!(target_os = "macos");

#[derive(Clone, Copy)]
enum Entry {
    Item(&'static str, &'static str, Command),
    /// One of the app's commands, by its id, with the keys the user has for it.
    Run(&'static str, &'static str),
    Line,
}
use Entry::{Item, Line, Run};

const THREADS: [Entry; 3] = [
    Run("New thread", "chat.new"),
    Run("New thread without a project", "chat.newWithoutProject"),
    Run("Add project", "project.add"),
];

const FILE: &[Entry] = &[
    THREADS[0],
    THREADS[1],
    THREADS[2],
    Line,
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
    Line,
    FIND,
];

const FIND: Entry = Run("Find in thread", "chat.find");

const PASTE_TEXT: Entry =
    Item("Paste as Text", "mod+shift+v", |_, tx| tx.send_key(command('v', true)));

const VIEW: &[Entry] = &[
    Run("Toggle main sidebar", "sidebar.toggle"),
    Run("Toggle right panel", "rightPanel.toggle"),
    Run("Toggle terminal drawer", "terminal.toggle"),
    Line,
    Run("Thread details", "threadPanel.toggle"),
    Run("Changes", "diff.toggle"),
    Run("Browser", "preview.toggle"),
    Line,
    Item("Actual Size", "mod+0", window::reset_zoom),
    Item("Zoom In", "mod+=", window::zoom_in),
    Item("Zoom Out", "mod+-", window::zoom_out),
    Line,
    Item("Toggle Full Screen", if MAC { "ctrl+mod+f" } else { "f11" }, |_, tx| {
        tx.toggle_full_screen()
    }),
];

const GO: &[Entry] = &[
    Run("Back", "navigation.back"),
    Run("Forward", "navigation.forward"),
    Line,
    Run("Previous thread", "thread.previous"),
    Run("Next thread", "thread.next"),
    Line,
    Run("Search", "commandPalette.toggle"),
    Run("Go to file", "filePicker.toggle"),
    Run("Search project contents", "projectSearch.toggle"),
    Line,
    Run("Usage", "usage.open"),
];

const THREAD: &[Entry] = &[
    Run("Pin thread", "thread.pin"),
    Run("Settle thread", "thread.settle"),
    Run("Regenerate title", "thread.regenerateTitle"),
    Run("Copy link", "thread.copyReference"),
    Line,
    Run("Stop generation", "thread.stop"),
];

const WINDOW: &[Entry] = &[Item("Minimize", "mod+m", |_, tx| tx.minimize())];

const HELP: &[Entry] = &[Item("Check for Updates...", "", updates::check_from_menu)];

const IN_WINDOW: [(&str, &[Entry]); 7] = [
    ("File", FILE),
    ("Edit", EDIT),
    ("View", VIEW),
    ("Go", GO),
    ("Thread", THREAD),
    ("Window", WINDOW),
    ("Help", HELP),
];

/// What macOS adds itself is left out. Rune knows the usual menus by their English names, and puts
/// its own items and these into one only when the names match.
const IN_MENU_BAR: [(Option<&str>, &[Entry]); 7] = [
    (None, &[Item("Settings...", "mod+,", settings)]),
    (Some("File"), &THREADS),
    (Some("Edit"), &[PASTE_TEXT, Line, FIND]),
    (Some("View"), VIEW),
    (Some("Go"), GO),
    (Some("Thread"), THREAD),
    (Some("Help"), HELP),
];

/// An entry as a menu shows it now.
#[derive(Clone, PartialEq)]
struct Shown {
    id: String,
    label: String,
    keys: Option<Shortcut>,
    enabled: bool,
}

/// What is in the macOS menu bar, once there is a window for it.
#[derive(Default)]
struct MenuBar(Option<Vec<Option<Shown>>>);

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

/// What a command is called now: pinning turns into unpinning.
fn label(app: &App, label: &'static str) -> &'static str {
    let Route::Thread(open) = &app.route else { return label };
    let Some(thread) = app.get::<Store>().thread(open) else { return label };
    match label {
        "Pin thread" if thread.is_pinned() => "Unpin thread",
        "Settle thread" if thread.is_settled() => "Un-settle thread",
        _ => label,
    }
}

/// Whether a command would do something now. Its own shortcut has finer rules about focus.
fn can_run(app: &App, command: &str) -> bool {
    let open = match &app.route {
        Route::Thread(open) => Some(open),
        _ => None,
    };
    // A new thread has no row until its first message.
    let thread = open.and_then(|open| app.get::<Store>().thread(open));
    match command {
        "navigation.back" => app.modal.is_some() || chrome::can_go_back(app),
        "navigation.forward" => app.modal.is_some() || chrome::can_go_forward(app),
        "terminal.toggle" | "rightPanel.toggle" | "threadPanel.toggle" | "diff.toggle"
        | "preview.toggle" | "chat.find" => open.is_some(),
        "filePicker.toggle" | "projectSearch.toggle" => {
            matches!(app.route, Route::Home | Route::Thread(_))
        }
        "thread.pin" | "thread.settle" | "thread.regenerateTitle" | "thread.copyReference" => {
            thread.is_some()
        }
        "thread.previous" | "thread.next" => app.get::<Store>().threads().next().is_some(),
        "thread.stop" => thread.is_some_and(|thread| thread.is_working()),
        _ => true,
    }
}

/// Menus have titles in English: "Go to File". Other languages keep their own capitals.
fn in_title_case(app: &App, source: &str) -> String {
    let words = t(app, source, &[]);
    if words != source {
        return words;
    }
    let word = |(at, word): (usize, &str)| match word.chars().next() {
        Some(first) if at == 0 || !matches!(word, "a" | "in" | "to") => {
            first.to_uppercase().chain(word.chars().skip(1)).collect()
        }
        _ => word.to_owned(),
    };
    words.split(' ').enumerate().map(word).collect::<Vec<String>>().join(" ")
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
        app.insert(MenuBar::default());
        app.on::<LanguageChanged>(|app, _, _| follow(app));
        app.on::<KeybindingsChanged>(|app, _, _| follow(app));
        app.on::<ShellChanged>(|app, _, _| follow(app));
        app.on::<Navigate>(|app, _, _| follow(app));
        app.on::<ModalChanged>(|app, _, _| follow(app));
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
        Run(words, id) => {
            let words = in_title_case(app, label(app, words));
            let item = MenuItem::new(words).disabled(!can_run(app, id));
            let item = item.on_select(move |app, tx| _ = keys::run(app, tx, id));
            menu.item(match keys::chord(app, id).and_then(|chord| keys::wire_text(&chord)) {
                Some(keys) => item.shortcut(keys),
                None => item,
            })
        }
    })
}

/// A menu shortcut the app itself turned down: ⌘K belongs to a terminal that has focus, and
/// nothing runs behind an open question. Left alone, the menu would run it after all.
pub fn keep_from_menu(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let turned_down = |entry: &Entry| match entry {
        Run(_, id) => keys::chord(app, id).is_some_and(|chord| chord.matches_tx(event, tx)),
        _ => false,
    };
    tx.key_fallback() == Some(KeyFallback::Menu)
        && IN_MENU_BAR.iter().any(|(_, entries)| entries.iter().any(turned_down))
}

/// Puts the menu in the macOS menu bar. Rune refuses it until the window is there.
pub(crate) fn install(app: &mut App) {
    if MAC {
        app.get_mut::<MenuBar>().0 = Some(Vec::new());
        follow(app);
    }
}

/// Builds the menu bar again when something in it reads or works differently now.
fn follow(app: &mut App) {
    let entries = IN_MENU_BAR.iter().flat_map(|(menu, entries)| {
        entries.iter().map(move |entry| (menu.unwrap_or("App"), entry))
    });
    let shown: Vec<Option<Shown>> = entries.map(|(menu, entry)| show(app, menu, entry)).collect();
    if app.get::<MenuBar>().0.as_ref().is_none_or(|before| *before == shown) {
        return;
    }
    let Some(handle) = app.handle.clone() else { return };
    let entries = IN_MENU_BAR
        .iter()
        .flat_map(|(menu, entries)| entries.iter().map(move |entry| (*menu, *entry)));
    let items = entries.zip(&shown).map(|((menu, entry), shown)| {
        let item = match (entry, shown.clone()) {
            (Item(.., run), Some(shown)) => item(shown, run),
            (Run(_, id), Some(shown)) => item(shown, move |app: &mut App, tx: &mut Tx| {
                // The menu bar stays when the window is closed.
                crate::raise(app);
                keys::run(app, tx, id);
            }),
            _ => rune::MenuItem::separator(),
        };
        match menu {
            Some(title) => item.menu(title),
            None => item,
        }
    });
    if let Err(error) = handle.set_menu(items.collect::<Vec<_>>()) {
        return eprintln!("The menu could not be installed: {error}");
    }
    app.get_mut::<MenuBar>().0 = Some(shown);
}

fn show(app: &App, menu: &str, entry: &Entry) -> Option<Shown> {
    Some(match *entry {
        Line => return None,
        Item(words, keys, _) => Shown {
            id: format!("{menu}:{words}"),
            label: t(app, words, &[]),
            keys: keys.parse().ok(),
            enabled: true,
        },
        Run(words, id) => Shown {
            id: format!("{menu}:{id}"),
            label: in_title_case(app, label(app, words)),
            keys: keys::chord(app, id).and_then(|chord| shortcut::native(&chord)),
            enabled: can_run(app, id),
        },
    })
}

fn item(
    shown: Shown,
    run: impl Fn(&mut App, &mut Tx) + Send + Sync + 'static,
) -> rune::MenuItem<App> {
    let item = rune::MenuItem::with_action(shown.label, run).id(shown.id).enabled(shown.enabled);
    match shown.keys {
        // The app's own shortcuts come first, as they do elsewhere.
        Some(keys) => item.key_equivalent(keys).keys_first(),
        None => item,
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
    fn home_offers_both_project_searches() {
        let app = App::default();
        assert!(can_run(&app, "filePicker.toggle"));
        assert!(can_run(&app, "projectSearch.toggle"));
    }

    #[test]
    fn menu_bar_actions_are_unique() {
        let mut actions = std::collections::HashSet::new();
        for (_, entries) in IN_MENU_BAR {
            for entry in entries {
                let name = match entry {
                    Item(label, ..) => label,
                    Run(_, id) => id,
                    Line => continue,
                };
                assert!(actions.insert(name), "{name} appears twice");
            }
        }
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
