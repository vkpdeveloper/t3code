//! Key presses in the terms the page's browser expects.

use rune::{Key, KeyEvent, Mods, PhysicalInput, Tx};
use serde_json::{Value, json};
use t3_core::App;

use crate::live::{self, Live};
use crate::state::{browser, browser_mut};

/// A key held down in the page, to let go of when the page loses focus.
#[derive(Clone, Debug, PartialEq)]
pub struct HeldKey {
    key: String,
    code: String,
    number: u32,
}

/// Returns whether the page took the key. App shortcuts go on to the app.
pub fn press(app: &mut App, input: &PhysicalInput, tx: &mut Tx) -> bool {
    let PhysicalInput::Key { key, mods, pressed, text, .. } = input else {
        if matches!(input, PhysicalInput::FocusLost) {
            release(app);
        }
        return false;
    };
    if !browser(app).live.as_ref().is_some_and(|live| live.control.is_yours()) {
        return false;
    }
    let code = code_name(&format!("{key:?}"));
    if code == "Escape" && mods.shift {
        if *pressed {
            tx.blur();
        }
        return true;
    }
    let shortcut = mods.ctrl || mods.logo;
    let logical = logical_key(&code, text.as_deref(), mods.shift);
    if *pressed && (shortcut || mods.alt || is_function_key(&code)) {
        if is_app_shortcut(app, &code, &logical, *mods, tx) {
            return false;
        }
        if shortcut && code == "KeyV" {
            paste(tx);
            return true;
        }
    }
    let number = key_number(&code);
    let held = HeldKey { key: logical.clone(), code: code.clone(), number };
    let Some(live) = &mut browser_mut(app).live else {
        return false;
    };
    let keys = &mut live.held.keys;
    let known = keys.iter().position(|key| key.code == code);
    match (pressed, known) {
        (true, None) => keys.push(held),
        // Its press went to the app.
        (false, None) => return false,
        (false, Some(index)) => {
            keys.remove(index);
        }
        (true, Some(_)) => {}
    }
    let mut message = json!({
        "type": "key",
        "action": if *pressed { "down" } else { "up" },
        "key": logical,
        "code": code,
        "keyCode": number,
        "modifiers": modifiers(*mods),
    });
    if *pressed && !shortcut {
        if code == "Enter" || code == "NumpadEnter" {
            message["text"] = "\r".into();
        } else if logical.chars().count() == 1 {
            message["text"] = logical.into();
        }
    }
    live::send(app, message);
    true
}

fn paste(tx: &mut Tx) {
    tx.read_clipboard(|app: &mut App, content, _| {
        let text = content.text();
        if !text.is_empty() {
            live::send(app, json!({ "type": "text", "text": text }));
        }
    });
}

/// Lets go of everything the page thinks is held.
pub fn release(app: &mut App) {
    let Some(live) = &mut browser_mut(app).live else {
        return;
    };
    for message in held_messages(live) {
        live::send(app, message);
    }
}

fn held_messages(live: &mut Live) -> Vec<Value> {
    let keys = live.held.keys.drain(..).map(|held| {
        json!({
            "type": "key", "action": "up", "key": held.key, "code": held.code,
            "keyCode": held.number, "modifiers": 0,
        })
    });
    keys.collect()
}

fn is_app_shortcut(app: &App, code: &str, logical: &str, mods: Mods, tx: &Tx) -> bool {
    let key = match code {
        "Enter" | "NumpadEnter" => Key::Enter,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        _ if is_function_key(code) => Key::Function(code[1..].parse().unwrap_or_default()),
        _ => match unshifted(code).or_else(|| logical.chars().next()) {
            Some(letter) if mods.cmd => Key::Command(letter),
            Some(letter) => Key::Text(letter.into()),
            None => return false,
        },
    };
    t3_prefs::keys::command_for(app, &KeyEvent { key, mods }, tx).is_some()
}

pub fn modifiers(mods: Mods) -> u32 {
    u32::from(mods.alt)
        | u32::from(mods.ctrl) << 1
        | u32::from(mods.logo) << 2
        | u32::from(mods.shift) << 3
}

fn code_name(name: &str) -> String {
    match name {
        "SuperLeft" => "MetaLeft".into(),
        "SuperRight" => "MetaRight".into(),
        name => name.into(),
    }
}

fn is_function_key(code: &str) -> bool {
    code.strip_prefix('F').is_some_and(|number| number.parse::<u8>().is_ok())
}

/// The character a key types on its own on a US layout.
fn unshifted(code: &str) -> Option<char> {
    if let Some(letter) = code.strip_prefix("Key") {
        return letter.chars().next().map(|letter| letter.to_ascii_lowercase());
    }
    if let Some(digit) = code.strip_prefix("Digit").or_else(|| code.strip_prefix("Numpad")) {
        return digit.chars().next().filter(char::is_ascii_digit);
    }
    Some(match code {
        "Space" => ' ',
        "Minus" => '-',
        "Equal" => '=',
        "BracketLeft" => '[',
        "BracketRight" => ']',
        "Backslash" => '\\',
        "Semicolon" => ';',
        "Quote" => '\'',
        "Backquote" => '`',
        "Comma" => ',',
        "Period" => '.',
        "Slash" => '/',
        _ => return None,
    })
}

/// `KeyboardEvent.key`.
fn logical_key(code: &str, text: Option<&str>, shift: bool) -> String {
    let named = match code {
        "ShiftLeft" | "ShiftRight" => "Shift",
        "ControlLeft" | "ControlRight" => "Control",
        "AltLeft" | "AltRight" => "Alt",
        "MetaLeft" | "MetaRight" => "Meta",
        "NumpadEnter" => "Enter",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    if let Some(text) = text.filter(|text| !text.chars().any(char::is_control) && !text.is_empty())
    {
        return text.into();
    }
    match unshifted(code) {
        Some(letter) if shift => letter.to_ascii_uppercase().into(),
        Some(letter) => letter.into(),
        None => code.into(),
    }
}

/// `KeyboardEvent.keyCode`, which many pages still read.
fn key_number(code: &str) -> u32 {
    if let Some(letter) = code.strip_prefix("Key").or_else(|| code.strip_prefix("Digit")) {
        return letter.chars().next().map_or(0, u32::from);
    }
    if let Some(digit) = code.strip_prefix("Numpad").and_then(|rest| rest.parse::<u32>().ok()) {
        return 96 + digit;
    }
    if is_function_key(code) {
        return code[1..].parse::<u32>().map_or(0, |number| 111 + number);
    }
    match code {
        "Backspace" => 8,
        "Tab" => 9,
        "Enter" | "NumpadEnter" => 13,
        "ShiftLeft" | "ShiftRight" => 16,
        "ControlLeft" | "ControlRight" => 17,
        "AltLeft" | "AltRight" => 18,
        "Pause" => 19,
        "CapsLock" => 20,
        "Escape" => 27,
        "Space" => 32,
        "PageUp" => 33,
        "PageDown" => 34,
        "End" => 35,
        "Home" => 36,
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Insert" => 45,
        "Delete" => 46,
        "MetaLeft" => 91,
        "MetaRight" => 92,
        "ContextMenu" => 93,
        "NumpadMultiply" => 106,
        "NumpadAdd" => 107,
        "NumpadSubtract" => 109,
        "NumpadDecimal" => 110,
        "NumpadDivide" => 111,
        "Semicolon" => 186,
        "Equal" => 187,
        "Comma" => 188,
        "Minus" => 189,
        "Period" => 190,
        "Slash" => 191,
        "Backquote" => 192,
        "BracketLeft" => 219,
        "Backslash" => 220,
        "BracketRight" => 221,
        "Quote" => 222,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_named_as_a_browser_names_them() {
        assert_eq!(logical_key("KeyA", Some("A"), true), "A");
        assert_eq!(logical_key("KeyC", Some("\u{3}"), false), "c");
        assert_eq!(logical_key("Digit2", Some("é"), false), "é");
        assert_eq!(logical_key("ArrowLeft", None, false), "ArrowLeft");
        assert_eq!(logical_key("Enter", Some("\r"), false), "Enter");
        assert_eq!(logical_key("ShiftLeft", None, true), "Shift");
        assert_eq!((key_number("KeyC"), key_number("F5"), key_number("Numpad3")), (67, 116, 99));
    }
}
