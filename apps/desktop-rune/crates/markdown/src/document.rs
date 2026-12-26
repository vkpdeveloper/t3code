//! A message as the parts it is drawn from. Each finished line is read once; only the last,
//! unfinished one is read again as it grows, so a long reply costs no more per frame than a
//! short one and what is already on screen keeps its identity.

use std::rc::Rc;

pub use lines::drawable;
use lines::{alert_kind, fence_info, floor, line_prefix, longest_run, may_be_mark, starts_block};

use crate::html::{self, Tag, Token};
use crate::inline::{Carried, Found, Rules, Stop, Writer, escape};

mod lines;

pub enum Part {
    Text(Piece),
    Details(Details),
    Alert(Alert),
}

/// How long a run gets before the next paragraph, heading or fence starts another. Finished runs
/// are not read or built again, so this bounds what a frame costs while a message grows.
const RUN: usize = 1200;

/// A run of plain Markdown for the renderer.
#[derive(Default)]
pub struct Piece {
    pub text: String,
    /// Changes whenever `text` did anything but grow.
    pub epoch: u64,
    pub fences: Rc<Vec<Fence>>,
    fence_count: usize,
    /// How much of `text` came from finished lines.
    settled: usize,
    /// The unfinished line as last drawn, and where it started.
    shown: Option<(usize, String)>,
}

pub struct Details {
    pub id: usize,
    pub summary: String,
    pub open: bool,
    pub body: Vec<Part>,
    closed: bool,
}

pub struct Alert {
    pub kind: AlertKind,
    pub body: Vec<Part>,
    closed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
    Insight,
}

/// A code block that names its file.
#[derive(Clone)]
pub struct Fence {
    index: usize,
    language: String,
    first_line: Option<String>,
    title: String,
}

/// The file a code block was given in its opening line, if any.
pub fn title<'a>(
    fences: &'a [Fence],
    index: usize,
    language: Option<&str>,
    source: &str,
) -> Option<&'a str> {
    let language = language.unwrap_or_default();
    let line = source.lines().next().unwrap_or_default();
    let starts = |fence: &&Fence| {
        fence.language == language && fence.first_line.as_ref().is_none_or(|first| line == first)
    };
    let mut same = fences.iter().filter(starts);
    let first = same.clone().next();
    same.find(|fence| fence.index == index).or(first).map(|fence| &*fence.title)
}

enum Mode {
    Text,
    Fence { mark: char, length: usize, quoted: bool, first: bool, titled: bool },
    Math(&'static str),
    Html(Kind, String),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Tag,
    Comment,
    Summary,
    Table,
    Pre,
    Dropped(&'static str),
}

impl Kind {
    fn end(self) -> &'static str {
        match self {
            Kind::Tag => ">",
            Kind::Comment => "-->",
            Kind::Summary => "</summary",
            Kind::Table => "</table",
            Kind::Pre => "</pre",
            Kind::Dropped(end) => end,
        }
    }
}

pub struct Doc {
    pub parts: Vec<Part>,
    pub found: Found,
    /// Footnotes by name, in the order they are defined.
    pub notes: Vec<(String, String)>,
    raw: String,
    /// How much of `raw` is finished lines.
    read: usize,
    mode: Mode,
    html: Carried,
    list: bool,
    blank: bool,
    note: bool,
    finished: bool,
    stamp: u64,
    epoch: u64,
    details: usize,
    /// Addresses of `[name]` links, which the renderer looks up within one run.
    addresses: Vec<String>,
}

impl Default for Doc {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            found: Found::default(),
            notes: Vec::new(),
            raw: String::new(),
            read: 0,
            mode: Mode::Text,
            html: Carried::default(),
            list: false,
            blank: true,
            note: false,
            finished: false,
            stamp: 0,
            epoch: 0,
            details: 0,
            addresses: Vec::new(),
        }
    }
}

impl Doc {
    /// Takes the message as it is now. `stamp` changes when `rules` do. Returns whether anything
    /// changed.
    pub fn update(&mut self, text: &str, streaming: bool, rules: &Rules<'_>, stamp: u64) -> bool {
        let grew = text.len() > self.raw.len();
        let known = self.stamp == stamp
            && text.starts_with(&*self.raw)
            && !(self.finished && grew)
            && self.found.threads.iter().all(|(link, thread)| (rules.threads)(link) == *thread);
        if known && !grew && (streaming || self.finished) && self.epoch > 0 {
            return false;
        }
        if !known || self.epoch == 0 {
            self.stamp = stamp;
            self.restart(Found::default());
        }
        self.raw.push_str(&text[self.raw.len()..]);
        self.advance(streaming, rules);
        if self.found.new_clash {
            let clashing = std::mem::take(&mut self.found.clashing);
            self.reread(Found { clashing, ..Found::default() }, streaming, rules);
        }
        if !streaming && self.found.defined.is_none() {
            let defined = |name: &String| self.notes.iter().any(|(note, _)| note == name);
            if !self.found.notes.iter().all(defined) {
                let clashing = std::mem::take(&mut self.found.clashing);
                let defined = Some(self.notes.iter().map(|(name, _)| name.clone()).collect());
                self.reread(Found { clashing, defined, ..Found::default() }, streaming, rules);
            }
        }
        true
    }

    fn reread(&mut self, found: Found, streaming: bool, rules: &Rules<'_>) {
        let raw = std::mem::take(&mut self.raw);
        self.restart(found);
        self.raw = raw;
        self.advance(streaming, rules);
    }

    fn restart(&mut self, found: Found) {
        *self = Self { found, stamp: self.stamp, epoch: self.epoch + 1, ..Self::default() };
    }

    fn advance(&mut self, streaming: bool, rules: &Rules<'_>) {
        if let Some(Part::Text(piece)) = tail(&mut self.parts).last_mut() {
            piece.shown = Some((piece.settled, piece.text.split_off(piece.settled)));
        }
        let raw = std::mem::take(&mut self.raw);
        while let Some(length) = raw[self.read..].find('\n') {
            let line = &raw[self.read..self.read + length];
            self.read += length + 1;
            self.line(line.trim_end_matches('\r'), false, rules);
        }
        let rest = &raw[self.read..];
        if streaming {
            let html = self.html.clone();
            self.line(rest, true, rules);
            self.html = html;
        } else {
            self.line(rest, false, rules);
            self.finish(rules);
            self.read = raw.len();
            self.finished = true;
        }
        self.raw = raw;
        check(&mut self.parts, &mut self.epoch);
    }

    /// Shows what the text never closed.
    fn finish(&mut self, rules: &Rules<'_>) {
        match std::mem::replace(&mut self.mode, Mode::Text) {
            Mode::Html(Kind::Tag, text) => self.emit(&escape(text.trim()), false),
            Mode::Html(kind, text) if !matches!(kind, Kind::Comment | Kind::Dropped(_)) => {
                self.block(kind, &text, rules);
            }
            _ => {}
        }
    }

    fn piece(&mut self) -> &mut Piece {
        let epoch = self.epoch;
        let parts = tail(&mut self.parts);
        if !matches!(parts.last(), Some(Part::Text(_))) {
            parts.push(Part::Text(Piece { epoch, ..Piece::default() }));
        }
        match parts.last_mut() {
            Some(Part::Text(piece)) => piece,
            _ => unreachable!("a piece was just added"),
        }
    }

    fn emit(&mut self, text: &str, partial: bool) {
        if text.is_empty() {
            return;
        }
        let piece = self.piece();
        piece.text.push_str(text);
        if !partial {
            piece.text.push('\n');
            piece.settled = piece.text.len();
        }
    }

    /// Ends a run that got long. Only called where nothing before can change how the rest reads.
    fn cut(&mut self) {
        let parts = tail(&mut self.parts);
        if !matches!(parts.last(), Some(Part::Text(piece)) if piece.settled > RUN) {
            return;
        }
        let text = self.addresses.iter().map(|line| format!("{line}\n")).collect::<String>();
        let settled = text.len();
        parts.push(Part::Text(Piece { epoch: self.epoch, text, settled, ..Piece::default() }));
    }

    /// Makes sure the next line starts a new paragraph.
    fn part_paragraph(&mut self) {
        let piece = self.piece();
        if !piece.text.is_empty() && !piece.text.ends_with("\n\n") {
            let missing = if piece.text.ends_with('\n') { "\n" } else { "\n\n" };
            piece.text.push_str(missing);
            piece.settled = piece.text.len();
        }
    }

    fn line(&mut self, line: &str, partial: bool, rules: &Rules<'_>) {
        let line = match last_alert(&mut self.parts) {
            Some(alert) if alert.kind == AlertKind::Insight => {
                let ruled = line.trim().trim_matches('`');
                if ruled.starts_with('\u{2500}') {
                    alert.closed = !partial;
                    return;
                }
                if partial && matches!(line.trim(), "`" | "") {
                    return;
                }
                line
            }
            Some(alert) => match line.trim_start().strip_prefix('>') {
                Some(inner) => inner.strip_prefix(' ').unwrap_or(inner),
                None if partial => return,
                None if line.trim().is_empty()
                    || line.starts_with(['#', '-', '*', '|', '`', '<', '~']) =>
                {
                    alert.closed = true;
                    self.mode = Mode::Text;
                    line
                }
                None => line,
            },
            None => line,
        };
        match &mut self.mode {
            Mode::Text => self.text_line(line, partial, rules),
            Mode::Fence { mark, length, quoted, first, titled } => {
                let inner =
                    line.trim_start_matches(|c: char| c.is_whitespace() || (*quoted && c == '>'));
                if *quoted && !partial && !line.trim_start().starts_with('>') {
                    self.mode = Mode::Text;
                    return self.text_line(line, partial, rules);
                }
                let run = inner.chars().take_while(|c| c == mark).count();
                let only_marks = inner.trim_end().len() == run;
                if partial && only_marks && (run > 0 || inner.is_empty()) {
                    return;
                }
                let first_line = std::mem::take(first) && *titled && !partial;
                let closes = only_marks && run >= *length;
                if closes {
                    self.mode = Mode::Text;
                }
                if first_line && let Some(fence) = Rc::make_mut(&mut self.piece().fences).last_mut()
                {
                    fence.first_line =
                        Some(if closes { String::new() } else { line.trim_end().to_owned() });
                }
                if line.is_empty() && !partial {
                    self.emit_blank()
                } else {
                    self.emit(line, partial)
                }
            }
            Mode::Math(end) => {
                if !partial && line.contains(*end) {
                    self.mode = Mode::Text;
                }
                if line.is_empty() && !partial {
                    self.emit_blank()
                } else {
                    self.emit(line, partial)
                }
            }
            Mode::Html(kind, text) => {
                if partial {
                    return;
                }
                let kind = *kind;
                let from = floor(text, text.len().saturating_sub(10));
                text.push_str(line);
                text.push('\n');
                let Some(end) = text[from..].to_ascii_lowercase().find(kind.end()) else { return };
                let mut text = std::mem::take(text);
                self.mode = Mode::Text;
                let end = from + end;
                if matches!(kind, Kind::Tag | Kind::Comment) {
                    text.truncate(text.trim_end().len());
                    return self.text_line(&text.replace('\n', " "), false, rules);
                }
                let rest = text[end..].find('>').map_or(text.len(), |close| end + close + 1);
                self.block(kind, &text[..end], rules);
                if !text[rest..].trim().is_empty() {
                    self.text_line(text[rest..].trim(), false, rules);
                }
            }
        }
    }

    fn emit_blank(&mut self) {
        let piece = self.piece();
        piece.text.push('\n');
        piece.settled = piece.text.len();
    }

    fn text_line(&mut self, line: &str, partial: bool, rules: &Rules<'_>) {
        let was_blank = self.blank;
        if line.trim().is_empty() {
            if !partial {
                self.blank = true;
                self.emit_blank();
            }
            return;
        }
        let in_html = self.html.is_open();
        let indented = line.starts_with("    ") || line.starts_with('\t');
        if self.note && (line.starts_with("  ") || line.starts_with('\t')) {
            if !partial {
                self.note_text(line.trim(), rules);
            }
            return;
        }
        if indented && was_blank && !self.list && !in_html {
            return self.emit(line, partial);
        }
        let (length, quoted, marked) = line_prefix(line);
        let (mut prefix, content) = line.split_at(length);
        if partial && may_be_mark(content) {
            return;
        }
        if !partial {
            self.blank = false;
            self.note = false;
            self.list = marked || (self.list && (!was_blank || line.starts_with(' ')));
        }

        if let Some(rest) = content.strip_prefix("[^")
            && let Some((name, text)) = rest.split_once("]:")
            && !name.contains(char::is_whitespace)
        {
            if !partial {
                self.notes.push((name.to_owned(), String::new()));
                self.note = true;
                self.note_text(text.trim(), rules);
            }
            return;
        }
        // The address behind a `[name]`, which the renderer resolves itself.
        if content.starts_with('[')
            && content.find("]:").is_some_and(|end| !content[..end].contains(['(', '`']))
        {
            if !partial {
                self.emit(line, false);
                address(&mut self.parts, line.trim(), true);
                self.addresses.push(line.trim().to_owned());
            }
            return;
        }
        if was_blank
            && !in_html
            && length == 0
            && content.starts_with(|c: char| c.is_alphabetic() || c == '#' || c == '`')
        {
            self.cut();
        }
        if quoted && let Some((kind, after)) = alert_kind(content) {
            if !partial {
                self.part_paragraph();
                tail(&mut self.parts).push(Part::Alert(Alert {
                    kind,
                    body: Vec::new(),
                    closed: false,
                }));
                if !after.trim().is_empty() {
                    self.text_line(after.trim(), false, rules);
                }
            }
            return;
        }
        if content.trim_start_matches('`').starts_with("\u{2605} Insight") {
            if !partial {
                let alert = Alert { kind: AlertKind::Insight, body: Vec::new(), closed: false };
                tail(&mut self.parts).push(Part::Alert(alert));
            }
            return;
        }
        for mark in ['`', '~'] {
            let run = content.chars().take_while(|c| *c == mark).count();
            if run >= 3 && !(mark == '`' && content[run..].contains('`')) {
                if !partial {
                    self.open_fence(prefix, mark, run, content[run..].trim(), quoted, rules);
                }
                return;
            }
        }
        if rules.math {
            for (open, end) in [("$$", "$$"), ("\\[", "\\]")] {
                if content.starts_with(open) && !content[2..].contains(end) {
                    if !partial {
                        self.mode = Mode::Math(end);
                    }
                    return self.emit(line, partial);
                }
            }
        }

        if content.starts_with('<') && !quoted && !marked {
            prefix = "";
            if starts_block(content) && !partial {
                self.part_paragraph();
            }
        } else if in_html {
            prefix = "";
        }
        let indent: String = prefix.chars().map(|c| if c == '>' { '>' } else { ' ' }).collect();
        let mut out = String::new();
        let mut writer = Writer {
            rules,
            found: &mut self.found,
            html: &mut self.html,
            partial,
            in_table: content.starts_with('|'),
            indent: &indent,
            nested: false,
        };
        let stop = writer.write(content, &mut out);
        let written = if out.trim().is_empty() { String::new() } else { format!("{prefix}{out}") };
        match stop {
            Stop::End => {
                self.emit(&written, partial);
                if std::mem::take(&mut self.html.gap) && !partial {
                    self.part_paragraph();
                }
            }
            Stop::Held => self.emit(&written, true),
            Stop::Block(..) | Stop::Open(_) if partial => self.emit(&written, true),
            Stop::Block(tag, after) => {
                self.emit(&written, false);
                self.tag(&tag, after, rules);
            }
            Stop::Open(rest) => {
                self.emit(&written, false);
                let kind = if rest.starts_with("<!--") { Kind::Comment } else { Kind::Tag };
                self.mode = Mode::Html(kind, format!("{rest}\n"));
            }
        }
    }

    fn note_text(&mut self, text: &str, rules: &Rules<'_>) {
        let Some((_, note)) = self.notes.last_mut() else { return };
        if !note.is_empty() {
            note.push('\n');
        }
        let mut writer = Writer {
            rules,
            found: &mut self.found,
            html: &mut Carried::default(),
            partial: false,
            in_table: false,
            indent: "",
            nested: false,
        };
        writer.write(text, note);
    }

    fn open_fence(
        &mut self,
        prefix: &str,
        mark: char,
        length: usize,
        info: &str,
        quoted: bool,
        rules: &Rules<'_>,
    ) {
        let (mut language, title) = fence_info(info);
        // The renderer draws these as formulas whether or not math is on.
        if !rules.math && ["math", "latex"].iter().any(|math| language.eq_ignore_ascii_case(math)) {
            language = "tex".to_owned();
        }
        let is_diff = ["diff", "patch"].iter().any(|diff| language.eq_ignore_ascii_case(diff));
        let titled = title.is_some();
        let piece = self.piece();
        let index = piece.fence_count;
        if !is_diff {
            piece.fence_count += 1;
        }
        if let Some(title) = title {
            Rc::make_mut(&mut piece.fences).push(Fence {
                index,
                language: language.clone(),
                first_line: None,
                title,
            });
        }
        let marks = String::from(mark).repeat(length);
        self.emit(&format!("{prefix}{marks}{language}"), false);
        self.mode = Mode::Fence { mark, length, quoted, first: true, titled };
    }

    fn tag(&mut self, tag: &Tag<'_>, after: &str, rules: &Rules<'_>) {
        let kind = match (&*tag.name, tag.closing) {
            ("details", false) => {
                self.part_paragraph();
                let id = self.details;
                self.details += 1;
                let open = tag.attribute("open").is_some();
                let details =
                    Details { id, summary: String::new(), open, body: Vec::new(), closed: false };
                tail(&mut self.parts).push(Part::Details(details));
                None
            }
            ("details", true) => {
                close_details(&mut self.parts);
                None
            }
            ("summary", false) => Some(Kind::Summary),
            ("table", false) => Some(Kind::Table),
            ("pre", false) => Some(Kind::Pre),
            ("script", false) => Some(Kind::Dropped("</script")),
            ("style", false) => Some(Kind::Dropped("</style")),
            ("svg", false) => Some(Kind::Dropped("</svg")),
            _ => None,
        };
        if let Some(kind) = kind {
            self.mode = Mode::Html(kind, String::new());
            self.line(after, false, rules);
        } else if !after.trim().is_empty() {
            self.text_line(after.trim(), false, rules);
        }
    }

    /// Turns the inside of an element that is read whole into Markdown.
    fn block(&mut self, kind: Kind, inner: &str, rules: &Rules<'_>) {
        match kind {
            Kind::Summary => {
                let summary = self.words(inner, false, rules);
                if let Some(details) = last_details(&mut self.parts) {
                    details.summary = summary;
                }
            }
            Kind::Table => {
                let mut rows = html::table_rows(inner);
                if rows.is_empty() {
                    return;
                }
                self.part_paragraph();
                let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
                let has_header = rows[0].iter().any(|cell| cell.header);
                if !has_header {
                    rows.insert(0, Vec::new());
                }
                for (index, row) in rows.iter().enumerate() {
                    let mut line = String::from("|");
                    for column in 0..columns {
                        let cell = row.get(column).map(|cell| self.words(&cell.html, true, rules));
                        line.push_str(&format!(" {} |", cell.unwrap_or_default()));
                    }
                    self.emit(&line, false);
                    if index == 0 {
                        self.emit(&format!("|{}", " --- |".repeat(columns)), false);
                    }
                }
                self.emit_blank();
            }
            Kind::Pre => {
                let (mut code, mut language) = (String::new(), String::new());
                let mut rest = inner;
                while let Some(at) = rest.find('<') {
                    code.push_str(&rest[..at]);
                    rest = &rest[at..];
                    let end = match html::token(rest) {
                        Token::Tag(tag) => {
                            let class = tag.attribute("class").unwrap_or_default();
                            let name =
                                class.split(' ').find_map(|class| class.strip_prefix("language-"));
                            language = name.map_or(language, str::to_owned);
                            tag.end
                        }
                        Token::Comment(end) => end,
                        _ => {
                            code.push('<');
                            1
                        }
                    };
                    rest = &rest[end..];
                }
                code.push_str(rest);
                self.part_paragraph();
                let code = html::unescape(code.trim_matches('\n'));
                let marks = "`".repeat(longest_run(&code).max(2) + 1);
                self.piece().fence_count += 1;
                self.emit(&format!("{marks}{language}\n{code}\n{marks}\n"), false);
            }
            Kind::Tag | Kind::Comment | Kind::Dropped(_) => {}
        }
    }

    /// Rewrites HTML that has to fit on one line.
    fn words(&mut self, html: &str, in_table: bool, rules: &Rules<'_>) -> String {
        let html = html.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut out = String::new();
        let mut writer = Writer {
            rules,
            found: &mut self.found,
            html: &mut Carried::default(),
            partial: false,
            in_table,
            indent: "",
            nested: false,
        };
        let mut rest = &*html;
        while let Stop::Block(_, after) = writer.write(rest, &mut out) {
            rest = after;
        }
        let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
        if in_table {
            words.replace('|', "\\|")
        } else {
            words.trim_start_matches(['#', ' ']).to_owned()
        }
    }
}

/// The parts the next line belongs to.
fn tail(parts: &mut Vec<Part>) -> &mut Vec<Part> {
    let inside = match parts.last() {
        Some(Part::Details(details)) => !details.closed,
        Some(Part::Alert(alert)) => !alert.closed,
        _ => false,
    };
    if !inside {
        return parts;
    }
    match parts.last_mut() {
        Some(Part::Details(details)) => tail(&mut details.body),
        Some(Part::Alert(alert)) => tail(&mut alert.body),
        _ => unreachable!("only these hold parts"),
    }
}

/// Hands a `[name]: address` line to the finished runs that mention the name. `growing` when the
/// last of `parts` is the run the line itself goes to.
fn address(parts: &mut [Part], line: &str, growing: bool) {
    let Some(name) = line.split_inclusive(']').next() else { return };
    let last = parts.len().saturating_sub(1);
    for (index, part) in parts.iter_mut().enumerate() {
        match part {
            Part::Text(piece) if !(growing && index == last) && piece.text.contains(name) => {
                piece.text.push_str(&format!("\n{line}\n"));
                piece.settled = piece.text.len();
            }
            Part::Text(_) => {}
            Part::Details(details) => address(&mut details.body, line, growing && index == last),
            Part::Alert(alert) => address(&mut alert.body, line, growing && index == last),
        }
    }
}

fn last_alert(parts: &mut [Part]) -> Option<&mut Alert> {
    match parts.last_mut()? {
        Part::Details(details) if !details.closed => last_alert(&mut details.body),
        Part::Alert(alert) if !alert.closed => Some(alert),
        _ => None,
    }
}

fn last_details(parts: &mut [Part]) -> Option<&mut Details> {
    match parts.last_mut()? {
        Part::Details(details) if !details.closed => {
            let nested = matches!(details.body.last(), Some(Part::Details(inner)) if !inner.closed);
            if nested { last_details(&mut details.body) } else { Some(details) }
        }
        Part::Alert(alert) if !alert.closed => last_details(&mut alert.body),
        _ => None,
    }
}

fn close_details(parts: &mut [Part]) {
    if let Some(details) = last_details(parts) {
        details.closed = true;
    }
}

/// Gives a piece whose unfinished line changed, rather than grew, a new epoch.
fn check(parts: &mut [Part], epoch: &mut u64) {
    for part in parts {
        match part {
            Part::Text(piece) => {
                if let Some((start, shown)) = piece.shown.take()
                    && !piece.text[start..].starts_with(&*shown)
                {
                    *epoch += 1;
                    piece.epoch = *epoch;
                }
            }
            Part::Details(details) => check(&mut details.body, epoch),
            Part::Alert(alert) => check(&mut alert.body, epoch),
        }
    }
}

#[cfg(test)]
mod tests;
