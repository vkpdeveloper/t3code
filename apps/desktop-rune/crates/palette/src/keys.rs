//! Keys while the palette is open. They come here before the field, which gets the rest.

use rune::{Key, KeyEvent, Tx};
use t3_core::App;

use crate::item::Row;
use crate::state::{FIELD, LIST, Page, back, close, palette, palette_mut, toggle};
use crate::{add_project, browse, clone, content, pages};

/// How far Page Up and Page Down go.
const PAGE: isize = 8;

/// For `app.on_key`. Every shortcut of the app passes through here.
pub fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    if !palette(app).open {
        return t3_prefs::keys::on_key(app, event, tx);
    }
    let in_field = tx.focused().is_some_and(|key| key.ends_with(FIELD));
    let command_held = event.mods.cmd;
    match event.key {
        Key::Up if !command_held => step(app, tx, -1),
        Key::Down if !command_held => step(app, tx, 1),
        Key::PageUp => step(app, tx, -PAGE),
        Key::PageDown => step(app, tx, PAGE),
        Key::Enter if tx.key_repeat() => true,
        Key::Enter if command_held => {
            submit(app, tx);
            true
        }
        Key::Enter if in_field => {
            enter(app, tx);
            true
        }
        // Held down it goes back one page, not through all of them and out.
        Key::Escape if tx.key_repeat() => true,
        Key::Escape => {
            back(app, tx);
            true
        }
        Key::Tab if !event.mods.shift && matches!(palette(app).page(), Page::Folder(..)) => {
            browse::complete(app, tx)
        }
        Key::Backspace if palette(app).typed().is_empty() && palette(app).has_parent() => {
            if !tx.key_repeat() {
                back(app, tx);
            }
            true
        }
        _ => shortcut(app, event, tx),
    }
}

fn step(app: &mut App, tx: &mut Tx, by: isize) -> bool {
    let state = palette_mut(app);
    state.step(by);
    let Some(at) = state.at else { return true };
    // The heading above the first row comes into view with it.
    if state.rows[..at].iter().any(Row::is_choice) {
        tx.scroll_into_view_in(LIST, state.rows[at].key());
    } else {
        tx.scroll_to_instant(LIST, 0.0, 0.0);
    }
    true
}

/// The few shortcuts that mean something in here. The rest wait until it is closed.
fn shortcut(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(command) = t3_prefs::keys::command_for(app, event, tx) else { return false };
    let page = match &*command {
        "commandPalette.toggle" => Page::Root,
        "theme.select" => Page::Themes,
        "filePicker.toggle" => Page::Files,
        "projectSearch.toggle" => Page::Content,
        "thread.pin" => return toggle_pin(app, tx),
        other => {
            let jump = pages::jump_of(other).filter(|_| *palette(app).page() == Page::NewThreadIn);
            let Some(jump) = jump else { return false };
            let items = palette(app).rows.iter().enumerate().filter(|(_, row)| row.is_choice());
            let Some(at) = items.map(|(at, _)| at).nth(jump) else { return true };
            choose(app, tx, at);
            return true;
        }
    };
    if !tx.key_repeat() {
        toggle(app, tx, page);
    }
    true
}

fn toggle_pin(app: &mut App, tx: &mut Tx) -> bool {
    let state = palette(app);
    let row = state.at.and_then(|at| state.rows.get(at));
    let Some(Row::Item(item)) = row else { return false };
    let Some(pin) = &item.pin else { return false };
    let run = pin.toggle.clone();
    run(app, tx);
    true
}

/// Enter: the highlighted row, or what is typed.
pub fn enter(app: &mut App, tx: &mut Tx) {
    match palette(app).at {
        Some(at) => choose(app, tx, at),
        None => submit(app, tx),
    }
}

/// Uses what is typed, on pages that take it.
pub fn submit(app: &mut App, tx: &mut Tx) {
    match palette(app).page().clone() {
        Page::Folder(..) => add_project::submit_folder(app, tx),
        Page::Repository(environment, source) => clone::look_up(app, tx, &environment, &source),
        Page::NewProject(_) => add_project::submit_new_project(app, tx),
        _ => {}
    }
}

pub fn choose(app: &mut App, tx: &mut Tx, at: usize) {
    if palette(app).working {
        return;
    }
    match palette(app).rows.get(at).cloned() {
        Some(Row::Item(item)) if item.disabled => {
            if let Some(button) = item.button {
                (button.run)(app, tx);
            }
        }
        Some(Row::Item(item)) => {
            if !item.stays {
                close(app, tx);
            }
            (item.run)(app, tx);
        }
        Some(Row::Line(line)) => {
            close(app, tx);
            content::open(app, tx, &line);
        }
        _ => {}
    }
}
