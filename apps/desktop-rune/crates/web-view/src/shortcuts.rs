//! Which keys go to the app while a page has focus.

use std::rc::Rc;

use rune::KeyPlatform;
use t3_core::App;
use t3_prefs::keys;

use crate::WantsKey;

/// The shortcuts that work while a page has focus. They only change what is on screen, since a
/// page can lead someone into pressing a key.
const SHORTCUTS: [&str; 13] = [
    "commandPalette.toggle",
    "filePicker.toggle",
    "projectSearch.toggle",
    "chat.find",
    "sidebar.toggle",
    "rightPanel.toggle",
    "rightPanel.toggleMaximized",
    "threadPanel.toggle",
    "terminal.toggle",
    "navigation.back",
    "navigation.forward",
    "thread.previous",
    "thread.next",
];

/// Hands the app its own shortcuts and leaves the page every other key.
pub fn app_shortcuts(app: &App) -> WantsKey {
    let bindings = keys::bindings(app);
    Rc::new(move |event| {
        if !event.mods.cmd && !event.mods.ctrl {
            return false;
        }
        let mut hit = bindings.iter().filter(|it| it.chord.matches_on(event, KeyPlatform::Mac));
        let allowed = |command: &str| {
            SHORTCUTS.contains(&command)
                || command.starts_with("preview.")
                || command.contains(".jump.")
        };
        hit.next().is_some_and(|first| allowed(&first.command))
            && hit.all(|it| allowed(&it.command))
    })
}
