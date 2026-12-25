//! Key presses as the bytes a program expects: xterm's encoding, or the Kitty keyboard protocol
//! once a program turns it on.

use alacritty_terminal::term::TermMode;
use rune::{Key, Mods};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Press,
    Repeat,
    Release,
}

pub struct Stroke<'a> {
    pub key: &'a Key,
    pub mods: Mods,
    /// The character the key types with nothing held.
    pub base: Option<char>,
    pub kind: Kind,
    /// Option composes characters here, so it is not Meta.
    pub mac: bool,
}

/// How a key that types no text is written: `CSI number ; mods final`.
struct Named {
    number: u32,
    end: char,
}

fn named(key: &Key) -> Option<Named> {
    let tilde = |number| Named { number, end: '~' };
    let letter = |end| Named { number: 1, end };
    let unicode = |number| Named { number, end: 'u' };
    Some(match key {
        Key::Up => letter('A'),
        Key::Down => letter('B'),
        Key::Right => letter('C'),
        Key::Left => letter('D'),
        Key::End => letter('F'),
        Key::Home => letter('H'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Escape => unicode(27),
        Key::Enter => unicode(13),
        Key::Tab => unicode(9),
        Key::Backspace => unicode(127),
        Key::CapsLock => unicode(57358),
        Key::ScrollLock => unicode(57359),
        Key::NumLock => unicode(57360),
        Key::PrintScreen => unicode(57361),
        Key::Pause => unicode(57362),
        Key::ContextMenu => unicode(57363),
        Key::Function(1) => letter('P'),
        Key::Function(2) => letter('Q'),
        Key::Function(3) => tilde(13),
        Key::Function(4) => letter('S'),
        Key::Function(5) => tilde(15),
        Key::Function(n @ 6..=10) => tilde(u32::from(*n) + 11),
        Key::Function(n @ 11..=12) => tilde(u32::from(*n) + 12),
        Key::Function(n @ 13..=24) => unicode(57376 + u32::from(*n) - 13),
        _ => return None,
    })
}

/// Mouse reports and keys share this numbering.
fn modifiers(mods: Mods) -> u32 {
    u32::from(mods.shift)
        + 2 * u32::from(mods.alt)
        + 4 * u32::from(mods.ctrl)
        + 8 * u32::from(mods.logo)
}

pub fn encode(stroke: &Stroke, mode: TermMode) -> Option<String> {
    if mode.intersects(TermMode::KITTY_KEYBOARD_PROTOCOL) {
        kitty(stroke, mode)
    } else if stroke.kind == Kind::Release {
        None
    } else {
        legacy(stroke, mode)
    }
}

fn legacy(stroke: &Stroke, mode: TermMode) -> Option<String> {
    let mods = stroke.mods;
    let meta = if mods.alt && !stroke.mac { "\x1b" } else { "" };
    let text = match stroke.key {
        // Space arrives as text even with Control held.
        Key::Text(text) if mods.ctrl && text == " " => "\0",
        Key::Text(text) => text,
        Key::Command(_) if stroke.mac && !mods.ctrl => return None,
        Key::Command(c) => return Some(format!("{meta}{}", control(*c))),
        Key::Enter => "\r",
        Key::Escape => "\x1b",
        Key::Backspace if mods.ctrl => "\x08",
        Key::Backspace => "\x7f",
        Key::Tab if mods.shift => return Some("\x1b[Z".into()),
        Key::Tab => "\t",
        key => return legacy_named(key, mods, mode),
    };
    // Windows sends AltGr as Control and Alt with the text already chosen.
    let composed = mods.alt && mods.ctrl && matches!(stroke.key, Key::Text(t) if t != " ");
    Some(if composed { text.into() } else { format!("{meta}{text}") })
}

fn legacy_named(key: &Key, mods: Mods, mode: TermMode) -> Option<String> {
    let held = modifiers(mods) + 1;
    let Named { number, end } = match key {
        Key::Function(3) => Named { number: 1, end: 'R' },
        // xterm's F13 to F24 are Shift with F1 to F12.
        Key::Function(n @ 13..=24) => {
            let shifted = Mods { shift: true, ..mods };
            return legacy_named(&Key::Function(n - 12), shifted, mode);
        }
        key => named(key).filter(|named| named.end != 'u')?,
    };
    Some(match (number, held) {
        (1, 1) if matches!(end, 'P'..='S') || mode.contains(TermMode::APP_CURSOR) => {
            format!("\x1bO{end}")
        }
        (1, 1) => format!("\x1b[{end}"),
        (_, 1) => format!("\x1b[{number}{end}"),
        _ => format!("\x1b[{number};{held}{end}"),
    })
}

fn control(c: char) -> char {
    match c {
        'a'..='z' => char::from(c as u8 & 0x1f),
        ' ' | '2' | '@' => '\0',
        '3' | '[' => '\x1b',
        '4' | '\\' => '\x1c',
        '5' | ']' => '\x1d',
        '6' | '^' | '~' => '\x1e',
        '7' | '/' | '_' => '\x1f',
        '8' | '?' => '\x7f',
        c => c,
    }
}

fn kitty(stroke: &Stroke, mode: TermMode) -> Option<String> {
    let all = mode.contains(TermMode::REPORT_ALL_KEYS_AS_ESC);
    let events = mode.contains(TermMode::REPORT_EVENT_TYPES);
    if stroke.kind == Kind::Release && !events {
        return None;
    }
    let held = modifiers(stroke.mods) + 1;
    let event = match stroke.kind {
        Kind::Repeat if events => ":2",
        Kind::Release => ":3",
        Kind::Press | Kind::Repeat => "",
    };
    if let Some(Named { number, end }) = named(stroke.key) {
        // A program that crashes without resetting must leave a shell these still work in.
        let plain = matches!(stroke.key, Key::Enter | Key::Tab | Key::Backspace);
        if plain && !all && (held == 1 || stroke.kind == Kind::Release) {
            return (stroke.kind != Kind::Release).then(|| legacy(stroke, mode)).flatten();
        }
        return Some(match (number, held, event) {
            (1, 1, "") if mode.contains(TermMode::APP_CURSOR) && !matches!(end, 'P'..='S') => {
                format!("\x1bO{end}")
            }
            (1, 1, "") => format!("\x1b[{end}"),
            (_, 1, "") => format!("\x1b[{number}{end}"),
            _ => format!("\x1b[{number};{held}{event}{end}"),
        });
    }

    let (text, typed) = match stroke.key {
        Key::Text(text) => (text.clone(), text.chars().next()?),
        Key::Command(c) => (String::new(), *c),
        _ => return None,
    };
    if stroke.mac && stroke.mods.cmd && !stroke.mods.ctrl {
        return None;
    }
    let composed = stroke.mac && stroke.mods.alt;
    let chord = stroke.mods.ctrl || stroke.mods.logo || (stroke.mods.alt && !composed);
    if !all && !chord {
        return (stroke.kind != Kind::Release).then_some(text);
    }
    let code = stroke.base.unwrap_or(typed).to_lowercase().next()?;
    let mut sequence = format!("\x1b[{}", u32::from(code));
    if mode.contains(TermMode::REPORT_ALTERNATE_KEYS) && stroke.mods.shift && typed != code {
        sequence += &format!(":{}", u32::from(typed));
    }
    let reported = mode.contains(TermMode::REPORT_ASSOCIATED_TEXT)
        && all
        && !chord
        && stroke.kind != Kind::Release;
    if held > 1 || !event.is_empty() {
        sequence += &format!(";{held}{event}");
    } else if reported {
        sequence.push(';');
    }
    if reported {
        let codes: Vec<String> = text.chars().map(|c| u32::from(c).to_string()).collect();
        sequence += &format!(";{}", codes.join(":"));
    }
    sequence.push('u');
    Some(sequence)
}

/// Control+C or Control+D in either encoding, which must not wait behind a long paste.
pub fn is_interrupt(data: &str) -> bool {
    if data.contains(['\x03', '\x04']) {
        return true;
    }
    let Some(body) = data.strip_prefix("\x1b[").and_then(|rest| rest.strip_suffix('u')) else {
        return false;
    };
    let mut fields = body.split(';');
    let key = fields.next().and_then(|key| key.split(':').next());
    let mut held = fields.next().unwrap_or("1").split(':');
    // Caps Lock and Num Lock do not change what the chord means.
    let mods = held.next().and_then(|m| m.parse::<u32>().ok()).unwrap_or(1).saturating_sub(1);
    matches!(key, Some("99" | "100"))
        && mods & !(64 | 128) == 4
        && held.next().is_none_or(|event| event == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, mods: Mods, mode: TermMode) -> String {
        let base = match &key {
            Key::Text(text) => text.chars().next().map(|c| c.to_ascii_lowercase()),
            Key::Command(c) => Some(*c),
            _ => None,
        };
        let stroke = Stroke { key: &key, mods, base, kind: Kind::Press, mac: false };
        encode(&stroke, mode).unwrap_or_default()
    }

    const CTRL: Mods = Mods { ctrl: true, cmd: true, ..Mods::NONE };
    const SHIFT: Mods = Mods { shift: true, ..Mods::NONE };
    const ALT: Mods = Mods { alt: true, ..Mods::NONE };

    #[test]
    fn legacy_keys() {
        let none = TermMode::NONE;
        assert_eq!(press(Key::Text("é".into()), Mods::NONE, none), "é");
        assert_eq!(press(Key::Text("b".into()), ALT, none), "\x1bb");
        assert_eq!(press(Key::Command('c'), CTRL, none), "\x03");
        assert_eq!(press(Key::Text(" ".into()), CTRL, none), "\0");
        assert_eq!(press(Key::Up, Mods::NONE, none), "\x1b[A");
        assert_eq!(press(Key::Up, Mods::NONE, TermMode::APP_CURSOR), "\x1bOA");
        assert_eq!(press(Key::Left, CTRL, TermMode::APP_CURSOR), "\x1b[1;5D");
        assert_eq!(press(Key::Tab, SHIFT, none), "\x1b[Z");
        assert_eq!(press(Key::Delete, SHIFT, none), "\x1b[3;2~");
        assert_eq!(press(Key::Function(1), Mods::NONE, none), "\x1bOP");
        assert_eq!(press(Key::Function(3), SHIFT, none), "\x1b[1;2R");
        assert_eq!(press(Key::Function(5), Mods::NONE, none), "\x1b[15~");
        assert_eq!(press(Key::Function(11), Mods::NONE, none), "\x1b[23~");
        assert_eq!(press(Key::Function(13), Mods::NONE, none), "\x1b[1;2P");
    }

    #[test]
    fn kitty_keys() {
        let on = TermMode::DISAMBIGUATE_ESC_CODES;
        assert_eq!(press(Key::Text("a".into()), Mods::NONE, on), "a");
        assert_eq!(press(Key::Escape, Mods::NONE, on), "\x1b[27u");
        assert_eq!(press(Key::Enter, Mods::NONE, on), "\r");
        assert_eq!(press(Key::Enter, SHIFT, on), "\x1b[13;2u");
        assert_eq!(press(Key::Command('c'), CTRL, on), "\x1b[99;5u");
        assert_eq!(press(Key::Up, Mods::NONE, on), "\x1b[A");

        let every = on
            | TermMode::REPORT_ALL_KEYS_AS_ESC
            | TermMode::REPORT_ALTERNATE_KEYS
            | TermMode::REPORT_ASSOCIATED_TEXT;
        assert_eq!(press(Key::Text("A".into()), SHIFT, every), "\x1b[97:65;2;65u");
        assert_eq!(press(Key::Text("a".into()), Mods::NONE, every), "\x1b[97;;97u");
        assert_eq!(press(Key::Enter, Mods::NONE, every), "\x1b[13u");

        let up =
            Stroke { key: &Key::Up, mods: Mods::NONE, base: None, kind: Kind::Release, mac: false };
        assert_eq!(encode(&up, on), None);
        assert_eq!(encode(&up, on | TermMode::REPORT_EVENT_TYPES), Some("\x1b[1;1:3A".into()));
    }

    #[test]
    fn interrupts_skip_the_queue() {
        assert!(is_interrupt("\x03"));
        assert!(is_interrupt("\x1b[99;5u"));
        assert!(is_interrupt("\x1b[100;69:1u"));
        assert!(!is_interrupt("\x1b[99;5:3u"));
        assert!(!is_interrupt("\x1b[99u"));
        assert!(!is_interrupt("c"));
    }
}
