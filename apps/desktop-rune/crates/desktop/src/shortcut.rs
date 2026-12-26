//! A shortcut that works whichever app is in front.

use rune::{Shortcut, ShortcutError, ShortcutId, Tx};
use t3_core::{App, Command};
use t3_prefs::types::KeyShortcut;
use t3_prefs::{keys, t};

#[derive(Default)]
pub struct GlobalShortcut {
    registered: Option<ShortcutId>,
    /// Goes up with each change, so an answer for an older shortcut is dropped.
    turn: u64,
    problem: Option<String>,
}

type Find = fn(&mut App) -> &mut GlobalShortcut;

impl GlobalShortcut {
    /// Why it does not work, for the settings page.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// Listens for `keys` instead of the ones before, or for none. `find` is where the app keeps this
/// shortcut, and `id` names it to the system. The system takes shortcuts only once the app runs.
pub fn listen(
    app: &mut App,
    find: Find,
    id: &'static str,
    description: String,
    keys: Option<&KeyShortcut>,
    run: Command,
) {
    if rune::is_headless() {
        return;
    }
    let keys = keys.map(|keys| keys.chord().and_then(|chord| native(&chord)));
    let state = find(app);
    state.turn += 1;
    state.problem = None;
    let turn = state.turn;
    let old = state.registered.take();
    let Some(handle) = app.handle.clone() else { return };
    if let Some(old) = old {
        // It is gone already when the desktop took it back.
        let _ = handle.unregister_shortcut(old);
    }
    let Some(keys) = keys else { return };
    let Some(keys) = keys else {
        let problem = t(app, "This shortcut is not available on this system.", &[]);
        find(app).problem = Some(problem);
        return;
    };
    // Wayland asks the user first, which can take as long as they do.
    let _ = rune::task::spawn("global-shortcut", move || {
        let result = handle.register_shortcut_named(keys, id, description, run);
        handle.clone().update_if(move |app: &mut App, tx: &mut Tx| {
            registered(app, find, turn, result);
            tx.animated();
            true
        });
    });
}

fn registered(app: &mut App, find: Find, turn: u64, result: Result<ShortcutId, ShortcutError>) {
    if find(app).turn != turn {
        if let (Ok(id), Some(handle)) = (result, &app.handle) {
            let _ = handle.unregister_shortcut(id);
        }
        return;
    }
    let problem = match &result {
        Ok(_) => None,
        Err(ShortcutError::Conflict) => {
            Some("This shortcut is already used by the system or another app.")
        }
        Err(_) => Some("This shortcut is not available on this system."),
    };
    let problem = problem.map(|problem| t(app, problem, &[]));
    let state = find(app);
    state.registered = result.ok();
    state.problem = problem;
}

/// A chord as the system's menus and shortcuts take it.
pub(crate) fn native(chord: &rune::Chord) -> Option<Shortcut> {
    let written = keys::wire_text(chord)?;
    let (held, key) = match written.strip_suffix("++") {
        Some(held) => (held, "plus"),
        None => written.rsplit_once('+').unwrap_or(("", &written)),
    };
    let key = key.strip_prefix("arrow").unwrap_or(key);
    if held.is_empty() { key.parse().ok() } else { format!("{held}+{key}").parse().ok() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_shortcut_reaches_the_system_as_it_was_recorded() {
        let native = |keys: KeyShortcut| native(&keys.chord()?).map(|keys| keys.to_string());
        let key = |key: &str| KeyShortcut { key: key.into(), ..KeyShortcut::default() };
        let held = KeyShortcut { ctrl_key: true, alt_key: true, ..key(" ") };
        assert_eq!(native(held).as_deref(), Some("ctrl+alt+space"));
        let arrow = KeyShortcut { shift_key: true, meta_key: true, ..key("arrowup") };
        assert_eq!(native(arrow).as_deref(), Some("shift+super+up"));
        assert_eq!(native(key("f5")).as_deref(), Some("f5"));
        assert_eq!(native(key("")), None);
    }
}
