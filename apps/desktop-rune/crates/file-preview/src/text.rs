//! Plain text work behind the editor: decoding, line endings, line ranges and the comment format
//! the agent reads.

use std::ops::Range;

const COMMENT_LIMIT: usize = 16_000;
const EXCERPT_LIMIT: usize = 32_000;

/// The text with one kind of line break, as the editor needs it.
pub fn uniform(text: &str) -> String {
    if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text.into() }
}

/// What to write for `edited`. The loaded text comes back byte for byte when nothing differs;
/// otherwise every line ends the way most lines of the loaded text did.
pub fn restore(loaded: &str, edited: &str) -> String {
    if !loaded.contains('\r') {
        return edited.into();
    }
    if uniform(loaded) == edited {
        return loaded.into();
    }
    let crlf = loaded.matches("\r\n").count();
    let lf = loaded.matches('\n').count() - crlf;
    let cr = loaded.matches('\r').count() - crlf;
    if crlf >= lf && crlf >= cr {
        edited.replace('\n', "\r\n")
    } else if cr > lf {
        edited.replace('\n', "\r")
    } else {
        edited.into()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotText {
    Binary,
    NotUtf8,
}

/// Reads UTF-8, or UTF-16 with its mark.
pub fn decode(bytes: &[u8]) -> Result<String, NotText> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.chunks_exact(2).map(|pair| unit([pair[0], pair[1]])).collect();
        String::from_utf16(&units).map_err(|_| NotText::Binary)
    };
    if let Some(rest) = bytes.strip_prefix(b"\xff\xfe") {
        return wide(rest, u16::from_le_bytes);
    }
    if let Some(rest) = bytes.strip_prefix(b"\xfe\xff") {
        return wide(rest, u16::from_be_bytes);
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if is_binary(bytes) {
        return Err(NotText::Binary);
    }
    std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| NotText::NotUtf8)
}

fn is_binary(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(512)];
    let control = |byte: &&u8| **byte < 32 && !matches!(**byte, b'\t' | b'\n' | b'\r' | 12 | 27);
    head.contains(&0) || head.iter().filter(control).count() * 10 > head.len()
}

/// The 1-based lines a selection covers. One that ends at the start of a line leaves that line out.
pub fn selected_lines(text: &str, selection: Range<usize>) -> Option<(u32, u32)> {
    if selection.is_empty() {
        return None;
    }
    let line = |byte: usize| text[..byte].bytes().filter(|b| *b == b'\n').count() as u32 + 1;
    let (start, end) = (line(selection.start), line(selection.end));
    let at_line_start = text[..selection.end].ends_with('\n');
    Some((start, if at_line_start && end > start { end - 1 } else { end }))
}

/// The bytes of 1-based lines `start..=end`, without the last break.
pub fn line_bytes(text: &str, start: u32, end: u32) -> Range<usize> {
    let breaks = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n').map(|(at, _)| at);
    let (mut from, mut to) = (if start <= 1 { 0 } else { text.len() }, text.len());
    for (line, at) in (1..).zip(breaks) {
        if line + 1 == start {
            from = at + 1;
        }
        if line == end {
            to = at;
            break;
        }
    }
    from.min(to)..to
}

pub fn range_label((start, end): (u32, u32)) -> String {
    if start == end { format!("L{start}") } else { format!("L{start} to L{end}") }
}

/// Lines of a file as the agent receives them, with an optional comment.
pub fn review_comment(
    path: &str,
    lines: (u32, u32),
    language: &str,
    code: &str,
    comment: &str,
) -> String {
    let comment = clip(comment.trim(), COMMENT_LIMIT);
    let code = clip(code, EXCERPT_LIMIT);
    let title = if comment.is_empty() { "File excerpt" } else { "File comment" };
    let path = escape(path);
    let fence = "`".repeat(longest_run(code, '`').max(2) + 1);
    format!(
        "<review_comment sectionId=\"file:{path}\" sectionTitle=\"{title}\" filePath=\"{path}\" \
         startIndex=\"{}\" endIndex=\"{}\" rangeLabel=\"{}\">\n{comment}\n{fence}{language}\n\
         {code}\n{fence}\n</review_comment>",
        lines.0.saturating_sub(1),
        lines.1.saturating_sub(1),
        range_label(lines),
    )
}

fn clip(text: &str, limit: usize) -> &str {
    text.char_indices().nth(limit).map_or(text, |(at, _)| &text[..at])
}

fn escape(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('"', "&quot;");
    text.replace('<', "&lt;").replace('>', "&gt;")
}

fn longest_run(text: &str, wanted: char) -> usize {
    text.split(|c| c != wanted).map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_endings_survive_an_edit() {
        let loaded = "a\r\nb\r\nc\n";
        assert_eq!(restore(loaded, &uniform(loaded)), loaded);
        assert_eq!(restore(loaded, "a\nb\nc\nd\n"), "a\r\nb\r\nc\r\nd\r\n");
        assert_eq!(restore("a\nb", "a\n"), "a\n");
    }

    #[test]
    fn text_is_told_from_bytes() {
        assert_eq!(decode(b"\xef\xbb\xbfhi").as_deref(), Ok("hi"));
        assert_eq!(decode(b"\xff\xfeh\0i\0").as_deref(), Ok("hi"));
        assert_eq!(decode(b"\x7fELF\0\0"), Err(NotText::Binary));
        assert_eq!(decode(b"caf\xe9"), Err(NotText::NotUtf8));
    }

    #[test]
    fn a_selection_ending_at_a_line_start_leaves_that_line_out() {
        let text = "one\ntwo\nthree";
        assert_eq!(selected_lines(text, 0..4), Some((1, 1)));
        assert_eq!(selected_lines(text, 1..5), Some((1, 2)));
        assert_eq!(selected_lines(text, 2..2), None);
        assert_eq!(&text[line_bytes(text, 2, 3)], "two\nthree");
        assert_eq!(&text[line_bytes(text, 1, 1)], "one");
        assert_eq!(&text[line_bytes(text, 3, 9)], "three");
        assert!(line_bytes(text, 9, 9).is_empty());
    }

    #[test]
    fn a_comment_carries_its_lines_and_cannot_break_out_of_the_fence() {
        let body = review_comment("a\"b.md", (3, 5), "markdown", "```\nx\n```", " Why? ");
        assert_eq!(
            body,
            "<review_comment sectionId=\"file:a&quot;b.md\" sectionTitle=\"File comment\" \
             filePath=\"a&quot;b.md\" startIndex=\"2\" endIndex=\"4\" rangeLabel=\"L3 to L5\">\n\
             Why?\n````markdown\n```\nx\n```\n````\n</review_comment>"
        );
    }
}
