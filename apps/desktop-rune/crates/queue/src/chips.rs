//! The links the composer writes for files, context and quotes, and the short names they show as.

use std::ops::Range;

const BOOTSTRAP: &str = "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";
const CONTEXT: &str = "t3-context://v1/";
const CITATION: &str = "t3-citation://v1/";
const MAX_LABEL: usize = 512;

#[derive(Debug, PartialEq)]
pub struct Chip {
    pub range: Range<usize>,
    pub label: String,
    /// The context record it stands for.
    pub context: Option<String>,
}

/// The agent needs words to start a turn, so a message of only files is sent with these.
pub fn without_bootstrap(text: &str) -> &str {
    let own = text.strip_prefix("Ultrathink:").map_or(text, str::trim_start);
    if own == BOOTSTRAP { "" } else { text }
}

pub fn with_bootstrap(text: &str, has_attachments: bool) -> String {
    let text = if text.trim().is_empty() && has_attachments { BOOTSTRAP } else { text.trim() };
    text.to_owned()
}

pub fn chips(text: &str) -> Vec<Chip> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('[').map(|at| at + from) {
        from = open + 1;
        let Some(chip) = chip_at(text, open) else { continue };
        from = chip.range.end;
        found.push(chip);
    }
    found
}

/// The text as it reads, on as many lines as it has.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for chip in chips(text) {
        out.push_str(&text[from..chip.range.start]);
        out.push_str(&chip.label);
        from = chip.range.end;
    }
    out.push_str(&text[from..]);
    out.trim().to_owned()
}

/// Drops every chip standing for one of these context records.
pub fn without_context(text: &str, dropped: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for chip in chips(text) {
        if chip.context.is_some_and(|id| dropped.contains(&id)) {
            out.push_str(&text[from..chip.range.start]);
            from = chip.range.end;
        }
    }
    out.push_str(&text[from..]);
    out
}

fn chip_at(text: &str, open: usize) -> Option<Chip> {
    let (label, after) = label_at(text, open + 1)?;
    let target = text[after..].strip_prefix('(')?;
    let length = target.find(|c: char| c == ')' || c.is_whitespace())?;
    let (target, rest) = target.split_at(length);
    rest.strip_prefix(')')?;
    let end = after + length + 2;
    if let Some(path) = target.strip_prefix(CONTEXT) {
        let id = path.split_once('/')?.1;
        let image = text[..open].ends_with('!');
        let start = open - usize::from(image);
        return Some(Chip { range: start..end, label, context: Some(decode(id, false)) });
    }
    if let Some(quote) = target.strip_prefix(CITATION) {
        let query = quote.split_once('?')?.1;
        let value = |name: &str| {
            let mut pairs = query.split('&').filter_map(|pair| pair.split_once('='));
            pairs.find(|(key, _)| *key == name).map(|(_, value)| decode(value, true))
        };
        let quoted = format!("\u{201c}{}\u{201d}", value("text")?.trim());
        let label = match value("comment") {
            Some(comment) => format!("{quoted} {comment}"),
            None => quoted,
        };
        return Some(Chip { range: open..end, label, context: None });
    }
    // Any other link is a file the composer added only when it is named after that file.
    let path = decode(target, false);
    let name = path.rsplit(['/', '\\']).find(|part| !part.is_empty())?;
    let is_url =
        path.split_once(':').is_some_and(|(scheme, _)| scheme.len() > 1 && !scheme.contains('/'));
    (name == label && !is_url).then_some(Chip { range: open..end, label, context: None })
}

/// A link's label with its escapes read, and where its closing bracket ends.
fn label_at(text: &str, from: usize) -> Option<(String, usize)> {
    let mut label = String::new();
    let mut chars = text[from..].char_indices().take(MAX_LABEL);
    while let Some((at, c)) = chars.next() {
        match c {
            ']' => return Some((label, from + at + 1)),
            '[' => return None,
            '\\' => label.push(chars.next()?.1),
            c => label.push(c),
        }
    }
    None
}

fn decode(text: &str, plus_is_space: bool) -> String {
    let bytes = text.as_bytes();
    let hex = |at: usize| Some((*bytes.get(at)? as char).to_digit(16)? as u8);
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        at += 1;
        match (byte, hex(at), hex(at + 1)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                at += 2;
            }
            (b'+', ..) if plus_is_space => out.push(b' '),
            _ => out.push(byte),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_read_as_their_names() {
        let text = "Fix [main.rs](src/main.rs) like ![shot](t3-context://v1/image/img%201) and [the docs](docs/a.md)";
        assert_eq!(plain(text), "Fix main.rs like shot and [the docs](docs/a.md)");
        assert_eq!(chips(text)[1].context.as_deref(), Some("img 1"));
        let quote =
            "[Assistant quote](t3-citation://v1/e/t/m?text=two+words%21&start=0&comment=why) ok";
        assert_eq!(plain(quote), "\u{201c}two words!\u{201d} why ok");
        assert_eq!(plain("[a.com](https://a.com) [x] [y"), "[a.com](https://a.com) [x] [y");
    }

    #[test]
    fn dropping_a_record_drops_its_chip_only() {
        let text = "a ![one](t3-context://v1/image/1) b [two](t3-context://v1/file/2)";
        assert_eq!(without_context(text, &["1".into()]), "a  b [two](t3-context://v1/file/2)");
    }

    #[test]
    fn a_message_of_only_files_shows_no_text() {
        assert_eq!(without_bootstrap(&with_bootstrap("  ", true)), "");
        assert_eq!(with_bootstrap(" hi ", true), "hi");
    }
}
