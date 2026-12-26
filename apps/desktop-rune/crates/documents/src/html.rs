//! Enough HTML for books and notebook outputs: words, headings, lists, tables and pictures.
//!
//! The source is read leniently into a small tree. Scripts, styles, forms and anything that
//! would load from elsewhere are left out.

use std::borrow::Cow;

use quick_xml::escape::resolve_html5_entity;
use rune::Align;

use crate::flow::{Block, Look, Paragraph, Shift, Table, TableCell, heading_size};
use crate::picture::Picture;

/// Deeper than any page nests; the rest is read at this depth.
const DEPTH: usize = 200;
const NODES: usize = 400_000;
const STEP: f32 = 24.0;

pub enum Node {
    Text(String),
    Element(Element),
}

#[derive(Default)]
pub struct Element {
    pub name: String,
    attributes: Vec<(String, String)>,
    children: Vec<Node>,
}

impl Element {
    fn get(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    pub fn find(&self, name: &str) -> Option<&Element> {
        self.elements().find_map(
            |child| {
                if child.name == name { Some(child) } else { child.find(name) }
            },
        )
    }

    pub fn remove_links(&mut self) {
        self.attributes.retain(|(name, _)| name != "href");
        for child in &mut self.children {
            if let Node::Element(element) = child {
                element.remove_links();
            }
        }
    }

    fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|child| match child {
            Node::Element(element) => Some(element),
            Node::Text(_) => None,
        })
    }
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_hidden(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "head"
            | "title"
            | "template"
            | "noscript"
            | "iframe"
            | "object"
            | "audio"
            | "video"
            | "select"
            | "textarea"
            | "button"
            | "input"
            | "canvas"
            | "math"
    )
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "body"
            | "center"
            | "dd"
            | "details"
            | "div"
            | "dl"
            | "dt"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "html"
            | "li"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "summary"
            | "table"
            | "ul"
    )
}

/// Whether an open `open` ends where `next` begins.
fn ends(open: &str, next: &str) -> bool {
    match open {
        "p" => is_block(next),
        "li" => next == "li",
        "dt" | "dd" => matches!(next, "dt" | "dd"),
        "td" | "th" => matches!(next, "td" | "th" | "tr" | "tbody" | "tfoot"),
        "tr" => matches!(next, "tr" | "tbody" | "tfoot"),
        "thead" | "tbody" => matches!(next, "tbody" | "tfoot"),
        _ => false,
    }
}

fn unescape(text: &str) -> Cow<'_, str> {
    if !text.contains('&') {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.bytes().take(40).position(|byte| byte == b';');
        let named = end.and_then(|end| Some((end, entity(&rest[1..end])?)));
        match named {
            Some((end, text)) => {
                out.push_str(&text);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out.into()
}

fn entity(name: &str) -> Option<Cow<'static, str>> {
    let Some(number) = name.strip_prefix('#') else {
        return resolve_html5_entity(name).map(Cow::Borrowed);
    };
    let code = match number.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => number.parse(),
    };
    char::from_u32(code.ok()?).filter(|c| *c != '\0').map(|c| c.to_string().into())
}

/// Reads a page into a tree. Nothing in it is an error.
pub fn parse(source: &str) -> Element {
    let mut stack = vec![Element::default()];
    let mut nodes = 0;
    let mut rest = source;
    fn close(stack: &mut Vec<Element>) {
        if stack.len() > 1
            && let Some(done) = stack.pop()
        {
            stack.last_mut().expect("the root stays").children.push(Node::Element(done));
        }
    }
    while !rest.is_empty() && nodes < NODES {
        nodes += 1;
        let at = rest.find('<').unwrap_or(rest.len());
        if at > 0 {
            let words = unescape(&rest[..at]).into_owned();
            stack.last_mut().expect("the root stays").children.push(Node::Text(words));
            rest = &rest[at..];
            continue;
        }
        let skip = |to: &str| rest.find(to).map_or("", |at| &rest[at + to.len()..]);
        if rest.starts_with("<!--") {
            rest = skip("-->");
        } else if let Some(data) = rest.strip_prefix("<![CDATA[") {
            let end = data.find("]]>").unwrap_or(data.len());
            let words = data[..end].to_owned();
            stack.last_mut().expect("the root stays").children.push(Node::Text(words));
            rest = data[end..].strip_prefix("]]>").unwrap_or("");
        } else if rest.starts_with("<!") || rest.starts_with("<?") {
            rest = skip(">");
        } else if let Some(tag) = rest.strip_prefix("</") {
            let end = tag.find('>').unwrap_or(tag.len());
            let name = local(tag[..end].trim());
            rest = tag.get(end + 1..).unwrap_or("");
            if let Some(open) = stack.iter().skip(1).rposition(|element| element.name == name) {
                while stack.len() > open + 1 {
                    close(&mut stack);
                }
            }
        } else if rest[1..].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let (element, empty, after) = tag(&rest[1..]);
            rest = after;
            while stack.last().is_some_and(|open| ends(&open.name, &element.name)) {
                close(&mut stack);
            }
            // What these hold is not markup.
            if matches!(element.name.as_str(), "script" | "style") && !empty {
                let end = format!("</{}", element.name);
                let end = rest.to_ascii_lowercase().find(&end);
                rest = end.map_or("", |end| &rest[end..]);
                rest = rest.find('>').map_or("", |end| &rest[end + 1..]);
                continue;
            }
            let leaf = empty || is_void(&element.name) || stack.len() > DEPTH;
            stack.push(element);
            if leaf {
                close(&mut stack);
            }
        } else {
            stack.last_mut().expect("the root stays").children.push(Node::Text("<".into()));
            rest = &rest[1..];
        }
    }
    while stack.len() > 1 {
        close(&mut stack);
    }
    stack.pop().unwrap_or_default()
}

fn local(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

/// Reads one opening tag, after its `<`. Returns whether it closed itself, and what follows.
fn tag(source: &str) -> (Element, bool, &str) {
    let named = |c: char| c.is_whitespace() || matches!(c, '>' | '/' | '=');
    let end = source.find(named).unwrap_or(source.len());
    let mut element = Element { name: local(&source[..end]), ..Element::default() };
    let mut rest = &source[end..];
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return (element, false, "");
        }
        if let Some(after) = rest.strip_prefix('>') {
            return (element, false, after);
        }
        if let Some(after) = rest.strip_prefix("/>") {
            return (element, true, after);
        }
        if let Some(after) = rest.strip_prefix(['/', '=']) {
            rest = after;
            continue;
        }
        let end = rest.find(named).unwrap_or(rest.len());
        let name = local(&rest[..end]);
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            (value, rest) = match after.chars().next() {
                Some(quote @ ('"' | '\'')) => {
                    let inside = &after[1..];
                    let end = inside.find(quote).unwrap_or(inside.len());
                    (&inside[..end], inside.get(end + 1..).unwrap_or(""))
                }
                _ => {
                    let end = after.find(|c: char| c.is_whitespace() || c == '>');
                    after.split_at(end.unwrap_or(after.len()))
                }
            };
        }
        element.attributes.push((name, unescape(value).into_owned()));
    }
}

/// A page's content as blocks. `picture` finds an image by the address the page gives it.
pub fn blocks(
    page: &Element,
    size: f32,
    picture: &mut dyn FnMut(&str) -> Option<Picture>,
) -> Vec<Block> {
    let mut writer = Writer { size, picture, blocks: Vec::new(), next: Paragraph::default() };
    writer.next = writer.paragraph(&Place::default());
    writer.children(page, &Place::default());
    writer.flush();
    writer.blocks
}

/// The first words in a page's own first heading.
pub fn heading(page: &Element) -> Option<String> {
    let found = ["h1", "h2", "h3"].into_iter().find_map(|name| page.find(name))?;
    let mut text = String::new();
    gather(found, &mut text);
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// What surrounding elements say about the words inside them.
#[derive(Clone, Default)]
struct Place {
    look: Look,
    link: Option<String>,
    align: Align,
    left: f32,
    heading: u8,
    exact: bool,
    tight: bool,
}

struct Writer<'a> {
    size: f32,
    picture: &'a mut dyn FnMut(&str) -> Option<Picture>,
    blocks: Vec<Block>,
    /// The paragraph being filled.
    next: Paragraph,
}

impl Writer<'_> {
    fn paragraph(&self, place: &Place) -> Paragraph {
        let heading = place.heading > 0;
        Paragraph {
            size: if heading { heading_size(place.heading, self.size) } else { self.size },
            line: if heading { 1.3 } else { 1.6 },
            align: place.align,
            left: place.left,
            before: if heading && !self.blocks.is_empty() { 12.0 } else { 0.0 },
            after: if place.tight { 3.0 } else { 10.0 },
            heading: place.heading,
            weight: if heading { 600.0 } else { 400.0 },
            ..Paragraph::default()
        }
    }

    fn flush(&mut self) {
        let mut done = std::mem::take(&mut self.next);
        if done.words.is_blank() {
            // A bullet waits for the words of its item.
            self.next.marker = done.marker;
            return;
        }
        let kept = done.words.text.trim_end().len();
        done.words.text.truncate(kept);
        done.words.looks.retain_mut(|(range, _)| clip(range, kept));
        done.words.links.retain_mut(|(range, _)| clip(range, kept));
        self.blocks.push(Block::Paragraph(Box::new(done)));
    }

    /// Ends the paragraph being filled and starts one for `place`.
    fn start(&mut self, place: &Place) {
        self.flush();
        let marker = self.next.marker.take();
        self.next = Paragraph { marker, ..self.paragraph(place) };
    }

    fn children(&mut self, element: &Element, place: &Place) {
        for child in &element.children {
            match child {
                Node::Text(text) => self.words(text, place),
                Node::Element(element) => self.element(element, place),
            }
        }
    }

    fn words(&mut self, text: &str, place: &Place) {
        let words = &mut self.next.words;
        if place.exact {
            return words.push(text, &place.look, place.link.as_deref());
        }
        let mut spaced = words.text.is_empty() || words.text.ends_with([' ', '\n']);
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_ascii_whitespace() {
                if !spaced {
                    out.push(' ');
                }
                spaced = true;
            } else {
                out.push(c);
                spaced = false;
            }
        }
        words.push(&out, &place.look, place.link.as_deref());
    }

    fn element(&mut self, element: &Element, place: &Place) {
        let name = element.name.as_str();
        if is_hidden(name) || element.get("hidden").is_some() {
            return;
        }
        let mut inner = place.clone();
        style(element, &mut inner);
        match name {
            "br" => return self.next.words.push("\n", &place.look, None),
            "hr" => {
                self.start(place);
                return self.blocks.push(Block::Rule);
            }
            "img" | "image" => return self.image(element, place),
            "table" => {
                self.start(place);
                let table = self.table(element);
                return self.blocks.extend(table.map(Block::Table));
            }
            "pre" => {
                self.start(place);
                let mut text = String::new();
                gather(element, &mut text);
                let text = text.trim_matches('\n').to_owned();
                if !text.is_empty() {
                    self.blocks.push(Block::Code { text, left: place.left });
                }
                return;
            }
            "blockquote" => {
                self.start(place);
                let mut writer = Writer {
                    size: self.size,
                    picture: &mut *self.picture,
                    blocks: Vec::new(),
                    next: Paragraph::default(),
                };
                let place = Place { left: 0.0, ..inner };
                writer.start(&place);
                writer.children(element, &place);
                writer.flush();
                let quoted = writer.blocks;
                return self.blocks.push(Block::Quote(quoted));
            }
            "ul" | "ol" => {
                self.start(place);
                inner.left += STEP;
                inner.tight = true;
                let first = element.get("start").and_then(|start| start.parse::<i64>().ok());
                let mut number = first.unwrap_or(1);
                for item in element.elements() {
                    self.start(&inner);
                    if item.name == "li" {
                        self.next.marker = Some(match name {
                            "ol" => format!("{number}."),
                            _ => "•".into(),
                        });
                        number = number.saturating_add(1);
                    }
                    self.children(item, &inner);
                    self.start(&inner);
                    self.next.marker = None;
                }
                return self.start(place);
            }
            "b" | "strong" | "th" | "dt" => inner.look.bold = true,
            "i" | "em" | "cite" | "dfn" | "var" => inner.look.italic = true,
            "u" | "ins" => inner.look.underline = true,
            "s" | "strike" | "del" => inner.look.strike = true,
            "sup" => inner.look.shift = Shift::Up,
            "sub" => inner.look.shift = Shift::Down,
            "code" | "kbd" | "samp" | "tt" => (inner.look.mono, inner.look.code) = (true, true),
            "a" => inner.link = element.get("href").map(str::to_owned),
            "center" => inner.align = Align::Center,
            "dd" => inner.left += STEP,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => inner.heading = name.as_bytes()[1] - b'0',
            _ => {}
        }
        if is_block(name) {
            self.start(&inner);
            self.children(element, &inner);
            self.start(place);
        } else {
            self.children(element, &inner);
        }
    }

    fn image(&mut self, element: &Element, place: &Place) {
        let Some(address) = element.get("src").or_else(|| element.get("href")) else {
            return;
        };
        let Some(picture) = (self.picture)(address) else {
            let alt = element.get("alt").unwrap_or_default();
            let look = Look { italic: true, ..place.look.clone() };
            return self.next.words.push(alt, &look, place.link.as_deref());
        };
        self.start(place);
        let side =
            |name| element.get(name).and_then(|side| side.trim_end_matches("px").parse().ok());
        let [width, height] = picture.size;
        let ratio = height / width.max(1.0);
        let size = match (side("width"), side("height")) {
            (Some(width), Some(height)) => [width, height],
            (Some(width), None) => [width, width * ratio],
            (None, Some(height)) => [height / ratio.max(0.001), height],
            (None, None) => [width, height],
        };
        let size = if size.iter().all(|side: &f32| *side >= 1.0) { size } else { picture.size };
        self.blocks.push(Block::Picture { picture, size, align: place.align });
    }

    fn table(&mut self, element: &Element) -> Option<Table> {
        let mut rows = Vec::new();
        // Rows a cell above still reaches into, by column.
        let mut reach: Vec<usize> = Vec::new();
        let mut found = Vec::new();
        find_rows(element, &mut found);
        for row in found {
            let mut cells: Vec<TableCell> = Vec::new();
            let mut col = 0;
            let mut fill = |cells: &mut Vec<TableCell>, col: &mut usize| {
                while let Some(left) = reach.get_mut(*col).filter(|left| **left > 0) {
                    *left -= 1;
                    *col += 1;
                    cells.push(TableCell { cols: 1, joined: true, ..TableCell::default() });
                }
            };
            let mut spans = Vec::new();
            for cell in row.elements().filter(|cell| matches!(cell.name.as_str(), "td" | "th")) {
                fill(&mut cells, &mut col);
                let count =
                    |name| cell.get(name).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                let cols = count("colspan").clamp(1, 200);
                spans.push((col, cols, count("rowspan").clamp(1, 10_000)));
                let mut place = Place { tight: true, ..Place::default() };
                place.look.bold = cell.name == "th";
                style(cell, &mut place);
                let mut writer = Writer {
                    size: self.size * 0.93,
                    picture: &mut *self.picture,
                    blocks: Vec::new(),
                    next: Paragraph::default(),
                };
                writer.start(&place);
                writer.children(cell, &place);
                writer.flush();
                let blocks = writer.blocks;
                cells.push(TableCell { blocks, cols, ..TableCell::default() });
                col += cols;
            }
            fill(&mut cells, &mut col);
            for (col, cols, rows) in spans {
                if rows > 1 {
                    reach.resize(reach.len().max(col + cols), 0);
                    reach[col..col + cols].fill(rows - 1);
                }
            }
            if !cells.is_empty() {
                rows.push(cells);
            }
        }
        (!rows.is_empty()).then(|| Table::sized(rows))
    }
}

fn find_rows<'a>(element: &'a Element, rows: &mut Vec<&'a Element>) {
    for child in element.elements() {
        match child.name.as_str() {
            "tr" => rows.push(child),
            "thead" | "tbody" | "tfoot" => find_rows(child, rows),
            _ => {}
        }
    }
}

fn clip(range: &mut std::ops::Range<usize>, end: usize) -> bool {
    range.end = range.end.min(end);
    range.start < range.end
}

/// The few inline styles that change what a page says.
fn style(element: &Element, place: &mut Place) {
    let align = element.get("align").into_iter();
    let rules = element.get("style").unwrap_or_default().split(';');
    let rules = rules.filter_map(|rule| rule.split_once(':'));
    for (name, value) in align.map(|align| ("text-align", align)).chain(rules) {
        let value = value.trim();
        match name.trim() {
            "text-align" => {
                place.align = match value {
                    "center" => Align::Center,
                    "right" | "end" => Align::End,
                    _ => Align::Start,
                }
            }
            "font-weight" => {
                place.look.bold = matches!(value, "bold" | "600" | "700" | "800" | "900")
            }
            "font-style" => place.look.italic = value == "italic",
            "white-space" => place.exact = value.starts_with("pre"),
            _ => {}
        }
    }
}

fn gather(element: &Element, text: &mut String) {
    for child in &element.children {
        match child {
            Node::Text(words) => text.push_str(words),
            Node::Element(element) if element.name == "br" => text.push('\n'),
            Node::Element(element) => gather(element, text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(source: &str) -> Vec<Block> {
        blocks(&parse(source), 14.0, &mut |_| None)
    }

    fn texts(blocks: &[Block]) -> Vec<String> {
        let text = |block: &Block| match block {
            Block::Paragraph(paragraph) => {
                let marker = paragraph.marker.as_deref().unwrap_or_default();
                format!("{marker}{}", paragraph.words.text)
            }
            Block::Table(table) => format!("table {}", table.rows.len()),
            Block::Quote(blocks) => format!("> {}", texts(blocks).join("|")),
            Block::Code { text, .. } => format!("`{text}"),
            _ => String::new(),
        };
        blocks.iter().map(text).collect()
    }

    #[test]
    fn reads_untidy_pages() {
        let page = "<p>One &amp;\n two<p><b>Three</b> <i>four<ul><li>a<li>b<ol><li>c</ol></ul>\
                    <script>if (a < b) alert('<p>')</script>tail &bogus; 1 < 2";
        assert_eq!(
            texts(&read(page)),
            ["One & two", "Three four", "•a", "•b", "1.c", "tail &bogus; 1 < 2"]
        );
    }

    #[test]
    fn keeps_looks_and_links_in_place() {
        let blocks = read("<h2>A <em>b</em></h2><p>go <a href='c.xhtml#x'>there</a> </p>");
        let Block::Paragraph(heading) = &blocks[0] else { panic!() };
        assert_eq!((heading.heading, heading.words.looks[0].0.clone()), (2, 2..3));
        let Block::Paragraph(line) = &blocks[1] else { panic!() };
        assert_eq!(line.words.links, [(3..8, "c.xhtml#x".to_owned())]);
    }

    #[test]
    fn spans_rows_in_tables() {
        let blocks = read("<table><tr><td rowspan=2>a<td>b<tr><td>c</table><pre>x\n y</pre>");
        let Block::Table(table) = &blocks[0] else { panic!() };
        assert_eq!(table.widths.len(), 2);
        assert!(table.rows[1][0].joined && !table.rows[1][1].joined);
        assert_eq!(texts(&blocks[1..]), ["`x\n y"]);
    }

    #[test]
    fn survives_endless_nesting() {
        assert!(read(&"<div><b>".repeat(100_000)).is_empty());
    }
}
