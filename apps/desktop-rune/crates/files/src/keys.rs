//! The keyboard in the tree and in the search field above it.

use rune::{Key, KeyEvent, Tx};
use rune_kit::list_nav::{TypeAhead, type_select};
use t3_core::App;

use crate::actions;
use crate::load::search_changed;
use crate::path;
use crate::row::activate;
use crate::state::{Browser, Root, browser, browser_mut, set_open};
use crate::tree::{Path, Row, position};
use crate::view::{FIELD, SCROLLER, TREE};

pub fn in_tree(app: &mut App, event: &KeyEvent, tx: &mut Tx, root: &Root) -> bool {
    let Some(browser) = browser(app, root) else { return false };
    // The name field hears keys first and leaves some of them to us.
    if browser.naming.is_some() {
        return false;
    }
    if event.is_command('f') {
        tx.focus(FIELD, false);
        return true;
    }
    let mods = event.mods;
    if event.is_command('a') {
        let Some(browser) = browser_mut(app, root) else { return false };
        browser.selection.all(&browser.rows);
        return true;
    }
    if mods.alt || mods.ctrl && !mods.cmd {
        return false;
    }
    let cursor = browser.cursor_row().cloned();
    // A space in a name being typed to find belongs to that name.
    if event.key == Key::Text(" ".into())
        && !is_typing(browser)
        && let Some(row) = &cursor
        && actions::quick_look(app, tx, root, &row.path)
    {
        return true;
    }
    let page = browser.visible.len().saturating_sub(2).max(1) as isize;
    let end = browser.rows.len() as isize;
    match &event.key {
        Key::Up => step(app, tx, root, -1, mods.shift),
        Key::Down => step(app, tx, root, 1, mods.shift),
        Key::PageUp => step(app, tx, root, -page, mods.shift),
        Key::PageDown => step(app, tx, root, page, mods.shift),
        Key::Home => step(app, tx, root, -end, mods.shift),
        Key::End => step(app, tx, root, end, mods.shift),
        Key::Right => match cursor {
            Some(row) if row.is_folder() && !row.is_open() => {
                set_open(app, tx, root, &row.path, true);
            }
            Some(row) if row.is_open() => step(app, tx, root, 1, false),
            _ => {}
        },
        Key::Left => match cursor {
            Some(row) if row.is_open() => set_open(app, tx, root, &row.path, false),
            Some(row) => {
                let parent = path::parent(&row.key);
                let above = self::browser(app, root).and_then(|b| position(&b.rows, parent));
                if let Some(at) = above {
                    go(app, tx, root, at, false);
                }
            }
            None => {}
        },
        Key::Enter => {
            let Some(row) = cursor else { return false };
            activate(app, tx, root, &row.path);
        }
        Key::Escape => return escape(app, tx, root),
        Key::Function(2) => {
            let local = browser.local;
            match cursor {
                Some(row) if local => actions::start_rename(app, tx, root, &row),
                _ => return false,
            }
        }
        // Backspace is what a Mac keyboard calls delete, and there it takes Command.
        Key::Delete | Key::Backspace if event.key == Key::Delete || mods.cmd => {
            let paths = selected(app, root);
            if !browser_is_local(app, root) || paths.is_empty() {
                return false;
            }
            actions::delete(app, tx, root, paths);
        }
        Key::Text(typed) if !mods.cmd => return type_to_find(app, tx, root, typed),
        _ => return false,
    }
    true
}

fn browser_is_local(app: &App, root: &Root) -> bool {
    browser(app, root).is_some_and(|browser| browser.local)
}

/// What an action on the selection acts on.
pub fn selected(app: &App, root: &Root) -> Vec<Path> {
    let roots = browser(app, root).map(|browser| browser.selection.roots(&browser.rows));
    roots.unwrap_or_default().into_iter().map(|row| row.path.clone()).collect()
}

/// Moves the cursor by `count` rows, passing over what is not a file or folder.
fn step(app: &mut App, tx: &mut Tx, root: &Root, count: isize, extend: bool) {
    let Some(browser) = browser(app, root) else { return };
    let rows = &browser.rows;
    let last = rows.len() as isize - 1;
    let from = browser.selection.cursor().and_then(|cursor| position(rows, cursor));
    let to = match from {
        Some(at) => (at as isize + count).clamp(0, last.max(0)),
        None if count > 0 => 0,
        None => last,
    };
    let to = to.max(0) as usize;
    let is_entry = |at: &usize| rows.get(*at).is_some_and(Row::is_entry);
    let down = (to..rows.len()).find(is_entry);
    let up = (0..=to).rev().find(is_entry);
    let target = if count > 0 { down.or(up) } else { up.or(down) };
    if let Some(at) = target {
        go(app, tx, root, at, extend);
    }
}

fn go(app: &mut App, tx: &mut Tx, root: &Root, at: usize, extend: bool) {
    let Some(browser) = browser_mut(app, root) else { return };
    let Some(row) = browser.rows.get(at) else { return };
    tx.scroll_into_view_in(SCROLLER, row.key.to_string());
    let path = row.path.clone();
    if extend {
        browser.selection.extend(&browser.rows, path);
    } else {
        browser.selection.only(path);
    }
}

/// Each press undoes one thing: many selected, then the search. Then others may have it.
fn escape(app: &mut App, tx: &mut Tx, root: &Root) -> bool {
    let Some(browser) = browser_mut(app, root) else { return false };
    if browser.selection.len() > 1 {
        let cursor = browser.selection.cursor().cloned();
        browser.selection.clear();
        if let Some(cursor) = cursor {
            browser.selection.only(cursor);
        }
        return true;
    }
    if browser.search.edit.text.is_empty() {
        return false;
    }
    clear_search(app, tx, root);
    true
}

fn clear_search(app: &mut App, tx: &mut Tx, root: &Root) {
    if let Some(browser) = browser_mut(app, root) {
        browser.search.edit = Default::default();
        search_changed(app, tx, root);
    }
}

/// Seconds until a letter starts a new name, as the type-ahead has it.
const TYPE_PAUSE: f64 = 1.0;

fn now() -> f64 {
    t3_prefs::now_ms() as f64 / 1000.0
}

fn is_typing(browser: &Browser) -> bool {
    matches!(browser.type_ahead, TypeAhead::Typing { at, .. } if now() - at <= TYPE_PAUSE)
}

fn type_to_find(app: &mut App, tx: &mut Tx, root: &Root, typed: &str) -> bool {
    let Some(browser) = browser_mut(app, root) else { return false };
    let prefix = browser.type_ahead.step(typed, now());
    let rows = &browser.rows;
    let at = browser.selection.cursor().and_then(|cursor| position(rows, cursor));
    let name = |at: usize| if rows[at].is_entry() { rows[at].name() } else { "" };
    let found = type_select(&prefix, at, rows.len(), name);
    if let Some(found) = found {
        go(app, tx, root, found, false);
    }
    true
}

pub fn in_search(app: &mut App, event: &KeyEvent, tx: &mut Tx, root: &Root) -> bool {
    match event.key {
        Key::Escape => {
            let is_empty =
                browser(app, root).is_none_or(|browser| browser.search.edit.text.is_empty());
            if is_empty { tx.focus(TREE, false) } else { clear_search(app, tx, root) }
        }
        Key::Up | Key::Down => {
            step(app, tx, root, if event.key == Key::Down { 1 } else { -1 }, false);
            tx.focus(TREE, true);
        }
        _ => return false,
    }
    true
}

/// Return in the search field.
pub fn open_selected(app: &mut App, tx: &mut Tx, root: &Root) {
    let row = browser(app, root).and_then(|browser| browser.cursor_row());
    if let Some(path) = row.map(|row| row.path.clone()) {
        activate(app, tx, root, &path);
    }
}
