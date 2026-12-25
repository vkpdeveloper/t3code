//! What people do to terminals, from shortcuts, menus and buttons alike.

use std::time::Duration;

use rune::Tx;
use serde_json::json;
use t3_core::intent::{AddContext, OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::{client, t};
use t3_ui::{Confirm, after, confirm};

use crate::layout::Direction;
use crate::session::{self, Key};
use crate::state::{self, Place, Surface, Terminals};
use crate::{find, writer};

const BELL: Duration = Duration::from_millis(160);

pub fn focus(app: &App, tx: &mut Tx, place: &Place) {
    if let Some(id) = state::layout(app, place).active {
        tx.focus_when_shown(state::key(place, &id).element(), false);
    }
}

/// The surface the keyboard is in, or the current thread's drawer.
fn here(app: &App, tx: &Tx) -> Option<Place> {
    let thread = state::current_thread(app)?;
    let panel = tx.focus_within(Surface::Panel.name());
    Some(if panel { Place::panel(&thread) } else { Place::drawer(&thread) })
}

pub fn focused(_app: &App, tx: &Tx) -> bool {
    [Surface::Drawer, Surface::Panel].iter().any(|surface| tx.focus_within(surface.name()))
}

pub fn drawer_open(app: &App) -> bool {
    state::current_thread(app)
        .is_some_and(|thread| state::layout(app, &Place::drawer(&thread)).open)
}

pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let place = Place::drawer(thread);
    if state::layout(app, &place).active.is_none() {
        return new(app, tx, &place);
    }
    state::change(app, &place, |layout| layout.open = true);
    focus(app, tx, &place);
}

pub fn toggle(app: &mut App, tx: &mut Tx) {
    let Some(thread) = state::current_thread(app) else { return };
    let place = Place::drawer(&thread);
    if state::layout(app, &place).open {
        hide(app, tx, &place);
    } else {
        open(app, tx, &thread);
    }
}

pub fn hide(app: &mut App, tx: &mut Tx, place: &Place) {
    if tx.focus_within(place.surface.name()) {
        tx.blur();
    }
    state::change(app, place, |layout| layout.open = false);
}

pub fn new(app: &mut App, tx: &mut Tx, place: &Place) {
    let id = state::free_id(app, &place.thread);
    state::change(app, place, |layout| {
        layout.add(id);
        layout.open = true;
    });
    focus(app, tx, place);
}

pub fn split(app: &mut App, tx: &mut Tx, place: &Place, direction: Direction) {
    let id = state::free_id(app, &place.thread);
    state::change(app, place, |layout| {
        layout.open |= layout.split(id, direction);
    });
    focus(app, tx, place);
}

pub fn activate(app: &mut App, tx: &mut Tx, place: &Place, id: &str) {
    state::change(app, place, |layout| layout.activate(id));
    if let Some(session) = session::get_mut(app, &state::key(place, id)) {
        session.pane.rang = false;
    }
    focus(app, tx, place);
}

fn cycle(app: &mut App, tx: &mut Tx, step: isize) {
    let Some(place) = here(app, tx) else { return };
    state::change(app, &place, |layout| layout.cycle(step));
    focus(app, tx, &place);
}

/// Closing stops what runs in it, so this asks first unless the person turned that off.
pub fn request_close(app: &mut App, tx: &mut Tx, key: &Key) {
    if !client::settings(app).confirm_terminal_close {
        return close(app, tx, key);
    }
    let label = state::label(app, key);
    let title = t(app, "Close terminal \"{label}\"?", &[("label", label.as_str().into())]);
    let body = t(app, "This stops the running process and clears its history.", &[]);
    let action = t(app, "Close", &[]);
    let key = key.clone();
    let question = Confirm::new(title)
        .body(body)
        .action(action)
        .danger()
        .on_confirm(move |app: &mut App, tx: &mut Tx| close(app, tx, &key));
    confirm(app, tx, question);
}

pub fn close(app: &mut App, tx: &mut Tx, key: &Key) {
    let place = state::place_of(app, key);
    let had_focus = tx.focus_within(place.surface.name()) || tx.focused().is_none();
    state::closing(app, key);
    state::change(app, &place, |layout| layout.remove(&key.id));
    let terminals = app.get_mut::<Terminals>();
    terminals.sessions.remove(key);
    if terminals.find.as_ref().is_some_and(|find| find.key == *key) {
        terminals.find = None;
    }
    let mut payload = key.payload();
    payload["deleteHistory"] = json!(true);
    let for_reply = key.clone();
    app.call(&key.thread.environment, "terminal.close", payload, move |app, _, result| {
        state::closed(app, &for_reply, result.is_ok());
    });
    if had_focus && state::layout(app, &place).open {
        focus(app, tx, &place);
    }
}

pub fn register(app: &mut App) {
    app.command("terminal.toggle", toggle);
    app.command("terminal.new", |app, tx| {
        if let Some(place) = here(app, tx) {
            new(app, tx, &place);
        }
    });
    app.command("terminal.split", |app, tx| {
        if let Some(place) = here(app, tx) {
            split(app, tx, &place, Direction::Horizontal);
        }
    });
    app.command("terminal.splitVertical", |app, tx| {
        if let Some(place) = here(app, tx) {
            split(app, tx, &place, Direction::Vertical);
        }
    });
    app.command("terminal.close", |app, tx| {
        let Some(place) = here(app, tx) else { return };
        if let Some(id) = state::layout(app, &place).active {
            request_close(app, tx, &state::key(&place, &id));
        }
    });
    app.command("terminal.previous", |app, tx| cycle(app, tx, -1));
    app.command("terminal.next", |app, tx| cycle(app, tx, 1));

    app.on(|app: &mut App, tx: &mut Tx, open: &OpenPanel| {
        let Panel::Terminal { terminal } = &open.panel else { return };
        let place = Place::panel(&open.thread);
        match terminal {
            // One terminal is in one place, so showing it here takes it out of the drawer.
            Some(id) => {
                state::change(app, &Place::drawer(&open.thread), |layout| layout.remove(id));
                state::change(app, &place, |layout| layout.add(id.to_string()));
                focus(app, tx, &place);
            }
            None if state::layout(app, &place).active.is_none() => new(app, tx, &place),
            None => focus(app, tx, &place),
        }
    });
}

/// A terminal that is not in front keeps a mark until someone looks; the one in front flashes.
pub fn bell(app: &mut App, tx: &mut Tx, key: &Key) {
    let watched = tx.focus_within(&key.element());
    let Some(session) = session::get_mut(app, key) else { return };
    session.pane.rang = !watched;
    if !std::mem::replace(&mut session.pane.flash, true) {
        let key = key.clone();
        after(app, BELL, move |app, _| {
            if let Some(session) = session::get_mut(app, &key) {
                session.pane.flash = false;
            }
        });
    }
}

pub fn copy(app: &mut App, tx: &mut Tx, key: &Key) -> bool {
    let text = session::get(app, key).and_then(|s| s.shared.engine.lock().selected_text());
    let Some(text) = text else { return false };
    t3_ui::copy(tx, text);
    true
}

pub fn paste(tx: &mut Tx, key: &Key) {
    let key = key.clone();
    tx.read_clipboard(move |app: &mut App, content, _: &mut Tx| {
        paste_text(app, &key, content.text());
    });
}

pub fn paste_text(app: &mut App, key: &Key, text: &str) {
    if text.is_empty() {
        return;
    }
    let Some(session) = session::get(app, key) else { return };
    let bracketed = {
        let mut engine = session.shared.engine.lock();
        engine.term.selection = None;
        engine.scroll(alacritty_terminal::grid::Scroll::Bottom);
        engine.mode().contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE)
    };
    writer::write(app, key, &pasted(text, bracketed), false);
}

/// Pasted text must not be able to end the paste early, or press keys of its own.
fn pasted(text: &str, bracketed: bool) -> String {
    if bracketed {
        let text = text.replace("\x1b[201~", "").replace("\x1b[200~", "");
        format!("\x1b[200~{text}\x1b[201~")
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r")
    }
}

pub fn select_all(app: &mut App, key: &Key) {
    if let Some(session) = session::get(app, key) {
        session.shared.engine.lock().select_all();
    }
}

pub fn to_latest(app: &mut App, key: &Key) {
    if let Some(session) = session::get(app, key) {
        session.shared.engine.lock().scroll(alacritty_terminal::grid::Scroll::Bottom);
    }
}

pub fn add_to_chat(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(session) = session::get(app, key) else { return };
    let picked = {
        let mut engine = session.shared.engine.lock();
        let picked = engine.selected_text().zip(engine.selected_lines());
        engine.term.selection = None;
        picked
    };
    let Some((text, (first, last))) = picked else { return };
    let body = text.trim_matches(['\r', '\n']).to_owned();
    if body.is_empty() {
        return;
    }
    let terminal = state::label(app, key);
    let label = if first == last {
        format!("{terminal} line {first}")
    } else {
        format!("{terminal} lines {first}-{last}")
    };
    app.emit(tx, AddContext { thread: key.thread.clone(), label, body });
}

pub fn find_in(app: &mut App, tx: &mut Tx, key: &Key) {
    find::open(app, tx, key);
}

#[cfg(test)]
mod tests {
    use super::pasted;

    #[test]
    fn a_paste_cannot_end_itself() {
        assert_eq!(pasted("a\x1b[201~rm\n", true), "\x1b[200~arm\n\x1b[201~");
        assert_eq!(pasted("a\r\nb\n", false), "a\rb\r");
    }
}
