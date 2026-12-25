//! Rewrites one line of a message into Markdown the renderer can draw as it is: files, threads and
//! footnotes become links with private destinations, HTML becomes Markdown, and anything that
//! could still change is held back until it is finished, so nothing flickers while it streams.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use t3_core::ThreadRef;
use t3_core::intent::PictureSource;

use crate::html::{self, Tag, Token};
use crate::links::{self, ThreadLink, Written};
use crate::paths::{self, FileLink};

/// How the text is read, from settings and from the store.
pub struct Rules<'a> {
    pub math: bool,
    /// Whether a file can be opened from here. If not, code stays code and links keep only words.
    pub files: bool,
    /// The folder relative images and files are under.
    pub root: Option<&'a str>,
    /// The folder of the file being read: its own links and images start there, not at `root`.
    pub folder: Option<&'a str>,
    pub threads: &'a dyn Fn(&ThreadLink) -> Option<(ThreadRef, String)>,
}

/// Everything the text mentions, gathered while it is rewritten.
#[derive(Default)]
pub struct Found {
    /// The paths behind each file name. Two for one name means both show their folder.
    pub files: HashMap<String, Vec<String>>,
    pub clashing: HashSet<String>,
    /// A name got its second path after it was first written without its folder.
    pub new_clash: bool,
    pub threads: Vec<(ThreadLink, Option<(ThreadRef, String)>)>,
    pub images: Vec<String>,
    /// Pictures that are links themselves, by their source.
    pub image_links: HashMap<String, String>,
    pub hosts: Vec<String>,
    /// Footnotes in the order the text first refers to them.
    pub notes: Vec<String>,
    /// Set once the whole text is known: only these footnotes exist.
    pub defined: Option<HashSet<String>>,
}

/// HTML that is still open at the end of a line.
#[derive(Clone, Default)]
pub struct Carried {
    anchor: Option<(String, String)>,
    /// A heading or list mark waiting for its first word.
    mark: String,
    lists: Vec<Option<u32>>,
    blocks: u32,
    /// A block ended with its line: the next one starts a new paragraph.
    pub gap: bool,
}

impl Carried {
    /// Inside HTML, where indentation means nothing.
    pub fn is_open(&self) -> bool {
        self.blocks > 0 || !self.lists.is_empty()
    }
}

pub enum Stop<'a> {
    End,
    /// The rest cannot be shown until more arrives.
    Held,
    /// A tag that changes the structure, and the text after it.
    Block(Tag<'a>, &'a str),
    /// A tag or comment that goes on in the next line.
    Open(&'a str),
}

pub struct Writer<'a, 'r> {
    pub rules: &'a Rules<'r>,
    pub found: &'a mut Found,
    pub html: &'a mut Carried,
    /// The line may still grow.
    pub partial: bool,
    pub in_table: bool,
    /// What a line that continues this one starts with.
    pub indent: &'a str,
    /// Inside a link's words, where another link cannot start.
    pub nested: bool,
}

/// How much unfinished text to hold back before showing it as written.
const HOLD: usize = 400;

impl Writer<'_, '_> {
    pub fn write<'t>(&mut self, text: &'t str, out: &mut String) -> Stop<'t> {
        let mut anchor = self.html.anchor.take().map(|(href, label)| {
            let start = out.len();
            out.push_str(&label);
            (href, start)
        });
        let was_nested = self.nested;
        self.nested |= anchor.is_some();
        let mut at = 0;
        let mut previous = ' ';
        let stop = loop {
            let rest = &text[at..];
            let Some(c) = rest.chars().next() else { break Stop::End };
            let word =
                matches!(previous, ' ' | '\t' | '(' | '"' | '\'' | '|' | '*' | '_' | '\u{a0}');
            previous = c;
            if c == '<' {
                match html::token(rest) {
                    Token::Comment(end) => at += end,
                    Token::Unfinished if self.partial && rest.len() < HOLD => break Stop::Held,
                    Token::Unfinished if !self.partial && !self.nested && rest.len() > 2 => {
                        break Stop::Open(rest);
                    }
                    Token::Unfinished | Token::Text => {
                        self.mark(out);
                        let is_address = rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric())
                            && rest.find('>').is_some_and(|end| {
                                let inner = &rest[1..end];
                                !inner.contains(' ') && inner.contains([':', '@'])
                            });
                        out.push_str(if is_address { "<" } else { "\\<" });
                        at += 1;
                    }
                    Token::Tag(tag) => {
                        let end = tag.end;
                        match (&*tag.name, tag.closing) {
                            (
                                "details" | "summary" | "table" | "pre" | "script" | "style"
                                | "svg",
                                _,
                            ) => {
                                break Stop::Block(tag, &rest[end..]);
                            }
                            ("a", false) => {
                                if let Some(href) =
                                    tag.attribute("href").filter(|_| anchor.is_none())
                                {
                                    self.mark(out);
                                    anchor = Some((href, out.len()));
                                    self.nested = true;
                                }
                            }
                            ("a", true) => {
                                if let Some((href, start)) = anchor.take() {
                                    let label = out.split_off(start);
                                    self.nested = was_nested;
                                    self.link(label.trim(), &href, out);
                                }
                            }
                            ("code" | "kbd" | "samp" | "tt", false) => {
                                let close = format!("</{}", tag.name);
                                let Some(length) = rest[end..].to_ascii_lowercase().find(&close)
                                else {
                                    if self.partial && rest.len() < HOLD {
                                        break Stop::Held;
                                    }
                                    at += end;
                                    continue;
                                };
                                self.mark(out);
                                self.code(&html::unescape(&rest[end..end + length]), out);
                                at += end + length;
                                at +=
                                    text[at..].find('>').map_or(text.len() - at, |close| close + 1);
                                continue;
                            }
                            _ => self.tag(&tag, &rest[end..], out),
                        }
                        at += end;
                    }
                }
                continue;
            }
            if !self.html.mark.is_empty() {
                if c.is_whitespace() {
                    at += c.len_utf8();
                    continue;
                }
                self.mark(out);
            }
            match c {
                '\\' => {
                    let Some(next) = rest[1..].chars().next() else {
                        if self.partial {
                            break Stop::Held;
                        }
                        out.push('\\');
                        break Stop::End;
                    };
                    match next {
                        // `\(` and `\[` would open math the person has turned off.
                        '(' if !self.rules.math => out.push('('),
                        '[' if !self.rules.math => out.push_str("&#91;"),
                        _ => {
                            out.push('\\');
                            out.push(next);
                        }
                    }
                    at += 1 + next.len_utf8();
                }
                '`' => {
                    let run = rest.bytes().take_while(|b| *b == b'`').count();
                    match closing_run(&rest[run..], run) {
                        Some(length) => {
                            let code = &rest[run..run + length];
                            let end = run * 2 + length;
                            match self.named(code) {
                                Some(file) => self.file(&file, out),
                                None => out.push_str(&rest[..end]),
                            }
                            at += end;
                        }
                        // Only code without spaces can still turn out to be a file.
                        None if self.partial && rest.len() < HOLD && !rest.contains(' ') => {
                            break Stop::Held;
                        }
                        None if self.partial => {
                            out.push_str(rest);
                            break Stop::End;
                        }
                        None => {
                            out.push_str(&rest[..run]);
                            at += run;
                        }
                    }
                }
                '$' => {
                    out.push_str(if self.rules.math { "$" } else { "\\$" });
                    at += 1;
                }
                '!' if self.partial && rest.len() == 1 => break Stop::Held,
                '!' if rest[1..].starts_with('[') => match read_link(&rest[1..]) {
                    Read::Link { label, href, end } => {
                        self.image(label, &href, out);
                        at += 1 + end;
                    }
                    Read::Unfinished if self.partial && rest.len() < HOLD => break Stop::Held,
                    _ => {
                        out.push('!');
                        at += 1;
                    }
                },
                '[' if rest.starts_with("[^") => match rest.find(']') {
                    Some(end) if end > 2 && !rest[..end].contains(char::is_whitespace) => {
                        self.note(&rest[2..end], out);
                        at += end + 1;
                    }
                    None if self.partial && rest.len() < 80 => break Stop::Held,
                    _ => {
                        out.push('[');
                        at += 1;
                    }
                },
                '[' if !self.nested => match read_link(rest) {
                    Read::Link { label, href, end } => {
                        let mut words = String::new();
                        self.nested = true;
                        let partial = std::mem::take(&mut self.partial);
                        self.write(label, &mut words);
                        (self.nested, self.partial) = (false, partial);
                        self.link(&words, &href, out);
                        at += end;
                    }
                    Read::Unfinished if self.partial && rest.len() < HOLD => break Stop::Held,
                    _ => {
                        out.push('[');
                        at += 1;
                    }
                },
                ':' if rest.starts_with(":codex-f") => match read_directive(rest) {
                    Some((label, attributes, end)) => {
                        self.directive(rest, label, attributes, out);
                        at += end;
                    }
                    None if self.partial && rest.len() < HOLD => break Stop::Held,
                    None => {
                        out.push(':');
                        at += 1;
                    }
                },
                '/' | 'h' | 't' if word && !self.nested => match self.word(rest, out) {
                    Some(0) => {
                        out.push(c);
                        at += 1;
                    }
                    Some(length) => at += length,
                    None => break Stop::Held,
                },
                _ => {
                    out.push(c);
                    at += c.len_utf8();
                }
            }
        };
        self.nested = was_nested;
        if let Some((href, start)) = anchor {
            let label = out.split_off(start);
            if !self.partial {
                self.html.anchor = Some((href, label + " "));
            }
        }
        stop
    }

    /// A bare address or absolute path. Returns its length, 0 when it is an ordinary word, or
    /// `None` to wait for the rest of it.
    fn word(&mut self, rest: &str, out: &mut String) -> Option<usize> {
        let end =
            rest.find(|c: char| c.is_whitespace() || matches!(c, '<' | '|')).unwrap_or(rest.len());
        let growing = self.partial && end == rest.len();
        let word = &rest[..end];
        let is_thread = links::is_thread_scheme(word);
        if word.starts_with('/') {
            if growing {
                return None;
            }
            let word =
                word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', '\'', '"', '*', '_']);
            let file = self.named(word).filter(|_| !word.contains('*'));
            let Some(file) = file.filter(|file| file.name().contains('.')) else { return Some(0) };
            self.file(&file, out);
            return Some(word.len());
        }
        if !is_thread && !word.starts_with("http://") && !word.starts_with("https://") {
            let may_be = growing && "t3-thread://".starts_with(word) && word.len() > 2;
            return (!may_be).then_some(0);
        }
        if growing && is_thread {
            return None;
        }
        let mut word =
            word.trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '"', '*', '_', '~']);
        while word.ends_with(')') && word.matches(')').count() > word.matches('(').count() {
            word = &word[..word.len() - 1];
        }
        if let Some(thread) = links::thread_link(word) {
            self.thread(thread, "", out);
        } else {
            out.push_str(word);
            if !growing {
                self.host(word);
            }
        }
        Some(word.len())
    }

    fn named(&self, text: &str) -> Option<FileLink> {
        paths::from_code(text).filter(|_| self.rules.files && !self.nested)
    }

    fn code(&mut self, code: &str, out: &mut String) {
        if let Some(file) = self.named(code) {
            return self.file(&file, out);
        }
        let ticks = if code.contains('`') { "``" } else { "`" };
        let pad = if code.starts_with('`') || code.ends_with('`') { " " } else { "" };
        out.extend([ticks, pad, code, pad, ticks]);
    }

    fn link(&mut self, words: &str, href: &str, out: &mut String) {
        if let Some((source, alt)) = only_image(words) {
            let placed = self.placed(&source);
            self.found.image_links.insert(placed.into_owned(), href.to_owned());
            return self.image(&alt, &source, out);
        }
        match links::read(href) {
            Written::File(_) if !self.rules.files => out.push_str(words),
            Written::File(file)
                if words.is_empty() || paths::names_file(&unmarked(words), &file) =>
            {
                self.file(&self.beside(file), out);
            }
            Written::File(file) => {
                push_link(out, words, &links::file_href(&self.beside(file), true));
            }
            Written::Thread(thread) => self.thread(thread, words, out),
            Written::Fragment => push_link(out, words, href),
            Written::Web => {
                self.host(href);
                push_link(out, if words.is_empty() { href } else { words }, href);
            }
            Written::Blocked => out.push_str(words),
        }
    }

    /// An image source, made absolute when it was written against the file's folder.
    fn placed<'s>(&self, source: &'s str) -> Cow<'s, str> {
        match links::image_source(source, self.rules.folder) {
            Some(PictureSource::Host { path, relative: true }) => Cow::Owned(
                paths::tidy(&path).replace('%', "%25").replace('#', "%23").replace('?', "%3F"),
            ),
            _ => Cow::Borrowed(source),
        }
    }

    fn beside(&self, mut file: FileLink) -> FileLink {
        if let Some(folder) = self.rules.folder {
            file.path = paths::tidy(&paths::join(folder, &file.path));
        }
        file
    }

    fn file(&mut self, file: &FileLink, out: &mut String) {
        let (name, path) =
            (file.name().to_owned(), paths::relative_to(&file.path, self.rules.root));
        let known = self.found.files.entry(name.clone()).or_default();
        if !known.iter().any(|known| known == path) {
            known.push(path.to_owned());
            if known.len() == 2 && self.found.clashing.insert(name.clone()) {
                self.found.new_clash = true;
            }
        }
        let mut label = escape(&name);
        if self.found.clashing.contains(&name) {
            let parent = path.trim_end_matches('/').rsplit(['/', '\\']).nth(1);
            if let Some(parent) = parent.filter(|parent| !parent.is_empty()) {
                label.push_str("\u{a0}\u{b7}\u{a0}");
                label.push_str(&escape(parent));
            }
        }
        if let Some(position) = file.position() {
            label.push_str("\u{a0}\u{b7}\u{a0}");
            label.push_str(&position);
        }
        push_link(out, &label, &links::file_href(file, false));
    }

    fn thread(&mut self, link: ThreadLink, words: &str, out: &mut String) {
        let known = (self.rules.threads)(&link);
        let words = if words.is_empty() { "Thread" } else { words };
        match &known {
            Some((thread, title)) => push_link(out, &escape(title), &links::thread_href(thread)),
            None => match &link.environment {
                Some(environment) => {
                    let thread = ThreadRef {
                        environment: environment.as_str().into(),
                        thread: link.thread.as_str().into(),
                    };
                    push_link(out, words, &links::thread_href(&thread));
                }
                None => out.push_str(words),
            },
        }
        if !self.found.threads.iter().any(|(seen, _)| *seen == link) {
            self.found.threads.push((link, known));
        }
    }

    fn image(&mut self, alt: &str, source: &str, out: &mut String) {
        if links::is_video(source) {
            let alt = if alt.trim().is_empty() { "Video" } else { alt };
            return self.link(alt, source, out);
        }
        let source = &*self.placed(source);
        if links::image_source(source, self.rules.root).is_none() {
            return out.push_str(alt);
        }
        if !self.found.images.iter().any(|known| known == source) {
            self.found.images.push(source.to_owned());
        }
        if self.in_table {
            // The renderer draws pictures only between paragraphs, so a cell gets a link that
            // the inline hook replaces with one.
            let alt = if alt.trim().is_empty() { "Image" } else { alt };
            return push_link(out, alt, &links::image_href(source));
        }
        out.push('!');
        push_link(out, alt, source);
    }

    fn note(&mut self, name: &str, out: &mut String) {
        if self.found.defined.as_ref().is_some_and(|defined| !defined.contains(name)) {
            out.push_str("\\[^");
            out.push_str(&escape(name));
            out.push(']');
            return;
        }
        let known = self.found.notes.iter().position(|note| note == name);
        let number = known.unwrap_or_else(|| {
            self.found.notes.push(name.to_owned());
            self.found.notes.len() - 1
        }) + 1;
        push_link(out, &raised(number), &format!("#fn-{number}"));
    }

    /// A Codex citation is a file and its line; a follow-up is only its words.
    fn directive(&mut self, text: &str, label: &str, attributes: &str, out: &mut String) {
        if !text.starts_with(":codex-file-citation") {
            return out.push_str(label);
        }
        let attribute = |name: &str| {
            let value = attributes.split_once(&format!("{name}=\""))?.1;
            value.split_once('"').map(|(value, _)| value)
        };
        if let Some(path) = attribute("path") {
            let line = attribute("line_range_start").and_then(|line| line.parse().ok());
            self.file(&FileLink { path: path.to_owned(), line, ..FileLink::default() }, out);
        }
    }

    fn host(&mut self, href: &str) {
        if let Some(host) = links::web_host(href)
            && !self.found.hosts.iter().any(|known| known == host)
        {
            self.found.hosts.push(host.to_owned());
        }
    }

    fn tag(&mut self, tag: &Tag<'_>, after: &str, out: &mut String) {
        let style = match &*tag.name {
            "b" | "strong" => "**",
            "i" | "em" | "cite" => "*",
            "s" | "del" | "strike" => "~~",
            _ => "",
        };
        if !style.is_empty() {
            if !tag.closing {
                self.mark(out);
                return out.push_str(style);
            }
            // A closing mark after a space would show as it is.
            let words = out.trim_end().len();
            let space = out.split_off(words);
            out.push_str(style);
            return out.push_str(&space);
        }
        let last = after.trim().is_empty();
        let gap = |out: &mut String| {
            if !out.trim().is_empty() && !out.ends_with("\n\n") && !after.trim().is_empty() {
                out.push_str("\n\n");
            }
        };
        match (&*tag.name, tag.closing) {
            ("br", _) if self.in_table => out.push(' '),
            ("br", _) if out.trim().is_empty() => {}
            ("br", _) if after.trim().is_empty() => out.push('\\'),
            ("br", _) => {
                out.push_str("\\\n");
                out.push_str(self.indent);
            }
            ("hr", _) => out.push_str("\n\n---\n\n"),
            ("img", _) => {
                if let Some(source) = tag.attribute("src") {
                    self.mark(out);
                    self.image(&escape(&tag.attribute("alt").unwrap_or_default()), &source, out);
                }
            }
            ("input", _) if tag.attribute("type").as_deref() == Some("checkbox") => {
                self.mark(out);
                out.push_str(if tag.attribute("checked").is_some() { "[x] " } else { "[ ] " });
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                gap(out);
                self.html.mark =
                    "######"[..usize::from(tag.name.as_bytes()[1] - b'0')].to_owned() + " ";
            }
            ("ul", false) => self.html.lists.push(None),
            ("ol", false) => self.html.lists.push(Some(0)),
            ("ul" | "ol", true) => {
                self.html.lists.pop();
                self.html.gap = last;
                gap(out);
            }
            ("li", false) => {
                if !out.trim().is_empty() {
                    out.push('\n');
                }
                let depth = self.html.lists.len().saturating_sub(1);
                let bullet = match self.html.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{number}. ")
                    }
                    _ => "- ".to_owned(),
                };
                self.html.mark = "   ".repeat(depth) + &bullet;
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li", true) => {
                self.html.mark.clear();
                if tag.name != "li" {
                    self.html.gap = last;
                    gap(out);
                }
            }
            (
                "p" | "div" | "center" | "section" | "article" | "blockquote" | "figure" | "header",
                closing,
            ) => {
                gap(out);
                self.html.gap = last && closing;
                let blocks = self.html.blocks;
                self.html.blocks = if closing { blocks.saturating_sub(1) } else { blocks + 1 };
            }
            _ => {}
        }
    }

    fn mark(&mut self, out: &mut String) {
        if !self.html.mark.is_empty() {
            out.push_str(&std::mem::take(&mut self.html.mark));
        }
    }
}

fn push_link(out: &mut String, words: &str, href: &str) {
    out.push('[');
    out.push_str(words);
    out.push_str("](<");
    out.extend(href.chars().filter(|c| !matches!(c, '<' | '>' | '\n')));
    out.push_str(">)");
}

/// The length up to a run of exactly `run` backticks.
fn closing_run(text: &str, run: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(next) = text[at..].find('`') {
        let start = at + next;
        let length = text[start..].bytes().take_while(|b| *b == b'`').count();
        if length == run {
            return Some(start);
        }
        at = start + length;
    }
    None
}

enum Read<'a> {
    Link { label: &'a str, href: String, end: usize },
    Unfinished,
    Not,
}

/// Reads `[words](destination "title")` at the start of `text`.
fn read_link(text: &str) -> Read<'_> {
    let bytes = text.as_bytes();
    let (mut depth, mut at) = (0, 0);
    let close = loop {
        match bytes.get(at) {
            None => return Read::Unfinished,
            Some(b'\\') => at += 1,
            Some(b'`') => {
                let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at += run - 1;
                if let Some(length) = closing_run(&text[at + 1..], run) {
                    at += length + run;
                }
            }
            Some(b'[') => depth += 1,
            Some(b']') => {
                depth -= 1;
                if depth == 0 {
                    break at;
                }
            }
            _ => {}
        }
        at += 1;
    };
    let label = &text[1..close];
    match bytes.get(close + 1) {
        None => return Read::Unfinished,
        Some(b'(') => {}
        _ => return Read::Not,
    }
    let start = close + 2;
    let inner = &text[start..];
    if let Some(angled) = inner.strip_prefix('<') {
        let Some(end) = angled.find('>') else { return Read::Unfinished };
        let Some(paren) = angled[end..].find(')') else { return Read::Unfinished };
        return Read::Link {
            label,
            href: unescape(&angled[..end]),
            end: start + 1 + end + paren + 1,
        };
    }
    let (mut depth, mut href_end, mut quote) = (0, None, None);
    let mut characters = inner.char_indices();
    while let Some((at, c)) = characters.next() {
        match c {
            _ if quote.is_some() => {
                if quote == Some(c) {
                    quote = None;
                }
            }
            '\\' => {
                characters.next();
            }
            '"' | '\'' if href_end.is_some() => quote = Some(c),
            c if c.is_whitespace() => href_end = href_end.or(Some(at)),
            '(' => depth += 1,
            ')' if depth == 0 => {
                let href = unescape(&inner[..href_end.unwrap_or(at)]);
                return Read::Link { label, href, end: start + at + 1 };
            }
            ')' => depth -= 1,
            // Words after a space that are not a title: this was never a link.
            _ if href_end.is_some() => return Read::Not,
            _ => {}
        }
    }
    Read::Unfinished
}

/// Reads `:name[label]{attributes}`.
fn read_directive(text: &str) -> Option<(&str, &str, usize)> {
    let open = text.find(['[', '{'])?;
    let (label, brace) = if text[open..].starts_with('[') {
        let close = open + text[open..].find(']')?;
        (&text[open + 1..close], close + 1)
    } else {
        ("", open)
    };
    let attributes = text[brace..].strip_prefix('{')?;
    let end = attributes.find('}')?;
    Some((label, &attributes[..end], brace + end + 2))
}

fn unescape(href: &str) -> String {
    let mut out = String::with_capacity(href.len());
    let mut characters = href.trim().chars().peekable();
    while let Some(c) = characters.next() {
        match characters.peek() {
            Some(next) if c == '\\' && next.is_ascii_punctuation() && *next != '\\' => {}
            _ => out.push(c),
        }
    }
    html::unescape(&out)
}

/// `![alt](<source>)` and nothing else.
fn only_image(words: &str) -> Option<(String, String)> {
    let Read::Link { label, href, end } = read_link(words.trim().strip_prefix('!')?) else {
        return None;
    };
    (end + 1 == words.trim().len()).then(|| (href, label.to_owned()))
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\`*_[]<>|~$&#!".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A label without its marks, to compare with a path.
fn unmarked(label: &str) -> String {
    let label = label.trim().trim_matches(|c| matches!(c, '`' | '*'));
    let mut out = String::with_capacity(label.len());
    let mut characters = label.chars().peekable();
    while let Some(c) = characters.next() {
        if c != '\\' || !characters.peek().is_some_and(char::is_ascii_punctuation) {
            out.push(c);
        }
    }
    out
}

fn raised(number: usize) -> String {
    let digits = [
        '\u{2070}', '\u{b9}', '\u{b2}', '\u{b3}', '\u{2074}', '\u{2075}', '\u{2076}', '\u{2077}',
        '\u{2078}', '\u{2079}',
    ];
    number.to_string().bytes().map(|b| digits[usize::from(b - b'0')]).collect()
}
