//! Finds what a prompt shows as a chip: file mentions, skills, T3's tools, attached context and
//! stored keys.
//! Prompts keep these as plain text, so the text of a chip is all it takes to restore it.

use std::ops::Range;

const CONTEXT_HREF: &str = "t3-context://v1/";
const TOOLS: [&str; 3] = ["Browser Use", "Agent Browser", "Computer Use"];
const MAX_LABEL: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Skill,
    Tool,
    Context,
    /// A key the server keeps in a file.
    Secret,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Token {
    pub range: Range<usize>,
    pub kind: Kind,
    pub label: String,
}

/// The chips in one line. The last line of a prompt is still being typed (`open`): there a
/// mention waits for the space after it, so `@src/ma` does not turn into a chip on the way.
pub(crate) fn find(line: &str, open: bool) -> Vec<Token> {
    let mut found = Vec::new();
    let mut secrets = t3_store::saved_secrets(line).into_iter().peekable();
    let mut at = 0;
    loop {
        let start = line[at..].find(['[', '@', '$']).map(|step| at + step);
        if let Some(it) = secrets.next_if(|it| start.is_none_or(|start| it.range.start <= start)) {
            at = it.range.end;
            found.push(Token { range: it.range, kind: Kind::Secret, label: it.name });
            continue;
        }
        let Some(start) = start else { break };
        let token = match line.as_bytes()[start] {
            b'[' => link(line, start, open),
            b'@' if line[..start].chars().next_back().is_none_or(char::is_whitespace) => {
                tool(line, start, open).or_else(|| mention(line, start, open))
            }
            b'$' if after_opening(line, start) => skill(line, start, open),
            _ => None,
        };
        at = token.as_ref().map_or(start + 1, |token| token.range.end);
        found.extend(token);
    }
    found
}

/// What a chip shows, from its text in the prompt.
pub(crate) fn describe(source: &str) -> Option<Token> {
    find(source, false).into_iter().find(|token| token.range == (0..source.len()))
}

/// The context a chip stands for: its id among the draft's records.
pub(crate) fn context_id(source: &str) -> Option<&str> {
    let href = source.strip_suffix(')')?.rsplit_once("](")?.1;
    href.strip_prefix(CONTEXT_HREF)?.split_once('/').map(|(_, id)| id)
}

pub(crate) fn context_link(label: &str, kind: &str, id: &str) -> String {
    format!("[{label}]({CONTEXT_HREF}{kind}/{id})")
}

/// The path a file chip names.
pub(crate) fn file_path(source: &str) -> Option<String> {
    if let Some(quoted) = source.strip_prefix("@\"") {
        return Some(quoted.strip_suffix('"')?.replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    if let Some(path) = source.strip_prefix('@') {
        return Some(path.to_owned());
    }
    let href = source.strip_suffix(')')?.rsplit_once("](")?.1;
    (!href.starts_with(CONTEXT_HREF)).then(|| decode(href))
}

fn after_opening(line: &str, at: usize) -> bool {
    let before = line[..at].trim_end_matches(['(', '*', '~', '"', '\'', '«', '“', '‘']);
    before.chars().next_back().is_none_or(char::is_whitespace)
}

/// Whether a chip may end at `end`: closing punctuation, then a space or the end of the line.
fn closes(line: &str, end: usize, open: bool) -> bool {
    let rest = line[end..].trim_start_matches(|c: char| "*~)]}.,;:!?…\"'”’»".contains(c));
    match rest.chars().next() {
        Some(next) => next.is_whitespace(),
        None => !open,
    }
}

fn link(line: &str, start: usize, open: bool) -> Option<Token> {
    let label_end = start + line[start..].find("](").filter(|end| *end <= MAX_LABEL)?;
    let label = &line[start + 1..label_end];
    let href_end = label_end + 2 + line[label_end + 2..].find(')')?;
    let href = &line[label_end + 2..href_end];
    let range = start..href_end + 1;
    let label = &unescape(label);
    if line[start + 1..label_end].contains(['[', ']'])
        || href.is_empty()
        || href.contains(char::is_whitespace)
    {
        return None;
    }
    if let Some(rest) = href.strip_prefix(CONTEXT_HREF) {
        let (kind, id) = rest.split_once('/')?;
        let range = if kind == "image" && line[..start].ends_with('!') {
            start - 1..range.end
        } else {
            range
        };
        let label = if label.is_empty() { kind } else { label.as_str() };
        let known = !kind.is_empty() && !id.is_empty() && !id.contains('/');
        return known.then(|| Token { range, kind: Kind::Context, label: label.into() });
    }
    if !after_opening(line, start) {
        return None;
    }
    let path = decode(href);
    let drive = path.as_bytes().get(1) == Some(&b':') && path.as_bytes()[0].is_ascii_alphabetic();
    let web = path.starts_with("//") || (has_scheme(&path) && !drive);
    let path = path.strip_prefix("./").unwrap_or(&path);
    // Only links the composer wrote, which are labelled with the file's name, are mentions.
    let ours = !web && label == base_name(path) && closes(line, range.end, open);
    ours.then(|| Token { range, kind: Kind::File, label: label.clone() })
}

/// Labels escape what Markdown would read as formatting.
fn unescape(label: &str) -> String {
    let label = label.replace("&#91;", "[").replace("&#93;", "]");
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(next) if c == '\\' && next.is_ascii_punctuation() => out.extend(chars.next()),
            _ => out.push(c),
        }
    }
    out
}

fn has_scheme(path: &str) -> bool {
    path.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    })
}

fn tool(line: &str, start: usize, open: bool) -> Option<Token> {
    let rest = &line[start + 1..];
    let name = TOOLS.into_iter().find(|name| {
        rest.get(..name.len()).is_some_and(|typed| typed.eq_ignore_ascii_case(name))
    })?;
    let range = start..start + 1 + name.len();
    closes(line, range.end, open).then(|| Token { range, kind: Kind::Tool, label: name.into() })
}

fn mention(line: &str, start: usize, open: bool) -> Option<Token> {
    let rest = &line[start + 1..];
    if let Some(quoted) = rest.strip_prefix('"') {
        let mut escaped = false;
        let end = quoted.find(|c: char| {
            let ends = c == '"' && !escaped;
            escaped = c == '\\' && !escaped;
            ends
        })?;
        let range = start..start + end + 3;
        let ends = line[range.end..].chars().next().map_or(!open, char::is_whitespace);
        let path = file_path(&line[range.clone()])?;
        let label = base_name(&path).to_owned();
        return (ends && !label.is_empty()).then_some(Token { range, kind: Kind::File, label });
    }
    let word = rest.split(char::is_whitespace).next()?;
    if word.contains(['@', '"']) || (open && word.len() == rest.len()) {
        return None;
    }
    let path = trim_punctuation(word);
    if path.is_empty() || is_scoped_package(path) || is_decorator(path) {
        return None;
    }
    let range = start..start + 1 + path.len();
    Some(Token { range, kind: Kind::File, label: base_name(path).into() })
}

/// Sentence punctuation after a path is the sentence's, but `page(1)` keeps its bracket.
fn trim_punctuation(word: &str) -> &str {
    let mut path = word;
    loop {
        let unmatched = path.matches(')').count() > path.matches('(').count();
        let trimmed = match path.chars().next_back() {
            Some(')') if unmatched => &path[..path.len() - 1],
            Some(last) if ".,!?;:…’”»›".contains(last) => {
                &path[..path.len() - last.len_utf8()]
            }
            _ => return path,
        };
        path = trimmed;
    }
}

/// `@scope/package`, which people write about without meaning a file.
fn is_scoped_package(path: &str) -> bool {
    let part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    };
    let mut parts = path.split('/');
    let scoped = parts.next().is_some_and(part) && parts.next().is_some_and(part);
    scoped && parts.all(|rest| !rest.is_empty())
}

fn is_decorator(path: &str) -> bool {
    path.split_once('(').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_alphabetic() || c == '_' || c == '$')
            && name.chars().all(|c| c.is_alphanumeric() || "_.$".contains(c))
    })
}

fn skill(line: &str, start: usize, open: bool) -> Option<Token> {
    let rest = &line[start + 1..];
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || "_-:".contains(c)))
        .unwrap_or(rest.len());
    let name = rest[..end].trim_end_matches(':');
    let named = name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.contains(|c: char| c.is_ascii_alphabetic())
        && !is_amount(name);
    let range = start..start + 1 + name.len();
    (named && closes(line, range.end, open)).then(|| Token {
        range,
        kind: Kind::Skill,
        label: skill_label(name),
    })
}

/// `$20k`, `$3bn` and `$50-100k` are money.
fn is_amount(name: &str) -> bool {
    let amount = |part: &str| {
        let unit = part.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_');
        part.starts_with(|c: char| c.is_ascii_digit())
            && (matches!(
                unit.to_ascii_lowercase().as_str(),
                "" | "k" | "m" | "b" | "t" | "mn" | "bn" | "tn"
            ) || unit.strip_prefix(['e', 'E']).is_some_and(|power| {
                !power.is_empty() && power.bytes().all(|b| b.is_ascii_digit())
            }))
    };
    match name.split_once('-') {
        Some((from, to)) => amount(from) && amount(to),
        None => amount(name),
    }
}

/// `review-follow-up` reads as "Review Follow Up".
fn skill_label(name: &str) -> String {
    let words = name.split(['-', '_', ':', ' ']).filter(|word| !word.is_empty());
    let titled = words.map(|word| {
        let mut letters = word.chars();
        letters.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(letters).collect::<String>()
        })
    });
    titled.collect::<Vec<_>>().join(" ")
}

pub(crate) fn base_name(path: &str) -> &str {
    let path = path.trim_end_matches(['/', '\\']);
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn decode(href: &str) -> String {
    let bytes = href.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%').then(|| href.get(at + 1..at + 3)).flatten();
        match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| href.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chips(line: &str, open: bool) -> Vec<(&str, String)> {
        find(line, open).into_iter().map(|token| (&line[token.range], token.label)).collect()
    }

    #[test]
    fn mentions_wait_for_the_space_after_them() {
        assert_eq!(chips("see @src/Main.rs", true), []);
        assert_eq!(chips("see @src/Main.rs ", true), [("@src/Main.rs", "Main.rs".into())]);
        assert_eq!(chips("see @src/Main.rs, ok", true), [("@src/Main.rs", "Main.rs".into())]);
        let quoted = chips(r#"@"my notes/a b.md" x"#, true);
        assert_eq!(quoted, [(r#"@"my notes/a b.md""#, "a b.md".into())]);
        assert_eq!(chips("mail me@home.org now", false), []);
        assert_eq!(chips("use @types/node and @Component({}) here", false), []);
    }

    #[test]
    fn skills_are_not_money() {
        assert_eq!(chips("run $code-review.", false), [("$code-review", "Code Review".into())]);
        assert_eq!(chips("**$review** it", false), [("$review", "Review".into())]);
        assert_eq!(chips("costs $20k or $50-100k, $5", false), []);
    }

    #[test]
    fn links_are_chips_only_when_the_composer_wrote_them() {
        assert_eq!(chips("[a.md](docs/a.md) x", true), [("[a.md](docs/a.md)", "a.md".into())]);
        let odd = "[&#91;id&#93;\\_x.tsx](app/%5Bid%5D_x.tsx)";
        assert_eq!(chips(odd, false), [(odd, "[id]_x.tsx".into())]);
        assert_eq!(chips("[docs](docs/a.md) [a](https://x.y/a) x", false), []);
        let line = "[Lines 1-4](t3-context://v1/note/note_ab1)";
        assert_eq!(chips(line, true), [(line, "Lines 1-4".into())]);
        assert_eq!(context_id(line), Some("note_ab1"));
        assert_eq!(
            chips("ask @computer use to look", true),
            [("@computer use", "Computer Use".into())]
        );
    }
}
