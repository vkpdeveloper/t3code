//! What a single line of Markdown starts, and how much of one can be drawn yet.

use super::AlertKind;
use crate::html::{self, Token};

/// How much of a line is quote marks, list marks and space, and whether it has the first two.
pub fn line_prefix(line: &str) -> (usize, bool, bool) {
    let (mut at, mut quoted, mut marked) = (0, false, false);
    loop {
        let rest = &line[at..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let mark = match rest.as_bytes() {
            [b' ' | b'\t', ..] => 1,
            [b'>', ..] => {
                quoted = true;
                1
            }
            [b'-' | b'*' | b'+', b' ', ..] if !is_rule(rest) => {
                marked = true;
                2
            }
            bytes
                if (1..10).contains(&digits)
                    && matches!(bytes.get(digits), Some(b'.' | b')'))
                    && bytes.get(digits + 1) == Some(&b' ') =>
            {
                marked = true;
                digits + 2
            }
            _ => return (at, quoted, marked),
        };
        at += mark;
    }
}

/// `* * *` and `- - -` are rules, not lists in lists.
fn is_rule(line: &str) -> bool {
    let mark = line.as_bytes()[0];
    line.bytes().filter(|b| *b == mark).count() > 2 && line.bytes().all(|b| b == mark || b == b' ')
}

/// The start of a line that could still become a heading, list, rule, fence or table.
pub fn may_be_mark(content: &str) -> bool {
    let words = content.trim_end();
    let digits = words.bytes().take_while(u8::is_ascii_digit).count();
    words.starts_with("```")
        || words.starts_with("~~~")
        || words.bytes().all(|b| b"-*_=+#~`".contains(&b))
        || (digits > 0 && words == content && matches!(&words[digits..], "" | "." | ")"))
}

pub fn starts_block(content: &str) -> bool {
    let Token::Tag(tag) = html::token(content) else { return false };
    matches!(
        &*tag.name,
        "p" | "div"
            | "center"
            | "section"
            | "article"
            | "blockquote"
            | "figure"
            | "header"
            | "ul"
            | "ol"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
    ) && !tag.closing
}

pub fn alert_kind(content: &str) -> Option<(AlertKind, &str)> {
    let (name, after) = content.strip_prefix("[!")?.split_once(']')?;
    let kind = match &*name.to_ascii_lowercase() {
        "note" => AlertKind::Note,
        "tip" => AlertKind::Tip,
        "important" => AlertKind::Important,
        "warning" => AlertKind::Warning,
        "caution" => AlertKind::Caution,
        _ => return None,
    };
    Some((kind, after))
}

/// The language and the file name in a fence's info string.
pub fn fence_info(info: &str) -> (String, Option<String>) {
    let first = info.split([' ', '\t', ',']).next().unwrap_or_default();
    let attribute = ["title=", "filename=", "file="].iter().find_map(|name| {
        let value = &info[info.find(name)? + name.len()..];
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
        let end = match quote {
            Some(quote) => value[1..].find(quote).map(|end| end + 1),
            None => value.find([' ', '\t', '}']),
        };
        let value = &value[usize::from(quote.is_some())..end.unwrap_or(value.len())];
        (!value.is_empty()).then(|| value.to_owned())
    });
    let named = || {
        let is_file = |word: &&str| {
            let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
            let extension = name.rsplit_once('.').map(|(stem, extension)| (stem, extension));
            !word.contains(['=', '{', '}', '"'])
                && extension.is_some_and(|(_, extension)| {
                    (1..=10).contains(&extension.len())
                        && extension.bytes().all(|b| b.is_ascii_alphanumeric())
                })
        };
        // `ts:src/a.ts` is a way some agents write it.
        let words = info
            .split([' ', '\t', ','])
            .map(|word| word.split_once(':').map_or(word, |(_, file)| file));
        words.filter(|word| !word.is_empty()).find(is_file).map(str::to_owned)
    };
    let title = attribute.or_else(named);
    let language = first.split([':', '{']).next().unwrap_or_default();
    let is_title = title.as_deref() == Some(language) || language.contains('=');
    if (is_title || language.is_empty())
        && let Some(title) = &title
    {
        let language = rune_kit::syntax::lang_for_path(title);
        return (language.unwrap_or_default().to_owned(), Some(title.clone()));
    }
    (language.to_owned(), title)
}

/// What of a growing run to draw. A table waits for its whole `| --- | ---: |` line, since each part
/// of that line realigns a column and the heads would slide across each other.
pub fn drawable(text: &str) -> &str {
    let start = |end: usize| text[..end].rfind('\n').map_or(0, |at| at + 1);
    let is_row = |line: &str| line.trim_start().starts_with('|');
    let last = start(text.len());
    let rule = &text[last..];
    if last > 0 && rule.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        let head = start(last - 1);
        let above = start(head.saturating_sub(1));
        if is_row(&text[head..last]) && (head == 0 || !is_row(&text[above..head])) {
            return &text[..head];
        }
    }
    if is_row(rule) && (last == 0 || !is_row(&text[start(last - 1)..last])) {
        return &text[..last];
    }
    text
}

pub fn longest_run(code: &str) -> usize {
    code.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

pub fn floor(text: &str, mut at: usize) -> usize {
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}
