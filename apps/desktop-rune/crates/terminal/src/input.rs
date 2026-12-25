//! The keyboard and input methods in a terminal.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;
use rune::{Ime, Key as Press, KeyEvent, KeyPlatform, Mods, Tx};
use t3_core::App;

use crate::keys::{Kind, Stroke, encode};
use crate::session::{self, Key};
use crate::state::Terminals;
use crate::{actions, find, writer};

/// Shortcuts the terminal keeps for itself, as other terminals on the platform do.
fn shortcut(app: &mut App, tx: &mut Tx, key: &Key, event: &KeyEvent, mac: bool) -> bool {
    let Mods { shift, cmd, alt, ctrl, logo } = event.mods;
    let own = if mac { cmd && !ctrl && !alt } else { ctrl && shift && !alt && !logo };
    match &event.key {
        Press::Command('c') if own => {
            actions::copy(app, tx, key);
        }
        Press::Command('v') if own => actions::paste(tx, key),
        Press::Command('a') if own => actions::select_all(app, key),
        Press::Command('f') if own => actions::find_in(app, tx, key),
        Press::Insert if ctrl && !shift && !alt => {
            return actions::copy(app, tx, key);
        }
        Press::Insert if shift && !ctrl && !alt => actions::paste(tx, key),
        _ => return false,
    }
    true
}

/// Moving through the history. A full screen program gets these keys itself.
fn scrolling(event: &KeyEvent) -> Option<Scroll> {
    if event.mods != (Mods { shift: true, ..Mods::NONE }) {
        return None;
    }
    Some(match event.key {
        Press::PageUp => Scroll::PageUp,
        Press::PageDown => Scroll::PageDown,
        Press::Home => Scroll::Top,
        Press::End => Scroll::Bottom,
        _ => return None,
    })
}

/// Editing keys a Mac or a text field has that shells know under other names.
fn editing(event: &KeyEvent, mac: bool, alt_screen: bool) -> Option<&'static str> {
    let Mods { shift, cmd, alt, ctrl, .. } = event.mods;
    if mac && cmd && !shift && !alt && !ctrl {
        return Some(match event.key {
            Press::Left => "\x01",
            Press::Right => "\x05",
            Press::Backspace => "\x15",
            Press::Command('k') => "\x0c",
            _ => return None,
        });
    }
    if alt && !shift && !ctrl && !cmd && !alt_screen {
        return Some(match event.key {
            Press::Left => "\x1bb",
            Press::Right => "\x1bf",
            _ => return None,
        });
    }
    None
}

fn typed(app: &mut App, key: &Key, data: &str) {
    if let Some(session) = session::get(app, key) {
        let mut engine = session.shared.engine.lock();
        engine.term.selection = None;
        engine.scroll(Scroll::Bottom);
    }
    writer::write(app, key, data, false);
}

pub fn key(app: &mut App, tx: &mut Tx, key: &Key, event: &KeyEvent) -> bool {
    let Some(session) = session::get(app, key) else { return false };
    let mac = tx.key_platform() == KeyPlatform::Mac;
    let mode = session.shared.engine.lock().mode();
    if shortcut(app, tx, key, event, mac) {
        return true;
    }
    let alt_screen = mode.contains(TermMode::ALT_SCREEN);
    if let Some(scroll) = scrolling(event).filter(|_| !alt_screen) {
        if let Some(session) = session::get(app, key) {
            session.shared.engine.lock().scroll(scroll);
        }
        return true;
    }
    let kind = if tx.key_repeat() { Kind::Repeat } else { Kind::Press };
    let stroke = Stroke { key: &event.key, mods: event.mods, base: tx.key_base(), kind, mac };
    let data = match editing(event, mac, alt_screen) {
        Some(data) => Some(data.to_owned()),
        None => encode(&stroke, mode),
    };
    let Some(data) = data else { return false };
    typed(app, key, &data);
    true
}

pub fn key_up(app: &mut App, tx: &mut Tx, key: &Key, event: &KeyEvent) -> bool {
    let Some(session) = session::get(app, key) else { return false };
    let mode = session.shared.engine.lock().mode();
    let mac = tx.key_platform() == KeyPlatform::Mac;
    let base = tx.key_base();
    let stroke = Stroke { key: &event.key, mods: event.mods, base, kind: Kind::Release, mac };
    let Some(data) = encode(&stroke, mode) else { return false };
    writer::write(app, key, &data, false);
    true
}

pub fn focus(app: &mut App, key: &Key, focused: bool) {
    if focused && session::get(app, key).is_none() {
        session::mount(app, key);
    }
    let Some(session) = session::get_mut(app, key) else { return };
    session.pane.focused = focused;
    session.pane.composing.clear();
    if focused {
        session.pane.rang = false;
    }
    if session.shared.engine.lock().mode().contains(TermMode::FOCUS_IN_OUT) {
        writer::write(app, key, if focused { "\x1b[I" } else { "\x1b[O" }, false);
    }
}

pub fn find_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    match &event.key {
        Press::Escape => find::close(app, tx),
        Press::Enter => find::step(app, event.mods.shift),
        Press::Up => find::step(app, true),
        Press::Down => find::step(app, false),
        _ => return false,
    }
    true
}

/// Text from an input method, for the terminal that has the keyboard.
pub fn on_ime(app: &mut App, ime: &Ime, _: &mut Tx) -> bool {
    let mut sessions = app.get_mut::<Terminals>().sessions.iter_mut();
    let Some((key, session)) = sessions.find(|(_, session)| session.pane.focused) else {
        return false;
    };
    match ime {
        Ime::Preedit(text, ..) => session.pane.composing.clone_from(text),
        Ime::Commit(text) => {
            session.pane.composing.clear();
            let key = key.clone();
            typed(app, &key, text);
        }
        _ => return false,
    }
    true
}
