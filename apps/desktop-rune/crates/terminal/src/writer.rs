//! The order input reaches the shell in. A paste too long for one request goes a piece per round
//! trip, and what is typed meanwhile waits behind it. Control+C and Control+D do not wait: they
//! go out at once and drop what is still queued. What is typed before the shell first runs waits
//! for it.

use std::collections::VecDeque;

use serde_json::json;
use t3_core::App;
use t3_prefs::t;

use crate::keys::is_interrupt;
use crate::session::{self, Key};

/// `TERMINAL_WRITE_MAX_LENGTH`, in UTF-16 units.
const MAX_UNITS: usize = 65_536;
const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    data: String,
    /// The request field that tells the server this is part of one paste, and which part.
    phase: Option<(&'static str, &'static str)>,
    binary: bool,
}

#[derive(Default)]
pub struct Writer {
    queue: VecDeque<Piece>,
    sending: bool,
    /// The field of a paste the server is still collecting.
    unfinished: Option<&'static str>,
    /// One message per failure, not one per key.
    failed: bool,
}

fn pieces(data: &str, binary: bool) -> Vec<Piece> {
    let mut parts: Vec<&str> = Vec::new();
    let (mut start, mut units) = (0, 0);
    for (at, c) in data.char_indices() {
        if units + c.len_utf16() > MAX_UNITS {
            parts.push(&data[start..at]);
            (start, units) = (at, 0);
        }
        units += c.len_utf16();
    }
    parts.push(&data[start..]);
    let bracketed = data.starts_with(PASTE_START) && data.ends_with(PASTE_END);
    let field = if bracketed { "bracketedPaste" } else { "plainWrite" };
    let last = parts.len() - 1;
    let phase = |index| match index {
        _ if last == 0 => None,
        0 => Some((field, "start")),
        index if index == last => Some((field, "end")),
        _ => Some((field, "continue")),
    };
    let piece =
        |(index, part): (usize, &str)| Piece { data: part.to_owned(), phase: phase(index), binary };
    parts.into_iter().enumerate().map(piece).collect()
}

fn abort(field: &'static str) -> Piece {
    let data = if field == "bracketedPaste" { PASTE_END } else { "" };
    Piece { data: data.into(), phase: Some((field, "abort")), binary: false }
}

/// `binary` marks data that holds one byte per character.
pub fn write(app: &mut App, key: &Key, data: &str, binary: bool) {
    let Some(session) = session::get_mut(app, key).filter(|_| !data.is_empty()) else { return };
    let started = session.attached_once;
    let writer = &mut session.writer;
    let mut pieces = pieces(data, binary);
    let interrupt = pieces.len() == 1 && is_interrupt(data);
    if interrupt {
        writer.queue.clear();
        writer.queue.extend(writer.unfinished.map(abort));
    }
    if started && pieces.len() == 1 && (interrupt || (writer.queue.is_empty() && !writer.sending)) {
        let piece = pieces.remove(0);
        send(app, key, piece, false);
    } else {
        writer.queue.extend(pieces);
    }
    pump(app, key);
}

pub fn pump(app: &mut App, key: &Key) {
    let Some(session) = session::get_mut(app, key) else { return };
    let started = session.attached_once;
    let writer = &mut session.writer;
    if writer.sending || !started {
        return;
    }
    let Some(piece) = writer.queue.pop_front() else { return };
    writer.sending = true;
    writer.unfinished = match piece.phase {
        Some((field, "start" | "continue")) => Some(field),
        _ => None,
    };
    send(app, key, piece, true);
}

fn send(app: &mut App, key: &Key, piece: Piece, queued: bool) {
    let mut payload = key.payload();
    payload["data"] = json!(piece.data);
    if let Some((field, phase)) = piece.phase {
        payload[field] = json!(phase);
    }
    if piece.binary {
        payload["binary"] = json!(true);
    }
    if !app.environments.contains_key(&key.thread.environment) {
        if let Some(session) = session::get_mut(app, key) {
            session.writer = Writer::default();
        }
        return;
    }
    let for_reply = key.clone();
    app.call(&key.thread.environment, "terminal.write", payload, move |app, _, result| {
        let key = for_reply;
        let paste =
            t(app, "Terminal paste interrupted. Paste again when the terminal is ready.", &[]);
        let plain = t(app, "Terminal write failed", &[]);
        let Some(session) = session::get_mut(app, &key) else { return };
        let writer = &mut session.writer;
        writer.sending &= !queued;
        match result {
            Ok(_) => writer.failed = false,
            Err(_) => {
                let split = piece.phase.is_some_and(|(_, phase)| phase != "abort");
                writer.queue.clear();
                writer.queue.extend(writer.unfinished.take().map(abort));
                if !std::mem::replace(&mut writer.failed, true) {
                    session.shared.say(if split { &paste } else { &plain });
                }
            }
        }
        pump(app, &key);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_input_is_cut_between_characters_and_marked() {
        assert_eq!(pieces("ls\r", false)[0].phase, None);
        let long = format!("{PASTE_START}{}{PASTE_END}", "😀".repeat(MAX_UNITS));
        let cut = pieces(&long, false);
        assert_eq!(cut.iter().map(|piece| piece.data.as_str()).collect::<String>(), long);
        assert!(cut.iter().all(|piece| piece.data.encode_utf16().count() <= MAX_UNITS));
        let phases: Vec<_> = cut.iter().filter_map(|piece| piece.phase).collect();
        assert_eq!(phases[0], ("bracketedPaste", "start"));
        assert_eq!(phases[1], ("bracketedPaste", "continue"));
        assert_eq!(phases.last(), Some(&("bracketedPaste", "end")));
        assert_eq!(pieces(&"a".repeat(MAX_UNITS + 1), false)[1].phase, Some(("plainWrite", "end")));
    }
}
