//! OpenDocument text and slides.

use std::sync::Arc;

use rune::{Align, Color};

use super::package::{Package, Pictures};
use super::slides::{Deck, Fill, Form, Shape, Slide, Words};
use super::word::{Page, Pages, Sheet, Text};
use super::xml::{self, Element};
use super::{BROKEN, CUT, PROTECTED, paged};
use crate::flow::Block;
use crate::state::Failure;
use styles::{Styles, length};
use words::{Piece, Place, Reader};

mod styles;
mod words;

const PAGES: usize = 2_000;
const SLIDES: usize = 500;

const SAID: &str = "Text and images. Layout and embedded objects may differ from the original.";

struct Parts {
    package: Package,
    content: String,
    styles: String,
}

fn parts(bytes: &Arc<[u8]>) -> Result<Parts, Failure> {
    let mut package = Package::open(bytes)?;
    let manifest = package.text("META-INF/manifest.xml").unwrap_or_default();
    if manifest.contains("encryption-data") {
        return Err(PROTECTED.into());
    }
    let content = package.text("content.xml").ok_or(BROKEN)?;
    let styles = package.text("styles.xml").unwrap_or_default();
    Ok(Parts { package, content, styles })
}

/// The size and margins of the pages a master page is for.
fn sheet(styles: &Element<'_>, master: Option<&Element<'_>>) -> Sheet {
    let plain = Sheet::default();
    let name = master.and_then(|master| master.get("page-layout-name"));
    let layouts = styles.child("automatic-styles").into_iter();
    let mut layouts = layouts.flat_map(|styles| styles.all("page-layout"));
    let layout = layouts.find(|layout| name.is_none() || layout.get("name") == name);
    let Some(own) = layout.and_then(|layout| layout.child("page-layout-properties")) else {
        return plain;
    };
    let side = |name: &str| own.exact(name).and_then(length).filter(|side| *side >= 0.0);
    let size = [side("fo:page-width"), side("fo:page-height")];
    let margin = |name| side(name).or_else(|| side("fo:margin")).unwrap_or(75.0).min(600.0);
    let margins = ["fo:margin-top", "fo:margin-right", "fo:margin-bottom", "fo:margin-left"];
    let mut margins = margins.map(margin);
    let [header, footer] = [margins[0], margins[2]];
    for (side, name) in [(0, "header-style"), (2, "footer-style")] {
        // The room of a header comes on top of the page's margin.
        let own = layout.and_then(|layout| layout.at(&[name, "header-footer-properties"]));
        let room = own.and_then(|own| own.exact("fo:min-height").or(own.exact("svg:height")));
        margins[side] += room.and_then(length).unwrap_or(0.0).clamp(0.0, 600.0);
    }
    Sheet {
        size: [
            size[0].unwrap_or(plain.size[0]).clamp(100.0, 6000.0),
            size[1].unwrap_or(plain.size[1]).clamp(100.0, 6000.0),
        ],
        margins,
        header,
        footer,
    }
}

pub fn open_text(bytes: &Arc<[u8]>) -> Result<Text, Failure> {
    let Parts { package, content, styles: source } = parts(bytes)?;
    let content = xml::parse(&content).ok_or(BROKEN)?;
    let source = xml::parse(&source).unwrap_or_default();
    let mut styles = Styles::default();
    styles.add(&source);
    styles.add(&content);
    let body = content.at(&["body", "text"]).ok_or(BROKEN)?;
    let pictures = Pictures::default();
    let mut reader =
        Reader { package, pictures, styles: &styles, notes: vec![], cut: false, page: None };

    let masters = source.child("master-styles");
    let standard = masters.and_then(|masters| {
        let named = masters.all("master-page").find(|page| page.get("name") == Some("Standard"));
        named.or_else(|| masters.child("master-page"))
    });
    let mut marks = Vec::new();
    body.every("soft-page-break", &mut marks);
    let mut pages = Pages::new(sheet(&source, standard), !marks.is_empty());
    let mut pieces = Vec::new();
    let mut before = 0.0;
    for it in body.elements() {
        reader.piece(it, &Place::default(), None, &mut pieces);
        for piece in pieces.drain(..) {
            match piece {
                Piece::Block(Block::Table(table)) => pages.add_table(table),
                Piece::Block(mut block) => {
                    if let Block::Paragraph(paragraph) = &mut block {
                        // Of two paragraphs, only the larger of the spaces between them counts.
                        paragraph.before = (paragraph.before - before).max(0.0);
                        before = paragraph.after;
                    }
                    pages.add(block);
                }
                Piece::Turn if pages.is_empty() => {}
                Piece::Turn => pages.turn(),
            }
        }
        pages.last().notes.append(&mut reader.notes);
        if pages.pages.len() > PAGES {
            pages.pages.truncate(PAGES);
            reader.cut = true;
            break;
        }
    }
    let mut pages = pages.pages;
    for (index, page) in pages.iter_mut().enumerate() {
        reader.page = Some(index + 1);
        let Page { header, footer, .. } = page;
        for (name, out) in [("header", header), ("footer", footer)] {
            if let Some(part) = standard.and_then(|standard| standard.child(name)) {
                *out = reader.blocks(part, &Place::default());
            }
        }
    }
    let notice = if reader.cut { CUT } else { SAID };
    Ok(Text { pages, fit: paged::Fit::default(), notice: Some(notice) })
}

pub fn open_slides(bytes: &Arc<[u8]>) -> Result<Deck, Failure> {
    let Parts { package, content, styles: source } = parts(bytes)?;
    let content = xml::parse(&content).ok_or(BROKEN)?;
    let source = xml::parse(&source).unwrap_or_default();
    let mut styles = Styles::default();
    styles.add(&source);
    styles.add(&content);
    let body = content.at(&["body", "presentation"]).ok_or(BROKEN)?;
    let pictures = Pictures::default();
    let mut reader =
        Reader { package, pictures, styles: &styles, notes: vec![], cut: false, page: None };
    let masters = source.child("master-styles");
    let pages: Vec<_> = body.all("page").collect();
    let master_of = |page: &Element<'_>| {
        let name = page.get("master-page-name");
        masters?.all("master-page").find(|master| master.get("name") == name)
    };
    let size = sheet(&source, pages.first().and_then(|page| master_of(page))).size;
    reader.cut = pages.len() > SLIDES;
    let slides = pages.iter().take(SLIDES).enumerate().map(|(index, page)| {
        reader.page = Some(index + 1);
        let master = master_of(page);
        let mut shapes = Vec::new();
        for it in master.into_iter().flat_map(Element::elements) {
            // Placeholders of a master only hold the slide's place.
            if it.get("class").is_none() {
                shape(&mut reader, it, &mut shapes);
            }
        }
        for it in page.elements() {
            shape(&mut reader, it, &mut shapes);
        }
        let ground = [Some(*page), master].into_iter().flatten().find_map(|page| {
            let name = page.get("style-name")?;
            let look = |property| {
                styles.property("drawing-page", name, "drawing-page-properties", property)
            };
            let fill = look("fill-color").filter(|_| look("fill") == Some("solid"));
            fill.and_then(styles::colour)
        });
        Slide { ground: Fill::Solid(ground.unwrap_or(Color::WHITE)), shapes }
    });
    let slides: Vec<_> = slides.collect();
    if slides.is_empty() {
        return Err(BROKEN.into());
    }
    let notice = if reader.cut { CUT } else { SAID };
    Ok(Deck { slides, size, fit: paged::Fit::default(), notice: Some(notice) })
}

fn shape(reader: &mut Reader<'_>, it: &Element<'_>, out: &mut Vec<Shape>) {
    let side = |name| it.exact(name).and_then(length);
    let form = match &*it.name {
        "g" => return it.elements().for_each(|it| shape(reader, it, out)),
        "line" | "connector" => Form::line(),
        "ellipse" | "circle" => Form::Ellipse,
        "custom-shape" => {
            let kind = it.child("enhanced-geometry").and_then(|own| own.get("type"));
            Form::named(kind.unwrap_or_default().trim_start_matches("ooxml-"))
        }
        "frame" | "rect" => Form::Rect,
        _ => return,
    };
    let line = [side("svg:x1"), side("svg:y1"), side("svg:x2"), side("svg:y2")];
    let (place, flip) = match line {
        [Some(x1), Some(y1), Some(x2), Some(y2)] => {
            ([x1.min(x2), y1.min(y2), (x2 - x1).abs(), (y2 - y1).abs()], [x2 < x1, y2 < y1])
        }
        _ => {
            let [x, y] = ["svg:x", "svg:y"].map(|name| side(name).unwrap_or(0.0));
            let [width, height] = ["svg:width", "svg:height"].map(|name| side(name).unwrap_or(0.0));
            let (turn, moved) = transform(it.exact("draw:transform").unwrap_or_default());
            if turn != 0.0 || moved != [0.0; 2] {
                // Turned about its corner here, about its middle when drawn.
                let (sin, cos) = turn.sin_cos();
                let middle = [
                    width / 2.0 * cos - height / 2.0 * sin,
                    width / 2.0 * sin + height / 2.0 * cos,
                ];
                let x = moved[0] + middle[0] - width / 2.0;
                let y = moved[1] + middle[1] - height / 2.0;
                let words = words(reader, it);
                let shape = Shape {
                    place: [x, y, width, height],
                    turn,
                    form,
                    words,
                    ..painted(reader, it)
                };
                return out.push(shape);
            }
            ([x, y, width, height], [false; 2])
        }
    };
    if let Some(table) = it.child("table") {
        let blocks = vec![Block::Table(reader.table(table))];
        let words = Some(Words { blocks, inset: [0.0; 4], anchor: Align::Start });
        return out.push(Shape { place, words, ..Shape::default() });
    }
    let mut done = Shape { place, flip, form, ..painted(reader, it) };
    if let Some(image) = it.child("image") {
        let Some(picture) = reader.picture(image) else { return };
        done.fill = Fill::Picture(picture, [0.0; 4]);
    } else {
        reader.cut |= it.child("object").is_some();
        done.words = words(reader, it);
    }
    out.push(done);
}

/// `rotate (0.5) translate (2cm 3cm)`, clockwise.
fn transform(source: &str) -> (f32, [f32; 2]) {
    let inside = |name: &str| {
        let (_, rest) = source.split_once(name)?;
        let (inside, _) = rest.split_once('(')?.1.split_once(')')?;
        Some(inside)
    };
    let turn = inside("rotate").and_then(|turn| turn.trim().parse::<f32>().ok()).unwrap_or(0.0);
    let mut moved = inside("translate").unwrap_or_default().split([' ', ',']).filter_map(length);
    (-turn, [moved.next().unwrap_or(0.0), moved.next().unwrap_or(0.0)])
}

/// The style of a shape: its family and its name.
fn styled<'a>(it: &'a Element<'_>) -> (&'static str, &'a str) {
    match it.exact("presentation:style-name") {
        Some(name) => ("presentation", name),
        None => ("graphic", it.exact("draw:style-name").unwrap_or_default()),
    }
}

fn painted(reader: &Reader<'_>, it: &Element<'_>) -> Shape {
    let (family, name) = styled(it);
    let look = reader.styles.graphic(family, name);
    Shape {
        fill: look.fill.unwrap_or_default(),
        line: look.line.flatten().filter(|_| it.name != "frame" || it.child("image").is_none()),
        ..Shape::default()
    }
}

fn words(reader: &mut Reader<'_>, it: &Element<'_>) -> Option<Words> {
    let (family, name) = styled(it);
    let styles = reader.styles;
    let look = styles.graphic(family, name);
    let place = Place {
        run: styles.run(family, name),
        para: styles.para(family, name),
        list: styles.list_of(family, name).map(str::to_owned),
        depth: 0,
    };
    let blocks = reader.blocks(it.child("text-box").unwrap_or(it), &place);
    let blank = blocks.iter().all(|block| match block {
        Block::Paragraph(paragraph) => paragraph.words.is_blank(),
        _ => false,
    });
    let plain = [9.4, 4.7, 9.4, 4.7];
    let inset =
        std::array::from_fn(|side| look.inset[side].unwrap_or(plain[side]).clamp(0.0, 1000.0));
    let anchor = look.anchor.unwrap_or(Align::Start);
    (!blank).then_some(Words { blocks, inset, anchor })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_turns_and_moves() {
        let (turn, moved) = transform("rotate (-0.5) translate (1in 0.5in)");
        assert_eq!((turn, moved), (0.5, [96.0, 48.0]));
        assert_eq!(transform(""), (0.0, [0.0; 2]));
    }
}
