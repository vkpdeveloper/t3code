//! Where a finished transcript goes in the draft. Port of `resolveTranscriptCommit` in
//! `packages/client-runtime/src/voice-input/controller.ts`.

use std::ops::Range;

/// A draft's text and its selection, in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub text: String,
    pub selection: Range<usize>,
}

const SPACELESS: [&str; 8] = ["ja", "zh", "cmn", "yue", "th", "lo", "km", "my"];

/// `None` when the transcript has nothing in it.
pub fn commit(captured: &Draft, current: &Draft, transcript: &str, locale: &str) -> Option<Draft> {
    let transcript = transcript.trim();
    if transcript.is_empty() {
        return None;
    }
    let text = &current.text;
    let whole = 0..text.len();
    let unchanged = *text == captured.text;
    // A select-all is usually left over from copying the draft, not a request to replace it.
    let keeps_draft = unchanged && !text.is_empty() && captured.selection == whole;
    let selection = if keeps_draft && current.selection == whole {
        text.len()..text.len()
    } else {
        current.selection.clone()
    };
    // An edit made while recording is never replaced. Over repeated text its position is
    // ambiguous, so both alignments are tried and the later one wins.
    let end = if unchanged {
        captured.selection.end
    } else {
        let at = captured.selection.end;
        moved(&captured.text, text, at, false).max(moved(&captured.text, text, at, true))
    };
    let start = if unchanged && !keeps_draft { captured.selection.start } else { end };

    let language = locale.split(['-', '_']).next().unwrap_or_default().to_lowercase();
    let mut insertion = transcript.to_owned();
    if start == end && !SPACELESS.contains(&language.as_str()) {
        let (left, right) = text.split_at(start);
        if needs_space_before(left, right, transcript, &language) {
            insertion.insert(0, ' ');
        }
        if needs_space_after(left, right, transcript, &language) {
            insertion.push(' ');
        }
    }

    let cursor = start + insertion.len();
    let after = |position: usize| cursor + position.saturating_sub(end);
    let selection = if selection.start >= start {
        after(selection.start)..after(selection.end)
    } else if selection.end <= start {
        selection
    } else {
        cursor..cursor
    };
    Some(Draft { text: format!("{}{insertion}{}", &text[..start], &text[end..]), selection })
}

/// Where `position` in `before` ended up in `after`.
fn moved(before: &str, after: &str, position: usize, suffix_first: bool) -> usize {
    let shared = before.len().min(after.len());
    let suffix_of = |limit: usize| {
        let same = before.bytes().rev().zip(after.bytes().rev()).take(limit);
        let mut length = same.take_while(|(a, b)| a == b).count();
        while !before.is_char_boundary(before.len() - length) {
            length -= 1;
        }
        length
    };
    let prefix_of = |limit: usize| {
        let same = before.bytes().zip(after.bytes()).take(limit);
        let mut length = same.take_while(|(a, b)| a == b).count();
        while !before.is_char_boundary(length) {
            length -= 1;
        }
        length
    };
    let (prefix, suffix) = if suffix_first {
        let suffix = suffix_of(shared);
        (prefix_of(shared - suffix), suffix)
    } else {
        let prefix = prefix_of(shared);
        (prefix, suffix_of(shared - prefix))
    };
    if position < prefix {
        position
    } else if position >= before.len() - suffix {
        position + after.len() - before.len()
    } else {
        after.len() - suffix
    }
}

fn needs_space_before(left: &str, right: &str, transcript: &str, language: &str) -> bool {
    let auto = language == "auto";
    let Some(first) = transcript.chars().next() else {
        return false;
    };
    if right.chars().next().is_some_and(|next| !next.is_whitespace())
        || (auto && !spaced_word(first))
    {
        return false;
    }
    let mut before = left.chars().rev().skip_while(|c| auto && is_mark(*c));
    let Some(last) = before.next() else {
        return false;
    };
    let word = if auto { spaced_word(last) } else { word_part(last) };
    word || closes(last) || (closes_quote(last, before.next(), language) && !punctuation(first))
}

fn needs_space_after(left: &str, right: &str, transcript: &str, language: &str) -> bool {
    let auto = language == "auto";
    let last = transcript.chars().rev().find(|c| !is_mark(*c));
    if left.chars().next_back().is_some_and(|previous| !previous.is_whitespace())
        || (auto && !last.is_some_and(spaced_word))
    {
        return false;
    }
    let mut after = right.chars();
    let Some(first) = after.next() else {
        return false;
    };
    let word = if auto { spaced_word(first) } else { word_part(first) };
    word || matches!(first, '(' | '[' | '{' | '\'' | '"') || {
        let mut next = after.next();
        let guillemet = matches!(first, '«' | '‹');
        let gap = |c: char| if language == "fr" { space(c) } else { no_break(c) };
        if guillemet && next.is_some_and(gap) {
            next = after.next();
        }
        (guillemet || matches!(first, '“' | '”' | '»' | '›' | '„'))
            && next.is_some_and(char::is_alphanumeric)
    }
}

/// Curly quotes and guillemets point either way across languages, so one closes when it hugs the
/// text before it. French also spaces them from their word.
fn closes_quote(last: char, previous: Option<char>, language: &str) -> bool {
    let french = language == "fr";
    if french && matches!(last, '«' | '‹') {
        return true;
    }
    let Some(previous) = previous else {
        return false;
    };
    let opening = matches!(previous, '(' | '[' | '{' | '“' | '‘' | '«' | '‹' | '„' | '‚');
    let hugs = !previous.is_whitespace() && !opening;
    let spaced =
        matches!(last, '»' | '›') && if french { space(previous) } else { no_break(previous) };
    (hugs && matches!(last, '“' | '”' | '«' | '»' | '‹' | '›' | '…')) || spaced
}

fn no_break(c: char) -> bool {
    matches!(c, '\u{a0}' | '\u{202f}')
}

fn space(c: char) -> bool {
    c.is_whitespace() && !c.is_control()
}

fn closes(c: char) -> bool {
    matches!(
        c,
        '.' | '!'
            | '?'
            | ','
            | ':'
            | ';'
            | ')'
            | ']'
            | '}'
            | '\''
            | '"'
            | '।'
            | '॥'
            | '؟'
            | '،'
            | '؛'
            | '۔'
    )
}

fn punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !is_mark(c))
}

fn word_part(c: char) -> bool {
    c.is_alphanumeric() || is_mark(c)
}

fn is_mark(c: char) -> bool {
    matches!(u32::from(c),
        0x300..=0x36f | 0x483..=0x489 | 0x591..=0x5bd | 0x5bf | 0x5c1..=0x5c2 | 0x5c4..=0x5c7
        | 0x610..=0x61a | 0x64b..=0x65f | 0x670 | 0x6d6..=0x6dc | 0x6df..=0x6e4 | 0x6e7..=0x6e8
        | 0x6ea..=0x6ed | 0x900..=0x903 | 0x93a..=0x93c | 0x93e..=0x94f | 0x951..=0x957
        | 0x962..=0x963 | 0x981..=0x983 | 0x9bc | 0x9be..=0x9cd | 0x9d7 | 0x9e2..=0x9e3
        | 0x1ab0..=0x1aff | 0x1dc0..=0x1dff | 0x20d0..=0x20f0 | 0xfe20..=0xfe2f)
}

/// A letter or digit of a script that puts spaces between words.
fn spaced_word(c: char) -> bool {
    c.is_alphanumeric()
        && matches!(u32::from(c),
            0x30..=0x24f | 0x250..=0x2af | 0x370..=0x52f | 0x5d0..=0x5f2 | 0x620..=0x6ff
            | 0x750..=0x77f | 0x8a0..=0x8ff | 0x900..=0x9ff | 0x1100..=0x11ff | 0x1c80..=0x1c8f
            | 0x1e00..=0x1fff | 0x2c60..=0x2c7f | 0x2de0..=0x2dff | 0x3131..=0x318e
            | 0xa640..=0xa69f | 0xa720..=0xa7ff | 0xac00..=0xd7ff | 0xfb00..=0xfdff
            | 0xfe70..=0xfeff)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `|` marks the caret, two of them a selection.
    fn draft(marked: &str) -> Draft {
        let start = marked.find('|').expect("a caret");
        let end = marked.rfind('|').expect("a caret").saturating_sub(1).max(start);
        Draft { text: marked.replace('|', ""), selection: start..end }
    }

    fn put(before: &str, transcript: &str, locale: &str) -> String {
        let draft = draft(before);
        let after = commit(&draft, &draft, transcript, locale).expect("a transcript");
        let mut text = after.text;
        text.insert(after.selection.end, '|');
        text
    }

    #[test]
    fn spaces_words_apart_only_where_the_language_does() {
        assert_eq!(put("Fix|", " the bug. ", "en"), "Fix the bug.|");
        assert_eq!(put("Fix |now", "it", "en-US"), "Fix it |now");
        assert_eq!(put("(|", "aside", "en"), "(aside|");
        assert_eq!(put("修复|", "这个", "zh"), "修复这个|");
        assert_eq!(put("修复|", "这个", "auto"), "修复这个|");
        assert_eq!(put("Готово.|", "Дальше", "auto"), "Готово. Дальше|");
        assert_eq!(put("mid|dle", "x", "en"), "midx|dle");
        assert_eq!(put("“Done”|", "next", "en"), "“Done” next|");
        assert_eq!(put("say “|", "hi", "en"), "say “hi|");
    }

    #[test]
    fn replaces_a_selection_but_never_the_whole_draft() {
        assert_eq!(put("a |bad| word", "good", "en"), "a good| word");
        assert_eq!(put("|everything|", "more", "en"), "everything more|");
    }

    #[test]
    fn follows_edits_made_while_recording() {
        let captured = draft("one two|");
        let current = draft("one and two|");
        assert_eq!(commit(&captured, &current, "three", "en").unwrap().text, "one and two three");
        let current = draft("é|");
        assert_eq!(commit(&draft("è|"), &current, "x", "en").unwrap().text, "é x");
        assert_eq!(commit(&captured, &captured, "  ", "en"), None);
    }

    #[test]
    fn a_caret_moved_ahead_of_the_transcript_stays_there() {
        let captured = draft("one two|");
        let current = draft("|one two");
        assert_eq!(commit(&captured, &current, "three", "en").unwrap().selection, 0..0);
    }
}
