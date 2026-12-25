//! Just enough HTML to read what agents and READMEs write inside Markdown. Nothing here is ever
//! run: known tags become Markdown, the rest are dropped and only their words are kept.

/// What stands at a `<`.
pub enum Token<'a> {
    Tag(Tag<'a>),
    /// A whole comment, and where it ends.
    Comment(usize),
    /// The line ends inside a tag or comment.
    Unfinished,
    /// A plain `<`, an address in angle brackets, or a word such as `<T>`.
    Text,
}

pub struct Tag<'a> {
    pub name: String,
    pub closing: bool,
    attributes: &'a str,
    pub end: usize,
}

impl Tag<'_> {
    pub fn attribute(&self, name: &str) -> Option<String> {
        let mut rest = self.attributes;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if rest.is_empty() {
                return None;
            }
            let end = rest.find(|c: char| c.is_whitespace() || c == '=').unwrap_or(rest.len());
            let (key, after) = rest.split_at(end.max(1).min(rest.len()));
            let Some(value) = after.trim_start().strip_prefix('=') else {
                if key.eq_ignore_ascii_case(name) {
                    return Some(String::new());
                }
                rest = after;
                continue;
            };
            let value = value.trim_start();
            let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
            let (value, after) = match quote {
                Some(quote) => value[1..].split_once(quote).unwrap_or((&value[1..], "")),
                None => value.split_at(value.find(char::is_whitespace).unwrap_or(value.len())),
            };
            if key.eq_ignore_ascii_case(name) {
                return Some(unescape(value));
            }
            rest = after;
        }
    }
}

const TAGS: [&str; 77] = [
    "a",
    "abbr",
    "address",
    "article",
    "aside",
    "audio",
    "b",
    "bdi",
    "bdo",
    "big",
    "blockquote",
    "br",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "dd",
    "del",
    "details",
    "dfn",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "iframe",
    "img",
    "input",
    "ins",
    "kbd",
    "li",
    "main",
    "mark",
    "nav",
    "ol",
    "p",
    "picture",
    "pre",
    "q",
    "s",
    "samp",
    "script",
    "section",
    "small",
    "source",
    "span",
    "strike",
    "strong",
    "style",
    "sub",
    "summary",
    "sup",
    "svg",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "tt",
    "u",
    "ul",
    "video",
];

/// Reads the tag or comment at the start of `text`, which begins with `<`.
pub fn token(text: &str) -> Token<'_> {
    if text.starts_with("<!--") {
        return text.find("-->").map_or(Token::Unfinished, |end| Token::Comment(end + 3));
    }
    if text == "<" || "<!--".starts_with(text) {
        return Token::Unfinished;
    }
    let closing = text[1..].starts_with('/');
    let body = &text[1 + usize::from(closing)..];
    let length = body.bytes().take_while(u8::is_ascii_alphanumeric).count();
    let name = body[..length].to_ascii_lowercase();
    let after = &body[length..];
    if after.is_empty() {
        let may_grow = body.is_empty() || TAGS.iter().any(|tag| tag.starts_with(&*name));
        return if may_grow { Token::Unfinished } else { Token::Text };
    }
    let ends_name = after.starts_with(|c: char| c.is_whitespace() || matches!(c, '>' | '/'));
    if !ends_name || TAGS.binary_search(&&*name).is_err() {
        return Token::Text;
    }
    let mut quote = None;
    for (at, c) in after.char_indices() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => {}
            None if matches!(c, '"' | '\'') => quote = Some(c),
            None if c == '>' => {
                let end = text.len() - after.len() + at + 1;
                return Token::Tag(Tag { name, closing, attributes: &after[..at], end });
            }
            None => {}
        }
    }
    Token::Unfinished
}

/// The characters behind `&amp;`, `&lt;`, `&#39;` and the few other references code uses.
pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let known = rest.find(';').filter(|end| *end < 10).and_then(|end| {
            let name = &rest[1..end];
            let number =
                |digits: &str, radix| char::from_u32(u32::from_str_radix(digits, radix).ok()?);
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                _ => match name.strip_prefix('#')? {
                    hex if hex.starts_with(['x', 'X']) => number(&hex[1..], 16)?,
                    digits => number(digits, 10)?,
                },
            };
            Some((c, end + 1))
        });
        let (c, end) = known.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[end..];
    }
    out + rest
}

/// One cell of an HTML table, still as HTML.
pub struct Cell {
    pub header: bool,
    pub html: String,
}

/// The rows of the table inside `html`. A table nested in a cell is read as more rows.
pub fn table_rows(html: &str) -> Vec<Vec<Cell>> {
    let mut rows: Vec<Vec<Cell>> = Vec::new();
    let mut in_cell = false;
    let mut at = 0;
    while at < html.len() {
        let rest = &html[at..];
        let next = rest.find('<').unwrap_or(rest.len());
        let text = |rows: &mut Vec<Vec<Cell>>, words: &str| {
            if let Some(cell) = rows.last_mut().and_then(|row| row.last_mut()).filter(|_| in_cell) {
                cell.html.push_str(words);
            }
        };
        if next > 0 {
            text(&mut rows, &rest[..next]);
            at += next;
            continue;
        }
        let Token::Tag(tag) = token(rest) else {
            let end = if let Token::Comment(end) = token(rest) { end } else { 1 };
            if end == 1 {
                text(&mut rows, "<");
            }
            at += end;
            continue;
        };
        match (&*tag.name, tag.closing) {
            ("tr", false) => rows.push(Vec::new()),
            ("td" | "th", false) => {
                if rows.is_empty() {
                    rows.push(Vec::new());
                }
                let cell = Cell { header: tag.name == "th", html: String::new() };
                rows.last_mut().expect("a row was just added").push(cell);
                in_cell = true;
            }
            ("td" | "th" | "tr", true) => in_cell = false,
            ("table" | "thead" | "tbody" | "caption" | "colgroup" | "col", _) => {}
            _ => text(&mut rows, &rest[..tag.end]),
        }
        at += tag.end;
    }
    rows.retain(|row| !row.is_empty());
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_told_from_words() {
        assert!(matches!(token("<T> is a type"), Token::Text));
        assert!(matches!(token("<https://a.dev>"), Token::Text));
        assert!(matches!(token("<det"), Token::Unfinished));
        assert!(matches!(token("<!-- a --> b"), Token::Comment(10)));
        let Token::Tag(tag) = token("<IMG alt='a > b' src=\"x.png?a=1&amp;b=2\" width=30/> c")
        else {
            panic!("an image is a tag");
        };
        assert_eq!((&*tag.name, tag.attribute("alt").as_deref()), ("img", Some("a > b")));
        assert_eq!(tag.attribute("src").as_deref(), Some("x.png?a=1&b=2"));
        assert_eq!(tag.attribute("href"), None);
        assert!(TAGS.is_sorted());
    }
}
