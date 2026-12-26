//! Prompts are Markdown; the editor shows them formatted. Reading and writing are inverses for
//! everything the editor can show, and whatever it cannot stays as typed.

use std::ops::Range;

use rune::{Block, Mark, MarkRange, TextEdit};

use crate::tokens;

/// Text as the editor holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Doc {
    pub text: String,
    pub marks: Vec<MarkRange>,
    pub blocks: Vec<Block>,
}

pub(crate) const EMPHASIS: [(Mark, &str); 3] =
    [(Mark::Bold, "**"), (Mark::Italic, "*"), (Mark::Strike, "~~")];
const FENCE: &str = "```";

/// Reads a prompt. Without `rich`, only chips are shown.
pub(crate) fn parse(prompt: &str, rich: bool) -> Doc {
    let mut doc = Doc::default();
    let mut fenced = false;
    // The indents of the list items around the line, outermost first.
    let mut list: Vec<usize> = Vec::new();
    // The kind of list and the next number, per level.
    let mut numbers: Vec<Option<u32>> = Vec::new();
    let mut lines = prompt.split('\n').peekable();
    while let Some(line) = lines.next() {
        let open = lines.peek().is_none();
        let (block, content) = if !rich {
            (Block::Paragraph, line)
        } else if fenced {
            fenced = line.trim() != FENCE;
            (Block::Code, line)
        } else if is_fence(line) {
            fenced = true;
            (Block::Code, line)
        } else if let Some((level, item)) = list_item(line, &mut list, &mut numbers) {
            let block =
                if item.number.is_some() { Block::Numbered(level) } else { Block::Bullet(level) };
            (block, item.text)
        } else {
            line_block(line)
        };
        if !block.is_list() {
            list.clear();
            numbers.clear();
        }
        if !doc.blocks.is_empty() {
            doc.text.push('\n');
        }
        doc.blocks.push(block);
        if block == Block::Code {
            doc.text.push_str(content);
        } else {
            inline(content, rich, open, &mut doc);
        }
    }
    doc
}

pub(crate) fn is_fence(line: &str) -> bool {
    line.strip_prefix(FENCE).is_some_and(|language| !language.contains('`'))
}

pub(crate) struct ListItem<'a> {
    indent: usize,
    pub number: Option<u32>,
    pub text: &'a str,
}

/// Splits `- text` or `3. text` from what introduces it.
pub(crate) fn split_list_item(line: &str) -> Option<ListItem<'_>> {
    let rest = line.trim_start_matches(' ');
    let indent = line.len() - rest.len();
    if let Some(text) = rest.strip_prefix("- ") {
        return Some(ListItem { indent, number: None, text });
    }
    let (number, text) = rest.split_once(". ")?;
    let digits =
        !number.is_empty() && number.len() < 5 && number.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| ListItem { indent, number: number.parse().ok(), text })
}

fn list_item<'a>(
    line: &'a str,
    list: &mut Vec<usize>,
    numbers: &mut Vec<Option<u32>>,
) -> Option<(u8, ListItem<'a>)> {
    let item = split_list_item(line)?;
    let depth = list.iter().take_while(|indent| **indent + 2 <= item.indent).count();
    // More than three spaces with no list around is a code block, not an item.
    if (depth == 0 && item.indent > 3) || depth > rune::MAX_LIST_LEVEL as usize {
        return None;
    }
    let before = numbers.get(depth).copied().flatten();
    // The editor numbers from one, so a list that starts elsewhere stays as typed.
    if item.number.is_some_and(|number| before.is_none() && number != 1) {
        return None;
    }
    list.truncate(depth);
    numbers.truncate(depth);
    list.push(item.indent);
    numbers.push(item.number.map(|_| before.unwrap_or(0) + 1));
    Some((depth as u8, item))
}

fn line_block(line: &str) -> (Block, &str) {
    if let Some(text) = line.strip_prefix("> ") {
        return (Block::Quote, text);
    }
    let level = line.bytes().take_while(|b| *b == b'#').count();
    match line[level..].strip_prefix(' ') {
        Some(text) if (1..=6).contains(&level) => (Block::Heading(level as u8), text),
        _ => (Block::Paragraph, line),
    }
}

/// Appends one line, turning chips and emphasis into marks.
fn inline(line: &str, rich: bool, open: bool, doc: &mut Doc) {
    let chips = tokens::find(line, open);
    emphasis(line, 0..line.len(), &chips, rich, doc);
}

fn emphasis(line: &str, range: Range<usize>, chips: &[tokens::Token], rich: bool, doc: &mut Doc) {
    let mut at = range.start;
    while at < range.end {
        if let Some(chip) =
            chips.iter().find(|chip| chip.range.start == at && chip.range.end <= range.end)
        {
            let from = doc.text.len();
            doc.text.push_str(&chip.label);
            let id = Mark::Pill(line[chip.range.clone()].into());
            doc.marks.push(MarkRange::new(from..doc.text.len(), id));
            at = chip.range.end;
            continue;
        }
        if let Some((mark, delimiter, close)) = opening(line, at, &range, chips).filter(|_| rich) {
            let from = doc.text.len();
            let inside = at + delimiter..close;
            if mark == Mark::Code {
                doc.text.push_str(&line[inside]);
            } else {
                emphasis(line, inside, chips, rich, doc);
            }
            doc.marks.push(MarkRange::new(from..doc.text.len(), mark));
            at = close + delimiter;
            continue;
        }
        let next = line[at..].chars().next().map_or(1, char::len_utf8);
        doc.text.push_str(&line[at..at + next]);
        at += next;
    }
}

/// The emphasis that opens at `at`: its mark, the length of its delimiter and where it closes.
fn opening(
    line: &str,
    at: usize,
    range: &Range<usize>,
    chips: &[tokens::Token],
) -> Option<(Mark, usize, usize)> {
    let rest = &line[at..range.end];
    let outside = |at: &usize| !chips.iter().any(|chip| chip.range.contains(at));
    if let Some(after) = rest.strip_prefix('`') {
        let alone = !after.starts_with('`') && !line[..at].ends_with('`');
        let close = at + 1 + after.find('`')?;
        let ends = close > at + 1 && !line[close + 1..].starts_with('`');
        return (alone && ends).then_some((Mark::Code, 1, close));
    }
    let (mark, delimiter) = EMPHASIS.iter().find(|(_, delimiter)| rest.starts_with(delimiter))?;
    let width = delimiter.len();
    if !opens(line, at, width) {
        return None;
    }
    let mut from = at + width;
    while let Some(step) = line[from..range.end].find(delimiter) {
        let mut close = from + step;
        let star = *delimiter == "*";
        // In `***both***` the outer pair closes last.
        while !star && line[close + width..range.end].starts_with(&delimiter[..1]) {
            close += 1;
        }
        let doubled = star && line[close + 1..range.end].starts_with('*');
        if doubled {
            from = close + 2;
            continue;
        }
        if close > at + width && outside(&close) && closes(line, close, width) {
            return Some((mark.clone(), width, close));
        }
        from = close + width;
    }
    None
}

/// Emphasis starts at a word: after a space or punctuation, with no space inside.
pub(crate) fn opens(line: &str, at: usize, width: usize) -> bool {
    let before = line[..at].chars().next_back();
    let after = line[at + width..].chars().next();
    before.is_none_or(|c| !c.is_alphanumeric()) && after.is_some_and(|c| !c.is_whitespace())
}

fn closes(line: &str, at: usize, width: usize) -> bool {
    let before = line[..at].chars().next_back();
    let after = line[at + width..].chars().next();
    before.is_some_and(|c| !c.is_whitespace()) && after.is_none_or(|c| !c.is_alphanumeric())
}

/// Writes what the editor holds as a prompt.
pub(crate) fn serialize(edit: &TextEdit) -> String {
    write(&edit.text, edit.marks(), edit.blocks())
}

fn write(text: &str, marks: &[MarkRange], blocks: &[Block]) -> String {
    let mut out = String::with_capacity(text.len() + marks.len() * 4);
    // The indent and next number of each list level around the line.
    let mut levels: Vec<(usize, u32)> = Vec::new();
    let mut fenced = false;
    let mut start = 0;
    for (index, line) in text.split('\n').enumerate() {
        let block = blocks.get(index).copied().unwrap_or_default();
        let range = start..start + line.len();
        start = range.end + 1;
        if index > 0 {
            out.push('\n');
        }
        if block != Block::Code && std::mem::take(&mut fenced) {
            out.push_str("```\n");
        }
        if let Some(level) = block.list_level() {
            indent_list(&mut out, &mut levels, level as usize, matches!(block, Block::Numbered(_)));
        } else {
            levels.clear();
        }
        match block {
            Block::Code => {
                if fenced {
                    fenced = line.trim() != FENCE;
                } else if is_fence(line) {
                    fenced = true;
                } else if !line.trim().is_empty() {
                    fenced = true;
                    out.push_str("```\n");
                }
                out.push_str(line);
                continue;
            }
            Block::Quote => out.push_str("> "),
            Block::Heading(level) => {
                out.extend(std::iter::repeat_n('#', level as usize));
                out.push(' ');
            }
            Block::Rule => out.push_str("---"),
            Block::Paragraph | Block::Bullet(_) | Block::Numbered(_) => {}
        }
        write_line(&mut out, text, range, marks);
    }
    if fenced {
        out.push_str("\n```");
    }
    out
}

fn indent_list(out: &mut String, levels: &mut Vec<(usize, u32)>, level: usize, numbered: bool) {
    levels.truncate(level + 1);
    let indent =
        match level.checked_sub(1).and_then(|parent| levels.get(parent.min(levels.len() - 1))) {
            // Room for `1. `, which is also enough under `- `.
            Some((parent, _)) if levels.len() <= level => parent + 3,
            _ => levels.get(level).map_or(0, |(indent, _)| *indent),
        };
    let level = level.min(levels.len());
    if levels.len() == level {
        levels.push((indent, 0));
    }
    let (_, number) = &mut levels[level];
    *number = if numbered { *number + 1 } else { 0 };
    out.extend(std::iter::repeat_n(' ', indent));
    match numbered {
        true => out.push_str(&format!("{number}. ")),
        false => out.push_str("- "),
    }
}

fn write_line(out: &mut String, text: &str, line: Range<usize>, marks: &[MarkRange]) {
    let mut chips: Vec<(Range<usize>, &str)> = Vec::new();
    let mut styles: Vec<(Range<usize>, &str)> = Vec::new();
    for mark in marks {
        let range = mark.range().start.max(line.start)..mark.range().end.min(line.end);
        if range.is_empty() {
            continue;
        }
        if let Some(id) = mark.mark.pill_id() {
            chips.push((range, id));
        } else if let Some(delimiter) = delimiter(&mark.mark) {
            // `**word **` would not read as bold.
            let inner = &text[range.clone()];
            let from = range.start + inner.len() - inner.trim_start().len();
            let to = range.end - (inner.len() - inner.trim_end().len());
            if from < to {
                styles.push((from..to, delimiter));
            }
        }
    }
    chips.sort_by_key(|(range, _)| range.start);
    let mut edges: Vec<usize> =
        styles.iter().flat_map(|(range, _)| [range.start, range.end]).collect();
    edges.extend(chips.iter().flat_map(|(range, _)| [range.start, range.end]));
    edges.extend([line.start, line.end]);
    edges.sort_unstable();
    edges.dedup();

    let mut open: Vec<&str> = Vec::new();
    for pair in edges.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        let wanted = |delimiter: &str| {
            styles
                .iter()
                .any(|(range, with)| *with == delimiter && range.start <= from && to <= range.end)
        };
        restyle(out, &mut open, wanted);
        match chips.iter().find(|(range, _)| range.start <= from && to <= range.end) {
            // Styles may start or end inside a chip; its text is written once.
            Some((range, id)) if range.start == from => out.push_str(id),
            Some(_) => {}
            None => out.push_str(&text[from..to]),
        }
    }
    restyle(out, &mut open, |_| false);
}

/// Closes and opens delimiters so that they nest, code innermost.
fn restyle(out: &mut String, open: &mut Vec<&'static str>, wanted: impl Fn(&str) -> bool) {
    const ORDER: [&str; 4] = ["**", "*", "~~", "`"];
    let adds = ORDER.iter().any(|style| wanted(style) && !open.contains(style));
    let keep = open
        .iter()
        .position(|style| !wanted(style) || (*style == "`" && adds))
        .unwrap_or(open.len());
    for style in open.drain(keep..).rev() {
        out.push_str(style);
    }
    for style in ORDER {
        if wanted(style) && !open.contains(&style) {
            out.push_str(style);
            open.push(style);
        }
    }
}

fn delimiter(mark: &Mark) -> Option<&'static str> {
    if *mark == Mark::Code {
        return Some("`");
    }
    EMPHASIS.iter().find(|(style, _)| style == mark).map(|(_, delimiter)| *delimiter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(prompt: &str) -> String {
        let doc = parse(prompt, true);
        write(&doc.text, &doc.marks, &doc.blocks)
    }

    #[test]
    fn prompts_come_back_as_they_were() {
        for prompt in [
            "",
            "plain\n\ntext\n",
            "**bold** and *it* and ***both*** ~~gone~~ `code`",
            "**a `b` c** and (**x**)",
            "2*3*4 snake_case ** open `half",
            "# Title\n> quoted **text**\nbody",
            "- a\n   - b\n   - c\n- d\n\n1. one\n2. two",
            "3. starts late\n- [ ] task",
            "```rust\nlet x = \"**no**\";\n```\nafter $review now",
            "see @src/main.rs and [a.md](docs/a.md), **$review** ok",
            "[Lines 1-4](t3-context://v1/note/note_1) explain",
        ] {
            assert_eq!(round_trip(prompt), prompt);
        }
    }

    #[test]
    fn unusual_lists_and_open_fences_are_tidied() {
        assert_eq!(round_trip("- a\n  - b\n    - c"), "- a\n   - b\n      - c");
        assert_eq!(round_trip("1. a\n1. b"), "1. a\n2. b");
        assert_eq!(round_trip("```\nopen"), "```\nopen\n```");
    }

    #[test]
    fn plain_text_only_shows_chips() {
        let doc = parse("- **a** @src/B.rs ", false);
        assert_eq!(doc.text, "- **a** B.rs ");
        assert_eq!(doc.marks.len(), 1);
        assert_eq!(doc.blocks, [Block::Paragraph]);
    }

    #[test]
    fn crossing_styles_are_nested() {
        let marks = vec![MarkRange::new(0..6, Mark::Bold), MarkRange::new(4..9, Mark::Italic)];
        assert_eq!(write("one two x", &marks, &[]), "**one *tw****o x*");
        let marks = vec![MarkRange::new(0..4, Mark::Bold)];
        assert_eq!(write("one two", &marks, &[]), "**one** two");
    }
}
