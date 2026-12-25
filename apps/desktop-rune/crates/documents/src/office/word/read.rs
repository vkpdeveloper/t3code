//! Reads the parts of a docx into pages.

use std::collections::HashMap;
use std::sync::Arc;

use super::numbering::Lists;
use super::pages::Pages;
use super::styles::{Para, Run, Style, Styles, has_lines, points, shade};
use super::{Sheet, Text};
use crate::flow::{Block, Look, Paragraph, Shift, Table, TableCell};
use crate::office::package::{Package, Pictures, Relations};
use crate::office::slides::theme::Theme;
use crate::office::xml::{self, Element, Node};
use crate::office::{BROKEN, CUT, chart, paged};
use crate::state::Failure;
use crate::text::is_web;

const PAGES: usize = 2_000;
const EMU: f32 = 9525.0;

pub fn open(bytes: &Arc<[u8]>) -> Result<Text, Failure> {
    let mut package = Package::open(bytes)?;
    let relations = package.relations("");
    let main = relations.values().find(|relation| relation.kind == "officeDocument");
    let main = main.map_or("word/document.xml", |relation| &relation.target).to_owned();
    let source = package.text(&main).ok_or(BROKEN)?;
    let root = xml::parse(&source).ok_or(BROKEN)?;
    let body = root.child("body").ok_or(BROKEN)?;
    let relations = package.relations(&main);

    let mut part = |kind: &str| {
        let path = relations.values().find(|relation| relation.kind == kind);
        path.and_then(|relation| Some((relation.target.clone(), package.text(&relation.target)?)))
    };
    let styles = part("styles");
    let numbering = part("numbering");
    let theme = part("theme").and_then(|(_, source)| Some(Theme::read(&xml::parse(&source)?)));
    let notes = [part("footnotes"), part("endnotes")];
    let tree = |part: &Option<(String, String)>| {
        part.as_ref().and_then(|(_, source)| xml::parse(source).map(|root| Styles::read(&root)))
    };
    let styles = tree(&styles).unwrap_or_default();
    let numbering = numbering.as_ref().and_then(|(_, source)| xml::parse(source));
    let lists = numbering.as_ref().map(Lists::read).unwrap_or_default();
    let trees = notes
        .each_ref()
        .map(|part| part.as_ref().and_then(|(_, source)| xml::parse(source)).unwrap_or_default());
    let notes = trees.each_ref().map(|root| {
        let by_id = root.elements().filter_map(|note| Some((note.get("id")?, note)));
        by_id.collect::<HashMap<_, _>>()
    });

    let mut sections = Vec::new();
    body.every("sectPr", &mut sections);
    let mut heads: HashMap<&str, (String, Relations)> = HashMap::new();
    for section in &sections {
        for link in section.elements().filter(|it| it.name.ends_with("Reference")) {
            let Some(id) = link.get("id") else { continue };
            let Some(path) = relations.get(id).map(|relation| &relation.target) else { continue };
            if let Some(source) = package.text(path) {
                heads.insert(id, (source, package.relations(path)));
            }
        }
    }
    let mut stored = Vec::new();
    body.every("lastRenderedPageBreak", &mut stored);
    let mut reader = Reader {
        package,
        styles: &styles,
        lists,
        relations: &relations,
        theme: theme.unwrap_or_default(),
        pictures: Pictures::default(),
        notes,
        noted: [0; 2],
        waiting: [Vec::new(), Vec::new()],
        fields: Vec::new(),
        page: None,
        cut: false,
    };
    let first = sections.first().map(|section| sheet(section)).unwrap_or_default();
    let mut pages = Pages::new(first, !stored.is_empty());
    let mut at = 0;
    // The first page of each section.
    let mut starts = vec![0];
    let mut last: Option<(Option<&str>, f32, bool)> = None;
    let mut waiting: Vec<_> = body.elements().collect();
    waiting.reverse();
    while let Some(element) = waiting.pop() {
        if pages.pages.len() > PAGES {
            reader.cut = true;
            pages.pages.truncate(PAGES);
            break;
        }
        match &*element.name {
            "p" => {
                let properties = element.child("pPr");
                let style = properties.and_then(|own| own.child("pStyle")?.get("val"));
                let mut done = reader.paragraph(element, None);
                if done.new_page && !pages.is_empty() {
                    pages.turn();
                }
                if let Some(first) = done.pieces.iter_mut().find_map(Piece::paragraph)
                    && let Some((before, after, close)) = last
                {
                    // Of two paragraphs, only the larger of the spaces between them counts.
                    first.before = (first.before - after).max(0.0);
                    if close && done.close && before == style {
                        first.before = 0.0;
                    }
                }
                let after = done.pieces.iter_mut().rev().find_map(Piece::paragraph);
                last = after.map(|paragraph| (style, paragraph.after, done.close));
                for piece in done.pieces {
                    match piece {
                        Piece::Block(block) => pages.add(block),
                        Piece::Turn { stored } if stored && pages.is_empty() => {}
                        Piece::Turn { .. } => pages.turn(),
                    }
                }
                let [feet, _] = &mut reader.waiting;
                pages.last().notes.append(feet);
                if properties.is_some_and(|own| own.child("sectPr").is_some()) {
                    at += 1;
                    if let Some(next) = sections.get(at) {
                        pages.sheet = sheet(next);
                        let kind = next.child("type").and_then(|kind| kind.get("val"));
                        if kind != Some("continuous") {
                            pages.turn();
                        }
                    }
                    starts.push(pages.pages.len() - 1);
                }
            }
            "tbl" => {
                last = None;
                let table = reader.table(element);
                pages.add_table(table);
                let [feet, _] = &mut reader.waiting;
                pages.last().notes.append(feet);
            }
            "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => {
                let children: Vec<_> = element.elements().collect();
                waiting.extend(children.into_iter().rev());
            }
            _ => {}
        }
    }
    let ends = std::mem::take(&mut reader.waiting[1]);
    if !ends.is_empty() {
        pages.add(Block::Rule);
        ends.into_iter().for_each(|block| pages.add(block));
    }

    // Headers and footers, which carry over from the section before unless replaced.
    let mut pages = pages.pages;
    let count = pages.len();
    let mut current: HashMap<(bool, &str), &str> = HashMap::new();
    for (at, section) in sections.iter().enumerate() {
        for link in section.elements() {
            let header = link.name == "headerReference";
            if (header || link.name == "footerReference")
                && let Some(id) = link.get("id")
            {
                current.insert((header, link.get("type").unwrap_or("default")), id);
            }
        }
        let Some(&start) = starts.get(at) else { break };
        let end = starts.get(at + 1).copied().unwrap_or(count).max(start);
        let title = section.child("titlePg").is_some();
        for index in start..end.min(count) {
            let kind = if title && index == start { "first" } else { "default" };
            for header in [true, false] {
                let part = current.get(&(header, kind)).and_then(|id| heads.get(id));
                let Some((source, relations)) = part else { continue };
                let Some(root) = xml::parse(source) else { continue };
                reader.relations = relations;
                reader.page = Some([index + 1, count]);
                let blocks = reader.blocks(&root, None);
                let page = &mut pages[index];
                *(if header { &mut page.header } else { &mut page.footer }) = blocks;
            }
        }
    }
    let notice = reader.cut.then_some(CUT);
    Ok(Text { pages, fit: paged::Fit::default(), notice })
}

fn sheet(section: &Element<'_>) -> Sheet {
    let plain = Sheet::default();
    let size = section.child("pgSz");
    let side = |name, or: f32| {
        let own = size.and_then(|size| size.number(name)).map(points);
        own.map_or(or, |own| own.clamp(100.0, 4000.0))
    };
    let size = [side("w", plain.size[0]), side("h", plain.size[1])];
    let margins = section.child("pgMar");
    let margin = |name, or: f32| {
        let own = margins.and_then(|margins| margins.number(name)).map(points);
        own.map_or(or, |own| own.abs().min(size[0] * 0.4))
    };
    Sheet {
        size,
        margins: ["top", "right", "bottom", "left"].map(|side| margin(side, 96.0)),
        header: margin("header", 48.0),
        footer: margin("footer", 48.0),
    }
}

enum Piece {
    Block(Block),
    Turn { stored: bool },
}

impl Piece {
    fn paragraph(&mut self) -> Option<&mut Paragraph> {
        match self {
            Self::Block(Block::Paragraph(paragraph)) => Some(paragraph),
            _ => None,
        }
    }
}

struct Done {
    pieces: Vec<Piece>,
    new_page: bool,
    close: bool,
}

struct Field {
    order: String,
    /// Past the order, in what it last came to.
    result: bool,
}

struct Reader<'a> {
    package: Package,
    styles: &'a Styles,
    lists: Lists,
    relations: &'a Relations,
    theme: Theme,
    pictures: Pictures,
    /// Footnotes, then endnotes.
    notes: [HashMap<&'a str, &'a Element<'a>>; 2],
    noted: [u32; 2],
    waiting: [Vec<Block>; 2],
    fields: Vec<Field>,
    /// The page a header is being read for, and how many there are.
    page: Option<[usize; 2]>,
    cut: bool,
}

/// The paragraph being read.
struct Writer {
    next: Paragraph,
    pieces: Vec<Piece>,
    run: Run,
    size: f32,
}

impl Writer {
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

    /// Ends the words so far, if any, so something else can follow.
    fn part(&mut self) {
        if !self.next.words.text.is_empty() || self.next.marker.is_some() {
            self.flush();
        }
    }
}

impl<'a> Reader<'a> {
    fn blocks(&mut self, parent: &Element<'_>, ground: Option<&Run>) -> Vec<Block> {
        let mut blocks = Vec::new();
        for element in parent.elements() {
            match &*element.name {
                "p" => {
                    let done = self.paragraph(element, ground);
                    blocks.extend(done.pieces.into_iter().filter_map(|piece| match piece {
                        Piece::Block(block) => Some(block),
                        Piece::Turn { .. } => None,
                    }));
                }
                "tbl" => blocks.push(Block::Table(self.table(element))),
                "sdt" | "sdtContent" | "customXml" | "ins" | "moveTo" => {
                    blocks.extend(self.blocks(element, ground));
                }
                _ => {}
            }
        }
        blocks
    }

    /// `ground` is what a table says about the words in it.
    fn paragraph(&mut self, element: &Element<'_>, ground: Option<&Run>) -> Done {
        let styles = self.styles;
        let plain = Style::default();
        let own = element.child("pPr");
        let named = own.and_then(|own| own.child("pStyle")?.get("val")).or(styles.plain());
        let style = named.and_then(|name| styles.get(name)).unwrap_or(&plain);
        let own = own.map(Para::read).unwrap_or_default();
        let mut run = style.run.clone();
        if let Some(ground) = ground {
            run = run.over(ground);
        }
        let run = run.over(&styles.base.run);
        // A list set on the paragraph itself outranks the style's indent, one set by the style
        // does not.
        let direct = own.list.is_some();
        let said = own.clone().over(&style.para);
        let marker = said.list.as_deref().filter(|list| *list != "0");
        let marker = marker.and_then(|list| self.lists.next(list, said.level.unwrap_or(0)));
        let para = match &marker {
            Some(marker) if direct => own.over(&marker.para).over(&style.para),
            Some(marker) => said.over(&marker.para),
            None => said,
        };
        let para = para.over(&styles.base.para);

        let size = run.size();
        let next = Paragraph {
            marker: marker.map(|marker| marker.text).filter(|text| !text.is_empty()),
            ..para.paragraph(size)
        };
        let mut writer = Writer { next, pieces: Vec::new(), run, size };
        self.fields.clear();
        self.inline(element, &mut writer, None);
        // An empty paragraph still takes its line, one that only held a picture does not.
        let blank = writer.next.words.text.is_empty() && writer.next.marker.is_none();
        if writer.pieces.is_empty() || !blank {
            writer.flush();
        }
        Done {
            pieces: writer.pieces,
            new_page: para.new_page == Some(true),
            close: para.close == Some(true),
        }
    }

    fn inline(&mut self, parent: &Element<'_>, writer: &mut Writer, link: Option<&str>) {
        for element in parent.elements() {
            match &*element.name {
                "r" => self.run(element, writer, link),
                "hyperlink" => {
                    let target = element.get("id").and_then(|id| self.relations.get(id));
                    let target = target.map(|relation| relation.target.clone());
                    let target = target.filter(|target| is_web(target));
                    self.inline(element, writer, target.as_deref().or(link));
                }
                "fldSimple" => {
                    let order = element.get("instr").unwrap_or_default().to_owned();
                    self.fields.push(Field { order, result: true });
                    self.inline(element, writer, link);
                    self.fields.pop();
                }
                "oMath" | "oMathPara" => {
                    writer.next.words.push(&element.text(), &writer.run.look(writer.size), None);
                }
                "ins" | "moveTo" | "smartTag" | "sdt" | "sdtContent" | "customXml" | "dir"
                | "bdo" => {
                    self.inline(element, writer, link);
                }
                _ => {}
            }
        }
    }

    fn run(&mut self, element: &Element<'_>, writer: &mut Writer, link: Option<&str>) {
        let own = element.child("rPr");
        let style = own.and_then(|own| own.child("rStyle")?.get("val"));
        let style = style.and_then(|name| self.styles.get(name));
        let mut run = own.map(Run::read).unwrap_or_default();
        if let Some(style) = style {
            run = run.over(&style.run);
        }
        let run = run.over(&writer.run);
        if run.is_hidden() {
            return;
        }
        let look = run.look(writer.size);
        self.contents(element, writer, link, &run, &look);
    }

    fn contents(
        &mut self,
        element: &Element<'_>,
        writer: &mut Writer,
        link: Option<&str>,
        run: &Run,
        look: &Look,
    ) {
        for node in &element.nodes {
            let Node::Element(it) = node else { continue };
            let text = match &*it.name {
                "t" => it.text(),
                "tab" | "ptab" => "\t".into(),
                "cr" => "\n".into(),
                "noBreakHyphen" => "\u{2011}".into(),
                "br" if it.get("type") == Some("page") => {
                    writer.part();
                    writer.pieces.push(Piece::Turn { stored: false });
                    continue;
                }
                "br" => "\n".into(),
                "lastRenderedPageBreak" => {
                    writer.part();
                    writer.pieces.push(Piece::Turn { stored: true });
                    continue;
                }
                "fldChar" => {
                    match it.get("fldCharType") {
                        Some("begin") => {
                            self.fields.push(Field { order: String::new(), result: false });
                        }
                        Some("separate") => {
                            if let Some(field) = self.fields.last_mut() {
                                field.result = true;
                            }
                        }
                        _ => drop(self.fields.pop()),
                    }
                    continue;
                }
                "instrText" => {
                    if let Some(field) = self.fields.last_mut().filter(|field| !field.result) {
                        field.order.push_str(&it.text());
                    }
                    continue;
                }
                "footnoteReference" | "endnoteReference" => {
                    self.note(it, writer, usize::from(it.name.starts_with("end")));
                    continue;
                }
                "drawing" | "pict" | "object" => {
                    self.drawing(it, writer);
                    continue;
                }
                "AlternateContent" => {
                    let count = writer.pieces.len();
                    let ways = [it.child("Choice"), it.child("Fallback")];
                    for way in ways.into_iter().flatten() {
                        self.contents(way, writer, link, run, look);
                        if writer.pieces.len() > count {
                            break;
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            // Inside a field only its result shows, and page numbers are ours.
            let field = self.fields.last();
            if field.is_some_and(|field| !field.result) {
                continue;
            }
            let mut words = field.map(|field| field.order.split_whitespace());
            let order = words.as_mut().and_then(Iterator::next);
            let number = match (order, self.page) {
                (Some("PAGE"), Some([page, _])) => Some(page),
                (Some("NUMPAGES" | "SECTIONPAGES"), Some([_, count])) => Some(count),
                _ => None,
            };
            if let Some(number) = number {
                writer.next.words.push(&number.to_string(), look, link);
                if let Some(field) = self.fields.last_mut() {
                    field.result = false;
                }
                continue;
            }
            let target = match order {
                Some("HYPERLINK") => words.and_then(|mut words| words.next()),
                _ => None,
            };
            let target = target.map(|target| target.trim_matches('"')).filter(|it| is_web(it));
            let text = if run.is_caps() { text.to_uppercase() } else { text };
            writer.next.words.push(&text, look, target.or(link));
        }
    }

    fn note(&mut self, reference: &Element<'_>, writer: &mut Writer, kind: usize) {
        self.noted[kind] += 1;
        let format = if kind == 0 { "decimal" } else { "lowerRoman" };
        let number = super::number(self.noted[kind], format);
        let look = Look { shift: Shift::Up, ..Look::default() };
        writer.next.words.push(&number, &look, None);
        let note = reference.get("id").and_then(|id| self.notes[kind].get(id).copied());
        // A note cannot hold another.
        let Some(note) = note.filter(|_| self.page.is_none()) else {
            return;
        };
        let fields = std::mem::take(&mut self.fields);
        let mut blocks = self.blocks(note, None);
        self.fields = fields;
        if let Some(Block::Paragraph(first)) = blocks.first_mut() {
            first.marker = Some(number);
        }
        self.waiting[kind].append(&mut blocks);
    }

    fn drawing(&mut self, drawing: &Element<'_>, writer: &mut Writer) {
        let mut boxes = Vec::new();
        drawing.every("txbxContent", &mut boxes);
        let mut pictures = Vec::new();
        drawing.every("pic", &mut pictures);
        if pictures.is_empty() {
            drawing.every("shape", &mut pictures);
        }
        self.cut |= drawing.find("relIds").is_some();
        let whole = drawing.elements().find_map(|place| place.child("extent"));
        if let Some(id) = drawing.find("chart").map(|chart| chart.get("id")) {
            let path = id.and_then(|id| self.relations.get(id)).map(|it| &*it.target);
            let chart = path.and_then(|path| chart::open(&mut self.package, path, &self.theme));
            let sides = whole.and_then(|it| Some([it.number("cx")?, it.number("cy")?]));
            let size = sides.unwrap_or([5_486_400.0, 3_200_400.0]).map(|side| side / EMU);
            let size = size.map(|side| side.clamp(16.0, 5000.0));
            self.cut |= chart.is_none();
            if let Some(chart) = chart.map(Box::new) {
                writer.part();
                let align = writer.next.align;
                writer.pieces.push(Piece::Block(Block::Chart { chart, size, align }));
            }
        }
        let whole = whole.filter(|_| pictures.len() == 1);
        for it in pictures {
            let id = match it.find("blip") {
                Some(blip) => blip.get("embed"),
                None => it.child("imagedata").and_then(|data| data.get("id")),
            };
            let Some(path) = id.and_then(|id| self.relations.get(id)) else {
                continue;
            };
            let path = path.target.clone();
            let Some(picture) = self.pictures.read(&mut self.package, path) else {
                self.cut = true;
                continue;
            };
            let place = whole.or_else(|| it.at(&["spPr", "xfrm", "ext"]));
            let sides = place.and_then(|place| Some([place.number("cx")?, place.number("cy")?]));
            let size = sides.map(|sides| sides.map(|side| side / EMU));
            let size = size.or_else(|| Some(css_size(it.get("style")?))).unwrap_or(picture.size);
            let good = size.iter().all(|side| (1.0..5000.0).contains(side));
            let size = if good { size } else { picture.size };
            writer.part();
            let align = writer.next.align;
            writer.pieces.push(Piece::Block(Block::Picture { picture, size, align }));
        }
        for it in boxes {
            let fields = std::mem::take(&mut self.fields);
            let blocks = self.blocks(it, None);
            self.fields = fields;
            writer.part();
            writer.pieces.extend(blocks.into_iter().map(Piece::Block));
        }
    }

    fn table(&mut self, element: &Element<'_>) -> Table {
        let own = element.child("tblPr");
        let style = own.and_then(|own| own.child("tblStyle")?.get("val"));
        let style = style.and_then(|name| self.styles.get(name)).cloned().unwrap_or_default();
        let look = own.and_then(|own| own.child("tblLook"));
        let head = look.is_some_and(|look| match look.get("firstRow") {
            Some(on) => on == "1" || on == "true",
            None => {
                let bits = look.get("val").and_then(|bits| u32::from_str_radix(bits, 16).ok());
                bits.is_some_and(|bits| bits & 0x20 != 0)
            }
        });
        let grid = element.child("tblGrid");
        let widths = grid.into_iter().flat_map(|grid| grid.all("gridCol"));
        let widths = widths.map(|col| col.number("w").unwrap_or(0.0).max(1.0)).collect::<Vec<_>>();
        let mut rows = Vec::new();
        let mut waiting: Vec<_> = element.elements().collect();
        waiting.reverse();
        while let Some(row) = waiting.pop() {
            if row.name == "sdt" || row.name == "sdtContent" {
                waiting.extend(row.elements());
                continue;
            }
            if row.name != "tr" {
                continue;
            }
            let head = head && rows.is_empty();
            let ground = if head { style.head.run.clone() } else { Run::default() };
            let ground = ground.over(&style.run);
            let mut found = Vec::new();
            row.every("tc", &mut found);
            let cells = found.into_iter().map(|cell| {
                let own = cell.child("tcPr");
                let part = |name| own.and_then(|own| own.child(name));
                let cols = part("gridSpan").and_then(|span| span.number("val")).unwrap_or(1.0);
                let joined = part("vMerge").is_some_and(|it| it.get("val") != Some("restart"));
                let fill = own.and_then(shade).or(style.head.fill.filter(|_| head));
                let mut blocks = self.blocks(cell, Some(&ground));
                if let Some(Block::Paragraph(last)) = blocks.last_mut() {
                    last.after = 0.0;
                }
                let blocks = if joined { Vec::new() } else { blocks };
                TableCell { blocks, cols: (cols as usize).clamp(1, 200), joined, fill }
            });
            rows.push(cells.collect::<Vec<_>>());
        }
        let cols = rows.iter().map(|row| row.iter().map(|cell| cell.cols).sum()).max();
        let mut table = Table::sized(rows);
        if cols.is_some_and(|cols: usize| cols <= widths.len()) {
            table.widths = widths;
        }
        table.lines = style.lines || own.is_some_and(has_lines);
        table
    }
}

/// `width:12pt;height:4in` on the shapes older files use.
fn css_size(style: &str) -> [f32; 2] {
    ["width", "height"].map(|name| {
        let rules = style.split(';').filter_map(|rule| rule.split_once(':'));
        let value = rules.into_iter().find(|(key, _)| key.trim() == name).map(|(_, value)| value);
        let value = value.unwrap_or_default().trim();
        let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = match &value[digits.len()..] {
            "in" => 96.0,
            "pt" => 96.0 / 72.0,
            "cm" => 96.0 / 2.54,
            "mm" => 96.0 / 25.4,
            _ => 1.0,
        };
        digits.parse::<f32>().unwrap_or(0.0) * unit
    })
}
