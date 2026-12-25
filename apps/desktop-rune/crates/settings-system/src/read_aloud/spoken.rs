//! A reply's markdown as a person would say it. A smaller port of `packages/shared/src/readAloud.ts`:
//! files by name, addresses by site, code only when wanted.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

/// One paragraph, heading, list item or table row, and where it came from in the markdown.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    pub source: Range<usize>,
}

struct Writer {
    blocks: Vec<Block>,
    text: String,
    source: Range<usize>,
}

impl Writer {
    fn say(&mut self, words: &str, at: &Range<usize>) {
        if self.text.is_empty() {
            self.source = at.clone();
        }
        self.source.end = self.source.end.max(at.end);
        self.text.push_str(words);
    }

    /// Ends a block, with a full stop when the writer left none, so the voice pauses.
    fn end(&mut self) {
        let mut text = self.text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.text.clear();
        if !text.chars().any(char::is_alphanumeric) {
            return;
        }
        let closing = |c: char| matches!(c, '"' | '\'' | '”' | '’' | ')' | ']' | '»' | '）' | '」');
        let last = text.trim_end_matches(closing).chars().next_back();
        if !last.is_some_and(|c| ".!?…:;؟۔।॥。！？：；".contains(c)) {
            text.push('.');
        }
        self.blocks.push(Block { text, source: self.source.clone() });
    }
}

pub fn blocks(markdown: &str, skip_code: bool) -> Vec<Block> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM;
    let mut out = Writer { blocks: Vec::new(), text: String::new(), source: 0..0 };
    let mut silent = 0;
    let mut code = false;
    // The link being read: its address and where its label starts.
    let mut link: Option<(String, usize)> = None;
    for (event, at) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                out.end();
                let diagram = matches!(&kind, CodeBlockKind::Fenced(name) if &**name == "mermaid");
                code = true;
                silent += usize::from(skip_code || diagram);
                if skip_code || diagram {
                    link = None;
                }
            }
            Event::End(TagEnd::CodeBlock) => {
                out.end();
                code = false;
                silent = 0;
            }
            Event::Start(Tag::Image { .. } | Tag::MetadataBlock(_)) => silent += 1,
            Event::End(TagEnd::Image | TagEnd::MetadataBlock(_)) => {
                silent = silent.saturating_sub(1);
            }
            _ if silent > 0 => {}
            Event::Start(Tag::Link { dest_url, .. }) => {
                link = Some((dest_url.to_string(), out.text.len()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((address, from)) = link.take() {
                    let label = out.text.get(from..).unwrap_or_default().to_owned();
                    if let Some(said) = said_link(&label, &address) {
                        out.text.truncate(from);
                        out.say(&said, &at);
                    }
                }
            }
            Event::Text(text) if code => out.say(&text, &at),
            Event::Text(text) if link.is_some() => out.say(&text, &at),
            Event::Text(text) => out.say(&prose(&text), &at),
            Event::Code(text) => {
                let said = file(&text).unwrap_or_else(|| keys(&text));
                out.say(&said, &at);
            }
            Event::SoftBreak | Event::HardBreak => out.say(" ", &at),
            Event::Start(
                Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::Item
                | Tag::BlockQuote(_)
                | Tag::TableHead
                | Tag::TableRow
                | Tag::FootnoteDefinition(_),
            )
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::TableHead
                | TagEnd::TableRow
                | TagEnd::FootnoteDefinition,
            ) => out.end(),
            Event::End(TagEnd::TableCell) => out.say(", ", &at),
            _ => {}
        }
    }
    out.end();
    for block in &mut out.blocks {
        if let Some(row) = block.text.strip_suffix(",.") {
            block.text = format!("{}.", row.trim_end_matches([',', ' ']));
        }
    }
    out.blocks
}

/// Words for text outside links: bare addresses by site, key symbols by name.
fn prose(text: &str) -> String {
    let say = |word: &str| {
        let bare = word.trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
        match site(bare) {
            Some(site) => format!("{site}{}", &word[bare.len()..]),
            None => word.to_owned(),
        }
    };
    keys(&text.split(' ').map(say).collect::<Vec<_>>().join(" "))
}

/// What to say instead of a link's label, when the label is an address or a path.
fn said_link(label: &str, address: &str) -> Option<String> {
    let shown = label.trim_start_matches("https://").trim_start_matches("http://");
    if address.trim_start_matches("https://").trim_start_matches("http://") == shown {
        return site(address);
    }
    let path = address.trim_start_matches("file://");
    let names_file = !address.contains("://") || address.starts_with("file://");
    let same = path.starts_with(label) || path.ends_with(label);
    (names_file && same).then(|| file(path)).flatten()
}

fn site(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?.trim_start_matches("www.");
    (!host.is_empty()).then(|| host.to_owned())
}

/// "src/app.rs:12-20" as "app.rs lines 12 to 20". `None` for what is not a path.
fn file(path: &str) -> Option<String> {
    if path.contains(char::is_whitespace) || path.contains("://") || !path.contains(['/', '\\']) {
        return None;
    }
    let (path, lines) = match path.split_once("#L").or_else(|| path.rsplit_once(':')) {
        Some((path, lines)) if lines.starts_with(|c: char| c.is_ascii_digit()) => (path, lines),
        _ => (path, ""),
    };
    let name = path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    if extension.is_empty() || stem.is_empty() && extension.len() > 16 {
        return None;
    }
    let lines: Vec<&str> =
        lines.split(|c: char| !c.is_ascii_digit()).filter(|line| !line.is_empty()).collect();
    Some(match lines[..] {
        [] => name.to_owned(),
        [line] => format!("{name} line {line}"),
        [first, last, ..] => format!("{name} lines {first} to {last}"),
    })
}

fn keys(text: &str) -> String {
    let name = |c| {
        Some(match c {
            '⌘' => "Command",
            '⌥' => "Option",
            '⇧' => "Shift",
            '⌃' => "Control",
            '⎋' => "Escape",
            '⏎' | '↵' => "Return",
            '⌤' => "Enter",
            '⌫' => "Delete",
            '⌦' => "Forward Delete",
            '⇥' => "Tab",
            '⇪' => "Caps Lock",
            '⇞' => "Page Up",
            '⇟' => "Page Down",
            _ => return None,
        })
    };
    let mut said = String::with_capacity(text.len());
    for c in text.chars() {
        match name(c) {
            Some(name) => said.extend([" ", name, " "]),
            None => said.push(c),
        }
    }
    said
}

/// Joins blocks into pieces to make speech from, cutting long ones at a sentence. The first is
/// short, so reading starts soon.
pub fn pieces(blocks: &[Block], first: usize, most: usize) -> Vec<String> {
    let mut pieces: Vec<String> = Vec::new();
    let mut piece = String::new();
    for block in blocks {
        let mut rest = block.text.as_str();
        while !rest.is_empty() {
            let limit = if pieces.is_empty() { first } else { most };
            let room = limit.saturating_sub(piece.len());
            if rest.len() <= room {
                piece.push_str(rest);
                piece.push('\n');
                break;
            }
            if !piece.is_empty() {
                pieces.push(std::mem::take(&mut piece).trim_end().to_owned());
                continue;
            }
            let at = cut(rest, limit);
            pieces.push(rest[..at].trim_end().to_owned());
            rest = rest[at..].trim_start();
        }
    }
    if !piece.trim().is_empty() {
        pieces.push(piece.trim_end().to_owned());
    }
    pieces
}

/// The last sentence end within `limit` bytes, else the last space, else the limit.
fn cut(text: &str, limit: usize) -> usize {
    let limit = text.floor_char_boundary(limit).max(text.chars().next().map_or(1, char::len_utf8));
    let head = &text[..limit];
    let mut found = None;
    let mut ended = false;
    for (at, c) in head.char_indices() {
        if ended && c.is_whitespace() {
            found = Some(at);
        }
        let closing = matches!(c, '"' | '\'' | '”' | '’' | ')' | ']');
        ended = matches!(c, '.' | '!' | '?' | '؟' | '۔' | '।' | '॥') || (ended && closing);
        if matches!(c, '。' | '！' | '？') {
            found = Some(at + c.len_utf8());
        }
    }
    found.or_else(|| head.rfind(' ').filter(|at| *at > 0)).unwrap_or(limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(markdown: &str) -> Vec<String> {
        blocks(markdown, true).into_iter().map(|block| block.text).collect()
    }

    #[test]
    fn says_what_a_reply_shows() {
        assert_eq!(
            said("## Done\n\nFixed **two** bugs in `src/app/main.rs:12-20`.\n\n- first\n- second!"),
            ["Done.", "Fixed two bugs in main.rs lines 12 to 20.", "first.", "second!"]
        );
        assert_eq!(
            said("See [the docs](https://x.dev/a) or https://www.example.com/a/b?c=1."),
            ["See the docs or example.com."]
        );
        assert_eq!(said("Open [src/lib.rs](src/lib.rs#L4)"), ["Open lib.rs line 4."]);
        assert_eq!(said("| a | b |\n|---|---|\n| 1 | 2 |"), ["a, b.", "1, 2."]);
        assert_eq!(said("Press `⌘K` ![shot](a.png)"), ["Press Command K."]);
        assert_eq!(said("***\n\n<br>"), Vec::<String>::new());
    }

    #[test]
    fn reads_code_only_when_wanted() {
        let markdown = "Run:\n\n```sh\nmake all\n```\n\n```mermaid\ngraph\n```\n\nThen wait.";
        assert_eq!(said(markdown), ["Run:", "Then wait."]);
        let all: Vec<String> =
            blocks(markdown, false).into_iter().map(|block| block.text).collect();
        assert_eq!(all, ["Run:", "make all.", "Then wait."]);
        let last = blocks(markdown, true).pop().unwrap();
        assert_eq!(&markdown[last.source], "Then wait.");
    }

    #[test]
    fn cuts_pieces_at_sentences() {
        let block = |text: &str| Block { text: text.into(), source: 0..0 };
        let pieces = pieces(
            &[
                block("One two. Three four five."),
                block("Six."),
                block("aaaaaaaaaaaaaaaaaaaaaaaaa"),
            ],
            12,
            20,
        );
        assert_eq!(
            pieces,
            ["One two.", "Three four five.", "Six.", "aaaaaaaaaaaaaaaaaaaa", "aaaaa"]
        );
    }
}
