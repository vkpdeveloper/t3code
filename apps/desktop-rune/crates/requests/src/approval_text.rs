//! Shows what an approval asks to run exactly as it will run: characters a screen would not draw
//! are shown by name, and a text too long to lay out is shown as its beginning and its end.

use std::ops::Range;

use rune::{El, ScrollSpec, Span, Tx, col, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::font;

use crate::state::Requests;

const MAX_CHARS: usize = 100_000;
const MAX_NAMED: usize = 2_000;
const TAIL_CHARS: usize = 4_000;
const TAIL_NAMED: usize = 200;
const BOX_HEIGHT: f32 = 160.0;

/// Text ready to draw, and which bytes of it name a character that would not show.
#[derive(Debug, Default, PartialEq)]
struct Shown {
    text: String,
    named: Vec<Range<usize>>,
}

#[derive(Debug, PartialEq)]
struct Reading {
    head: Shown,
    /// How many characters were left out, and the end that follows them.
    cut: Option<(usize, Shown)>,
}

/// Controls, separators, and the format and ignorable characters of Unicode. Some of them reorder
/// the text beside them. A line feed and a tab draw as themselves.
fn undrawn(c: char) -> bool {
    matches!(c as u32,
        0x00..=0x08 | 0x0B..=0x1F | 0x7F..=0x9F | 0xAD | 0x034F | 0x0600..=0x0605 | 0x061C
        | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2 | 0x115F..=0x1160 | 0x17B4..=0x17B5
        | 0x180B..=0x180F | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F | 0x3164
        | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0x110BD | 0x110CD
        | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A | 0xE0000..=0xE0FFF)
}

fn is_skin_tone(c: char) -> bool {
    matches!(c as u32, 0x1F3FB..=0x1F3FF)
}

fn is_picture(c: char) -> bool {
    let symbol = matches!(c as u32,
        0xA9 | 0xAE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA | 0x231A..=0x23FA
        | 0x24C2 | 0x25AA..=0x25FE | 0x2600..=0x27BF | 0x2934..=0x2935 | 0x2B05..=0x2B55
        | 0x3030 | 0x303D | 0x3297 | 0x3299 | 0x1F000..=0x1FAFF);
    symbol && !is_skin_tone(c)
}

/// Joiners between two emoji and selectors right after one belong to the picture they make.
fn inside_emoji(before: &str, c: char, after: Option<char>) -> bool {
    let mut back = before.chars().rev();
    let Some(last) = back.next() else { return false };
    match c {
        '\u{200D}' if after.is_some_and(is_picture) => {
            is_picture(last)
                || ((last == '\u{FE0F}' || is_skin_tone(last))
                    && back.next().is_some_and(is_picture))
        }
        '\u{FE0E}' => is_picture(last),
        '\u{FE0F}' => {
            let keycap = matches!(last, '0'..='9' | '#' | '*') && after == Some('\u{20E3}');
            is_picture(last) || keycap
        }
        _ => false,
    }
}

fn name(c: char) -> String {
    match c {
        '\r' => "\\r".into(),
        '\u{8}' => "\\b".into(),
        '\u{1B}' => "\\e".into(),
        _ => format!("U+{:04X}", c as u32),
    }
}

/// Reads up to `max` runs of undrawn characters. Also returns how many bytes that covers.
fn show(source: &str, max: usize) -> (Shown, usize) {
    let mut shown = Shown::default();
    let mut chars = source.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let after = chars.peek().map(|(_, c)| *c);
        if !undrawn(c) || inside_emoji(&source[..at], c, after) {
            shown.text.push(c);
            continue;
        }
        let start = shown.text.len();
        let joins = shown.named.last().is_some_and(|run| run.end == start);
        if !joins && shown.named.len() == max {
            return (shown, at);
        }
        shown.text.push_str(&name(c));
        match shown.named.last_mut().filter(|_| joins) {
            Some(run) => run.end = shown.text.len(),
            None => shown.named.push(start..shown.text.len()),
        }
    }
    (shown, source.len())
}

/// The text with every character a screen would not draw shown by its name.
pub fn spelled_out(source: &str) -> String {
    show(source, usize::MAX).0.text
}

/// The byte where the last `count` characters start.
fn last_chars(source: &str, count: usize) -> usize {
    source.char_indices().rev().take(count).last().map_or(source.len(), |(at, _)| at)
}

fn read(source: &str) -> Reading {
    let too_long = source.len() > MAX_CHARS && source.chars().count() > MAX_CHARS;
    let limit = MAX_CHARS - TAIL_CHARS;
    let (whole, covered) = if too_long {
        (None, 0)
    } else {
        let (shown, covered) = show(source, MAX_NAMED);
        (Some(shown), covered)
    };
    if let Some(head) = whole.filter(|_| covered == source.len()) {
        return Reading { head, cut: None };
    }
    let end = source.char_indices().nth(limit).map_or(source.len(), |(at, _)| at);
    let (head, covered) = show(&source[..end], MAX_NAMED - TAIL_NAMED);
    let mut start = last_chars(source, TAIL_CHARS).max(covered);
    // Undrawn characters are at least runs of one, so this many cannot make too many runs.
    let mut undrawn_tail = source[start..].char_indices().rev().filter(|(_, c)| undrawn(*c));
    if let Some((at, _)) = undrawn_tail.nth(TAIL_NAMED - 1) {
        start += at;
    }
    let hidden = source[covered..start].chars().count();
    Reading { head, cut: Some((hidden, show(&source[start..], TAIL_NAMED).0)) }
}

/// The box or boxes for `source`. `key` tells several requests apart.
pub fn view(app: &App, key: &str, label: &str, source: &str, mono: bool) -> Vec<El> {
    let reading = read(source);
    let note = |words: String| text(words).font(font::SMALL).color(app.colors.attention).wrap();
    let (head_key, tail_key) = (format!("{key}-text"), format!("{key}-end"));
    let state = app.get::<Requests>();
    let more = state.runs_over.contains(&head_key) || state.runs_over.contains(&tail_key);
    let mut parts = vec![scroller(app, head_key, label, reading.head, mono, false)];
    match reading.cut {
        Some((hidden, tail)) => {
            let words = "{count, plural, one {… {count} character in the middle is not shown.} \
                         other {… {count} characters in the middle are not shown.}} The text ends with:";
            parts.push(note(t!(app, words, count = hidden)));
            parts.push(scroller(app, tail_key, label, tail, mono, true));
            parts.extend(more.then(|| note(t(app, "Scroll each part to read all of it.", &[]))));
        }
        None => parts.extend(more.then(|| note(t(app, "Scroll to read all of it.", &[])))),
    }
    parts
}

fn scroller(app: &App, key: String, label: &str, shown: Shown, mono: bool, end: bool) -> El {
    let c = &app.colors;
    let spans: Vec<Span> = shown
        .named
        .iter()
        .map(|run| {
            let mut span = Span::new(run.start, run.end).color(c.attention);
            span.bg = Some(c.attention.alpha(0.14));
            span
        })
        .collect();
    let words = text(shown.text)
        .font(if mono { font::MONO } else { font::ROW })
        .color(c.text)
        .w_full()
        .wrap_anywhere()
        .selectable(true)
        .spans(spans);
    let watched = key.clone();
    let spec = if end { ScrollSpec::stick_bottom() } else { ScrollSpec::default() };
    col()
        .key(key)
        .w_full()
        .max_h(BOX_HEIGHT)
        .shrink()
        .min_h(0.0)
        .label(label)
        .scroll(spec)
        .on_scroll_offset_state(move |app: &mut App, position, _: &mut Tx| {
            let state = app.get_mut::<Requests>();
            if position.max[1] > 1.0 {
                state.runs_over.insert(watched.clone());
            } else {
                state.runs_over.remove(&watched);
            }
        })
        .child(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(source: &str) -> (String, Vec<String>) {
        let shown = read(source).head;
        let named = shown.named.iter().map(|run| shown.text[run.clone()].to_owned()).collect();
        (shown.text, named)
    }

    #[test]
    fn characters_that_would_not_show_are_named() {
        let (text, named) = names("rm\u{202E}\u{1B}[2K a\r\n\tb");
        assert_eq!(text, "rmU+202E\\e[2K a\\r\n\tb");
        assert_eq!(named, ["U+202E\\e", "\\r"]);
        assert_eq!(names("👩‍💻 ❤️ 1️⃣ 👍🏽").1, [""; 0]);
        assert_eq!(names("a\u{200D}b 👩\u{200D}x").1, ["U+200D", "U+200D"]);
    }

    #[test]
    fn a_long_text_keeps_its_end() {
        let source = format!("{}rm -rf /", "é".repeat(150_000));
        let Reading { head, cut: Some((hidden, tail)) } = read(&source) else { panic!("not cut") };
        assert!(tail.text.ends_with("rm -rf /"));
        let drawn = head.text.chars().count() + tail.text.chars().count();
        assert_eq!(drawn + hidden, source.chars().count());
        assert!(drawn <= MAX_CHARS);

        let source = "a\u{200B}".repeat(5_000);
        let Reading { head, cut: Some((_, tail)) } = read(&source) else { panic!("not cut") };
        assert!(head.named.len() + tail.named.len() <= MAX_NAMED);
        assert!(tail.text.ends_with("U+200B"));
    }
}
