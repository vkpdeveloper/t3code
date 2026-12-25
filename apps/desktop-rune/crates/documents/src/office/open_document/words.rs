//! Paragraphs, lists and tables of OpenDocument files, which text and slides share.

use super::styles::{Styles, colour, length};
use crate::flow::{Block, Look, Paragraph, Shift, Table, TableCell};
use crate::office::package::{Package, Pictures, resolve};
use crate::office::slides::Fill;
use crate::office::word::{Para, Run, number};
use crate::office::xml::{Element, Node};
use crate::picture::Picture;
use crate::text::is_web;

pub enum Piece {
    Block(Block),
    /// A new page.
    Turn,
}

pub struct Reader<'a> {
    pub package: Package,
    pub pictures: Pictures,
    pub styles: &'a Styles<'a>,
    /// Footnotes of what was read last.
    pub notes: Vec<Block>,
    pub cut: bool,
    /// The slide or page being read, for fields that show its number.
    pub page: Option<usize>,
}

/// What surrounds a paragraph.
#[derive(Clone, Default)]
pub struct Place {
    /// The style of the shape around the text.
    pub run: Run,
    pub para: Para,
    pub list: Option<String>,
    pub depth: usize,
}

struct Writer {
    next: Paragraph,
    pieces: Vec<Piece>,
    size: f32,
}

impl Writer {
    /// Ends the words so far, if any, so something else can follow.
    fn part(&mut self) {
        if !self.next.words.is_blank() || self.next.marker.is_some() {
            self.flush();
        }
    }

    fn flush(&mut self) {
        let rest = Paragraph {
            before: 0.0,
            indent: 0.0,
            marker: None,
            words: Default::default(),
            ..self.next.clone()
        };
        let done = std::mem::replace(&mut self.next, rest);
        self.pieces.push(Piece::Block(Block::Paragraph(Box::new(done))));
    }
}

impl Reader<'_> {
    pub fn picture(&mut self, image: &Element<'_>) -> Option<Picture> {
        let address = image.exact("xlink:href")?;
        if address.contains("://") {
            return None;
        }
        let picture = self.pictures.read(&mut self.package, resolve("", address));
        self.cut |= picture.is_none();
        picture
    }

    pub fn blocks(&mut self, parent: &Element<'_>, place: &Place) -> Vec<Block> {
        let mut pieces = Vec::new();
        self.pieces(parent, place, &mut pieces);
        let blocks = pieces.into_iter().filter_map(|piece| match piece {
            Piece::Block(block) => Some(block),
            Piece::Turn { .. } => None,
        });
        blocks.collect()
    }

    pub fn pieces(&mut self, parent: &Element<'_>, place: &Place, out: &mut Vec<Piece>) {
        for it in parent.elements() {
            self.piece(it, place, None, out);
        }
    }

    pub fn piece(
        &mut self,
        it: &Element<'_>,
        place: &Place,
        marker: Option<(String, Option<f32>)>,
        out: &mut Vec<Piece>,
    ) {
        match &*it.name {
            "p" | "h" => out.extend(self.paragraph(it, place, marker)),
            "list" => self.list(it, place, out),
            "table" => out.push(Piece::Block(Block::Table(self.table(it)))),
            "soft-page-break" => out.push(Piece::Turn),
            "section" | "index-body" | "table-of-content" | "text-box" | "illustration-index"
            | "alphabetical-index" | "bibliography" | "index-title" => self.pieces(it, place, out),
            "frame" | "custom-shape" | "g" | "rect" => {
                let next = Paragraph::default();
                let mut writer = Writer { size: next.size, next, pieces: Vec::new() };
                self.frame(it, &mut writer);
                out.append(&mut writer.pieces);
            }
            _ => {}
        }
    }

    fn list(&mut self, it: &Element<'_>, place: &Place, out: &mut Vec<Piece>) {
        let list = it.get("style-name").map(str::to_owned).or_else(|| place.list.clone());
        let level = list.as_deref().and_then(|list| self.styles.level(list, place.depth));
        let mut count = level.as_ref().map_or(1, |level| level.start);
        let inner = Place { list, depth: place.depth + 1, ..place.clone() };
        for item in it.elements().filter(|item| matches!(&*item.name, "list-item" | "list-header"))
        {
            if let Some(start) = item.get("start-value").and_then(|start| start.parse().ok()) {
                count = start;
            }
            let left = level.as_ref().and_then(|level| level.left);
            let text = match &level {
                Some(level) => match &level.bullet {
                    Some(bullet) => bullet.clone(),
                    None if level.format == "none" => String::new(),
                    None => {
                        let [before, after] = &level.around;
                        format!("{before}{}{after}", number(count, level.format))
                    }
                },
                None => "•".into(),
            };
            let mut marker = (item.name == "list-item").then_some((text, left));
            let mut numbered = false;
            for part in item.elements() {
                let own = if matches!(&*part.name, "p" | "h") { marker.take() } else { None };
                numbered |= own.is_some();
                self.piece(part, &inner, own.or_else(|| Some((String::new(), left))), out);
            }
            count += u32::from(numbered);
        }
    }

    fn paragraph(
        &mut self,
        it: &Element<'_>,
        place: &Place,
        marker: Option<(String, Option<f32>)>,
    ) -> Vec<Piece> {
        let name = it.exact("text:style-name").unwrap_or_default();
        let (plain_run, plain_para) = self.styles.plain("paragraph");
        let run = self.styles.run("paragraph", name).over(&place.run).over(&plain_run);
        let own = self.styles.para("paragraph", name).over(&place.para).over(&plain_para);
        let size = run.size();
        let level = it.number("outline-level").filter(|_| it.name == "h");
        let mut next = Paragraph {
            heading: level.map_or(0, |level| level.clamp(1.0, 6.0) as u8),
            ..own.paragraph(size)
        };
        if let Some((text, left)) = marker {
            next.left = left.unwrap_or(24.0 * place.depth as f32).clamp(0.0, 600.0);
            next.indent = 0.0;
            next.marker = (!text.is_empty()).then_some(text);
        }
        let mut writer = Writer { next, pieces: Vec::new(), size };
        if own.new_page == Some(true) {
            writer.pieces.push(Piece::Turn);
        }
        let empty = writer.pieces.len();
        self.inline(it, &run, None, &mut writer);
        let blank = writer.next.words.text.is_empty();
        if writer.pieces.len() == empty || !blank {
            if blank {
                writer.next.marker = None;
            }
            writer.flush();
        }
        writer.pieces
    }

    fn inline(&mut self, it: &Element<'_>, run: &Run, link: Option<&str>, out: &mut Writer) {
        let look = run.look(out.size);
        for node in &it.nodes {
            let it = match node {
                Node::Text(text) => {
                    let caps = run.is_caps().then(|| text.to_uppercase());
                    push(out, caps.as_deref().unwrap_or(text), &look, link);
                    continue;
                }
                Node::Element(it) => it,
            };
            match &*it.name {
                "span" => {
                    let name = it.exact("text:style-name").unwrap_or_default();
                    let own = self.styles.run("text", name).over(run);
                    if !own.is_hidden() {
                        self.inline(it, &own, link, out);
                    }
                }
                "a" => {
                    let address = it.exact("xlink:href").filter(|address| is_web(address));
                    self.inline(it, run, address.or(link), out);
                }
                "s" => {
                    let count = it.number("c").map_or(1, |count| (count as usize).clamp(1, 1000));
                    out.next.words.push(&" ".repeat(count), &look, link);
                }
                "tab" => out.next.words.push("\t", &look, link),
                "line-break" => out.next.words.push("\n", &look, link),
                "soft-page-break" => {
                    out.part();
                    out.pieces.push(Piece::Turn);
                }
                "page-number" if self.page.is_some() => {
                    let page = self.page.unwrap_or_default().to_string();
                    out.next.words.push(&page, &look, link);
                }
                "note" => {
                    let number = it.child("note-citation").map(Element::text).unwrap_or_default();
                    let up = Look { shift: Shift::Up, ..look.clone() };
                    out.next.words.push(&number, &up, None);
                    if let Some(body) = it.child("note-body") {
                        let mut blocks = self.blocks(body, &Place::default());
                        if let Some(Block::Paragraph(first)) = blocks.first_mut() {
                            first.marker = Some(number);
                        }
                        self.notes.append(&mut blocks);
                    }
                }
                "frame" | "custom-shape" | "g" | "rect" => self.frame(it, out),
                "annotation" | "annotation-end" | "tracked-changes" | "bookmark" => {}
                _ => self.inline(it, run, link, out),
            }
        }
    }

    /// Something set among the words: a picture, or a box with words of its own.
    fn frame(&mut self, it: &Element<'_>, out: &mut Writer) {
        let side = |name| it.exact(name).and_then(length).filter(|side| *side >= 1.0);
        if let Some(image) = it.child("image") {
            let Some(picture) = self.picture(image) else { return };
            let [width, height] = picture.size;
            let size = [side("svg:width"), side("svg:height")];
            let size = [size[0].unwrap_or(width), size[1].unwrap_or(height)];
            let align = out.next.align;
            out.part();
            out.pieces.push(Piece::Block(Block::Picture { picture, size, align }));
            return;
        }
        self.cut |= it.child("object").is_some();
        let inner = it.child("text-box").unwrap_or(it);
        out.part();
        let blocks = self.blocks(inner, &Place::default());
        out.pieces.extend(blocks.into_iter().map(Piece::Block));
    }

    pub fn table(&mut self, it: &Element<'_>) -> Table {
        const COLUMNS: usize = 200;
        const ROWS: usize = 20_000;
        let mut widths = Vec::new();
        let mut rows = Vec::new();
        // The style a column gives cells that name none.
        let mut plain = Vec::new();
        let mut waiting: Vec<_> = it.elements().collect();
        waiting.reverse();
        let mut lines = false;
        while let Some(it) = waiting.pop() {
            match &*it.name {
                "table-column" => {
                    let name = it.get("style-name").unwrap_or_default();
                    let part = "table-column-properties";
                    let width = self.styles.property("table-column", name, part, "column-width");
                    let width = width.and_then(length).unwrap_or(96.0).max(1.0);
                    let count = it.number("number-columns-repeated").unwrap_or(1.0) as usize;
                    let room = COLUMNS.saturating_sub(widths.len());
                    widths.extend(std::iter::repeat_n(width, count.min(room)));
                    plain.resize(widths.len(), it.get("default-cell-style-name"));
                }
                "table-row" if rows.len() < ROWS => {
                    let usual = it.get("default-cell-style-name");
                    let mut cells: Vec<TableCell> = Vec::new();
                    // Cells a wide one covers are listed after it.
                    let mut covered = 0;
                    for cell in it.elements() {
                        let joined = cell.name == "covered-table-cell";
                        if !joined && cell.name != "table-cell" {
                            continue;
                        }
                        if joined && covered > 0 {
                            covered -= 1;
                            continue;
                        }
                        let cols = cell.number("number-columns-spanned").unwrap_or(1.0) as usize;
                        let cols = cols.clamp(1, COLUMNS);
                        covered = cols - 1;
                        let at = cells.iter().map(|cell| cell.cols).sum::<usize>();
                        let usual = usual.or_else(|| plain.get(at).copied().flatten());
                        let name = cell.get("style-name").or(usual).unwrap_or_default();
                        let part = "table-cell-properties";
                        let look =
                            |property| self.styles.property("table-cell", name, part, property);
                        let sides = ["border", "border-top", "border-bottom", "border-left"];
                        lines |= sides.iter().any(|side| look(side).is_some_and(|it| it != "none"));
                        // Slides keep the ground of a cell as they do that of a shape.
                        let shaped = || match self.styles.graphic("table-cell", name).fill? {
                            Fill::Solid(fill) => Some(fill),
                            _ => None,
                        };
                        let fill = look("background-color").and_then(colour).or_else(shaped);
                        let mut blocks = self.blocks(cell, &Place::default());
                        if let Some(Block::Paragraph(last)) = blocks.last_mut() {
                            last.after = 0.0;
                        }
                        cells.push(TableCell { blocks, cols, joined, fill });
                    }
                    rows.push(cells);
                }
                "table-header-rows"
                | "table-rows"
                | "table-row-group"
                | "table-columns"
                | "table-header-columns"
                | "table-column-group" => {
                    let inner: Vec<_> = it.elements().collect();
                    waiting.extend(inner.into_iter().rev());
                }
                _ => {}
            }
        }
        let table = Table::sized(rows);
        let widths = if widths.len() >= table.widths.len() { widths } else { table.widths };
        Table { widths, lines, ..table }
    }
}

/// Runs of white space in the source stand for one space.
fn push(out: &mut Writer, text: &str, look: &Look, link: Option<&str>) {
    let words = &mut out.next.words;
    let mut spaced = words.text.is_empty() || words.text.ends_with([' ', '\n']);
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        let space = matches!(c, ' ' | '\n' | '\t' | '\r');
        if !space {
            plain.push(c);
        } else if !spaced {
            plain.push(' ');
        }
        spaced = space;
    }
    words.push(&plain, look, link);
}
