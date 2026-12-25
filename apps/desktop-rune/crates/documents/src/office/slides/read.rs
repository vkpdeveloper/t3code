//! Reads the parts of a pptx into shapes.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rune::{Align, Color};

use super::theme::{Theme, turn};
use super::words::{self, EMU, Level, Levels, Setting, levels};
use super::{Deck, Fill, Form, Shape, Slide, Words};
use crate::flow::{Block, Table, TableCell};
use crate::office::package::{Package, Pictures, Relations};
use crate::office::xml::{self, Element};
use crate::office::{BROKEN, CUT, chart, paged};
use crate::state::Failure;

const SLIDES: usize = 500;
const SHAPES: usize = 100_000;
/// The table style PowerPoint gives new tables, which files name but do not spell out.
const PLAIN_TABLE: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

/// A part of the package, with where it points.
struct Part {
    root: Element<'static>,
    relations: Relations,
}

/// A layout or master, and what its slides take from it.
struct Under {
    part: Rc<Part>,
    /// Title, body and other text.
    texts: [Levels; 3],
}

pub fn open(bytes: &Arc<[u8]>) -> Result<Deck, Failure> {
    let mut package = Package::open(bytes)?;
    let relations = package.relations("");
    let main = relations.values().find(|relation| relation.kind == "officeDocument");
    let main = main.map_or("ppt/presentation.xml", |relation| &relation.target).to_owned();
    let mut parts = Parts { package, read: HashMap::new() };
    let deck = parts.get(&main).ok_or(BROKEN)?;
    let size = deck.root.child("sldSz");
    let size = size.and_then(|size| Some([size.number("cx")?, size.number("cy")?]));
    let size =
        size.unwrap_or([9_144_000.0, 6_858_000.0]).map(|side| (side / EMU).clamp(50.0, 6000.0));
    let ids = deck.root.child("sldIdLst").into_iter().flat_map(|list| list.all("sldId"));
    let paths = ids.filter_map(|id| {
        // `id` alone is the slide's own number.
        Some(deck.relations.get(id.exact("r:id")?)?.target.clone())
    });
    let paths: Vec<_> = paths.collect();
    if paths.is_empty() {
        return Err(BROKEN.into());
    }
    if paths.len() > SLIDES {
        return Err("Preview limited to presentations with 1 to 500 slides.".into());
    }
    let mut reader = Reader {
        parts,
        pictures: Pictures::default(),
        deck: deck.clone(),
        left: SHAPES,
        cut: false,
    };
    let slides = paths.iter().enumerate().map(|(index, path)| reader.slide(path, index + 1));
    let slides: Vec<_> = slides.collect();
    let notice = reader.cut.then_some(CUT);
    Ok(Deck { slides, size, fit: paged::Fit::default(), notice })
}

struct Parts {
    package: Package,
    read: HashMap<String, Option<Rc<Part>>>,
}

impl Parts {
    fn load(&mut self, path: &str) -> Option<Rc<Part>> {
        let source = self.package.text(path)?;
        let root = xml::parse(&source)?.into_owned();
        Some(Rc::new(Part { root, relations: self.package.relations(path) }))
    }

    /// A part several slides share.
    fn get(&mut self, path: &str) -> Option<Rc<Part>> {
        if let Some(part) = self.read.get(path) {
            return part.clone();
        }
        let part = self.load(path);
        self.read.insert(path.to_owned(), part.clone());
        part
    }

    fn beside(&mut self, part: &Part, kind: &str) -> Option<Rc<Part>> {
        let path = part.relations.values().find(|relation| relation.kind == kind)?.target.clone();
        self.get(&path)
    }
}

struct Reader {
    parts: Parts,
    pictures: Pictures,
    deck: Rc<Part>,
    /// How many more shapes may be read.
    left: usize,
    cut: bool,
}

/// What the shapes of one slide are read with.
struct Scene<'a> {
    theme: Theme,
    layout: Option<Rc<Part>>,
    master: Option<Under>,
    deck: Levels,
    number: usize,
    /// The part these shapes are in.
    part: &'a Part,
    /// Placeholders on a layout or master only hold the slide's place.
    under: bool,
}

/// Where a group puts what is in it.
#[derive(Clone, Copy)]
struct Frame {
    scale: [f32; 2],
    shift: [f32; 2],
}

const WHOLE: Frame = Frame { scale: [1.0; 2], shift: [0.0; 2] };

impl Frame {
    fn place(&self, [x, y, width, height]: [f32; 4]) -> [f32; 4] {
        let [across, down] = self.scale;
        [x * across + self.shift[0], y * down + self.shift[1], width * across, height * down]
    }
}

/// `xfrm`, in pixels.
fn place(it: &Element<'_>, [at, size]: [&str; 2]) -> Option<[f32; 4]> {
    let (at, size) = (it.child(at)?, it.child(size)?);
    let sides = [at.number("x")?, at.number("y")?, size.number("cx")?, size.number("cy")?];
    Some(sides.map(|side| (side / EMU).clamp(-100_000.0, 100_000.0)))
}

/// The kind and number that tie a placeholder to the one it stands in for.
fn holder<'a>(shape: &'a Element<'_>) -> Option<(&'a str, Option<&'a str>)> {
    let own = shape.elements().find(|it| it.name.starts_with("nv"))?.child("nvPr")?.child("ph")?;
    let kind = match own.get("type").unwrap_or("body") {
        "ctrTitle" => "title",
        "subTitle" | "obj" => "body",
        kind => kind,
    };
    Some((kind, own.get("idx")))
}

fn stand_in<'a>(part: &'a Part, kind: &str, number: Option<&str>) -> Option<&'a Element<'static>> {
    let shapes = || part.root.at(&["cSld", "spTree"]).into_iter().flat_map(Element::elements);
    let same = |it: &&Element<'_>| {
        number.is_some() && holder(it).is_some_and(|(_, other)| other == number)
    };
    let like = |it: &&Element<'_>| holder(it).is_some_and(|(other, _)| other == kind);
    shapes().find(same).or_else(|| shapes().find(like))
}

impl Reader {
    fn slide(&mut self, path: &str, number: usize) -> Slide {
        let Some(part) = self.parts.load(path) else {
            self.cut = true;
            return Slide { ground: Fill::Solid(Color::WHITE), shapes: Vec::new() };
        };
        let layout = self.parts.beside(&part, "slideLayout");
        let master = layout.as_ref().and_then(|layout| self.parts.beside(layout, "slideMaster"));
        let theme = master.as_ref().and_then(|master| self.parts.beside(master, "theme"));
        let mut theme = theme.map(|theme| Theme::read(&theme.root)).unwrap_or_default();
        if let Some(map) = master.as_ref().and_then(|master| master.root.child("clrMap")) {
            theme.map(map);
        }
        for part in layout.iter().chain([&part]) {
            if let Some(map) = part.root.at(&["clrMapOvr", "overrideClrMapping"]) {
                theme.map(map);
            }
        }
        let texts = |part: &Rc<Part>| {
            let styles = part.root.child("txStyles");
            ["titleStyle", "bodyStyle", "otherStyle"].map(|name| {
                let style = styles.and_then(|styles| styles.child(name));
                style.map(|style| levels(style, &theme)).unwrap_or_default()
            })
        };
        let deck = self.deck.root.child("defaultTextStyle");
        let deck = deck.map(|style| levels(style, &theme)).unwrap_or_default();
        let master = master.map(|part| Under { texts: texts(&part), part });

        let mut ground = Fill::Solid(Color::WHITE);
        let mut shapes = Vec::new();
        let hidden = |part: &Part| part.root.get("showMasterSp") == Some("0");
        let bare = hidden(&part);
        let layers = [
            master.as_ref().map(|master| {
                (master.part.clone(), bare || layout.as_ref().is_some_and(|it| hidden(it)))
            }),
            layout.clone().map(|layout| (layout, bare)),
            Some((part.clone(), false)),
        ];
        let mut scene = Scene { theme, layout, master, deck, number, part: &part, under: true };
        for (layer, bare) in layers.iter().flatten() {
            scene.part = layer;
            scene.under = !Rc::ptr_eq(layer, &part);
            let Some(content) = layer.root.child("cSld") else { continue };
            if let Some(own) = content.child("bg").and_then(|it| self.ground(it, &scene)) {
                ground = own;
            }
            if let Some(tree) = content.child("spTree").filter(|_| !bare) {
                self.tree(tree, &scene, WHOLE, &mut shapes);
            }
        }
        Slide { ground, shapes }
    }

    fn ground(&mut self, it: &Element<'_>, scene: &Scene<'_>) -> Option<Fill> {
        if let Some(named) = it.child("bgRef") {
            return scene.theme.colour(named, None).map(Fill::Solid);
        }
        self.fill(it.child("bgPr")?, None, scene)
    }

    fn fill(&mut self, it: &Element<'_>, own: Option<Color>, scene: &Scene<'_>) -> Option<Fill> {
        match it.child("blipFill") {
            Some(picture) => self.picture(picture, scene),
            None => scene.theme.fill(it, own),
        }
    }

    fn picture(&mut self, it: &Element<'_>, scene: &Scene<'_>) -> Option<Fill> {
        let id = it.child("blip")?.get("embed")?;
        let path = scene.part.relations.get(id)?.target.clone();
        let Some(picture) = self.pictures.read(&mut self.parts.package, path) else {
            self.cut = true;
            return None;
        };
        let cut = |side| {
            let cut = it.child("srcRect").and_then(|cut| cut.number(side));
            cut.unwrap_or(0.0).clamp(-100_000.0, 95_000.0) / 100_000.0
        };
        Some(Fill::Picture(picture, ["l", "t", "r", "b"].map(cut)))
    }

    fn tree(&mut self, tree: &Element<'_>, scene: &Scene<'_>, frame: Frame, out: &mut Vec<Shape>) {
        for it in tree.elements() {
            if self.left == 0 {
                self.cut = true;
                return;
            }
            self.left -= 1;
            match &*it.name {
                "sp" | "cxnSp" | "pic" => {
                    if !(scene.under && holder(it).is_some()) {
                        let shape = self.shape(it, scene, frame);
                        out.extend(shape);
                    }
                }
                "grpSp" => {
                    let own = it.at(&["grpSpPr", "xfrm"]);
                    let own = own.and_then(|own| {
                        let outer = place(own, ["off", "ext"])?;
                        Some((frame.place(outer), place(own, ["chOff", "chExt"])?))
                    });
                    let inner = own.map_or(frame, |(outer, inner)| {
                        let scale = [2, 3].map(|side| {
                            if inner[side].abs() < 0.01 { 1.0 } else { outer[side] / inner[side] }
                        });
                        let shift = [0, 1].map(|side| outer[side] - inner[side] * scale[side]);
                        Frame { scale, shift }
                    });
                    self.tree(it, scene, inner, out);
                }
                "graphicFrame" => self.graphic(it, scene, frame, out),
                "AlternateContent" => {
                    let count = out.len();
                    for way in ["Choice", "Fallback"].into_iter().filter_map(|way| it.child(way)) {
                        self.tree(way, scene, frame, out);
                        if out.len() > count {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn shape(&mut self, it: &Element<'_>, scene: &Scene<'_>, frame: Frame) -> Option<Shape> {
        let properties = it.child("spPr")?;
        let holder = holder(it);
        let layout =
            holder.and_then(|(kind, number)| stand_in(scene.layout.as_ref()?, kind, number));
        // A master has one of each kind, and numbers of its own.
        let master =
            holder.and_then(|(kind, _)| stand_in(&scene.master.as_ref()?.part, kind, None));
        let above = [Some(it), layout, master];
        let moved = above.into_iter().flatten().find_map(|it| it.at(&["spPr", "xfrm"]));
        let moved = moved?;
        let [x, y, width, height] = frame.place(place(moved, ["off", "ext"])?);
        let flipped = |side| matches!(moved.get(side), Some("1" | "true"));

        let style = it.child("style");
        let named = |name: &str| {
            let own = style?.child(name)?;
            (own.get("idx") != Some("0")).then(|| scene.theme.colour(own, None))?
        };
        let named_fill = named("fillRef");
        let mut fill = if it.name == "pic" {
            self.picture(it.child("blipFill")?, scene)
        } else {
            let own = self.fill(properties, named_fill, scene);
            let stood = [layout, master].into_iter().flatten().filter_map(|it| it.child("spPr"));
            own.or_else(|| stood.into_iter().find_map(|it| scene.theme.fill(it, None)))
        };
        if fill.is_none() {
            fill = named_fill.map(Fill::Solid);
        }
        let line = properties.child("ln");
        let size = line.and_then(|line| line.number("w")).map_or(1.0, |size| size / EMU);
        let color = match line.and_then(|line| scene.theme.fill(line, named("lnRef"))) {
            Some(Fill::Solid(color)) => Some(color),
            Some(Fill::Gradient(_, stops)) => stops.first().map(|(_, color)| *color),
            Some(_) => None,
            None => named("lnRef"),
        };
        let form = Form::read(properties, [width, height]);
        let words = it.child("txBody").and_then(|body| {
            let bodies = [layout, master].map(|it| it.and_then(|it| it.child("txBody")));
            let kind = holder.map(|(kind, _)| kind);
            text(body, bodies, kind, named("fontRef"), scene)
        });
        Some(Shape {
            place: [x, y, width, height],
            turn: moved.number("rot").map_or(0.0, turn),
            flip: [flipped("flipH"), flipped("flipV")],
            form,
            fill: fill.unwrap_or_default(),
            line: color.map(|color| (size.clamp(0.0, 200.0), color)),
            words,
            chart: None,
        })
    }

    fn graphic(&mut self, it: &Element<'_>, scene: &Scene<'_>, frame: Frame, out: &mut Vec<Shape>) {
        let Some(area) = it.child("xfrm").and_then(|own| place(own, ["off", "ext"])) else {
            return;
        };
        let area = frame.place(area);
        let Some(data) = it.at(&["graphic", "graphicData"]) else {
            return;
        };
        if let Some(table) = data.child("tbl") {
            let blocks = vec![Block::Table(read_table(table, scene))];
            let words = Some(Words { blocks, inset: [0.0; 4], anchor: Align::Start });
            out.push(Shape { place: area, words, ..Shape::default() });
            return;
        }
        if let Some(path) = data.child("chart").and_then(|it| it.get("id")) {
            let path = scene.part.relations.get(path).map(|relation| &*relation.target);
            let package = &mut self.parts.package;
            let chart = path.and_then(|path| chart::open(package, path, &scene.theme));
            self.cut |= chart.is_none();
            let chart = chart.map(Box::new);
            out.push(Shape { place: area, chart, ..Shape::default() });
            return;
        }
        // Diagrams come with a drawing of themselves.
        let drawings: Vec<_> = scene
            .part
            .relations
            .values()
            .filter(|relation| relation.kind == "diagramDrawing")
            .map(|relation| relation.target.clone())
            .collect();
        if data.child("relIds").is_some()
            && let [path] = &*drawings
            && let Some(part) = self.parts.load(path)
            && let Some(tree) = part.root.child("spTree")
        {
            let shift = [area[0], area[1]];
            let inner = Scene {
                theme: scene.theme.clone(),
                layout: None,
                master: None,
                deck: scene.deck.clone(),
                number: scene.number,
                part: &part,
                under: false,
            };
            return self.tree(tree, &inner, Frame { scale: frame.scale, shift }, out);
        }
        self.cut = true;
    }
}

fn text(
    body: &Element<'_>,
    [layout, master]: [Option<&Element<'_>>; 2],
    kind: Option<&str>,
    ink: Option<Color>,
    scene: &Scene<'_>,
) -> Option<Words> {
    let own = |body: Option<&Element<'_>>| {
        let style = body.and_then(|body| body.child("lstStyle"));
        style.map(|style| levels(style, &scene.theme))
    };
    let lists = [own(Some(body)), own(layout), own(master)];
    let ink = ink.map(|ink| std::array::from_fn(|_| Level::inked(ink, false)));
    let texts = scene.master.as_ref().map(|master| match kind {
        Some("title") => &master.texts[0],
        Some("body") => &master.texts[1],
        _ => &master.texts[2],
    });
    let mut styles: Vec<&Levels> = lists.iter().flatten().collect();
    styles.extend(&ink);
    styles.extend(texts);
    styles.push(&scene.deck);

    let boxes = [Some(body), layout, master].map(|body| body.and_then(|it| it.child("bodyPr")));
    let said = |name: &str| boxes.iter().flatten().find_map(|it| it.get(name));
    let side = |name, or: f32| {
        let own = said(name).and_then(|own| own.parse::<f32>().ok());
        own.map_or(or, |own| (own / EMU).clamp(0.0, 1000.0))
    };
    let shrunk = boxes[0].and_then(|it| it.child("normAutofit"));
    let share = |name| shrunk.and_then(|it| it.number(name)).map(|share| share / 100_000.0);
    let shrink = [
        share("fontScale").unwrap_or(1.0).clamp(0.1, 1.0),
        1.0 - share("lnSpcReduction").unwrap_or(0.0).clamp(0.0, 0.8),
    ];
    let setting = Setting {
        theme: &scene.theme,
        relations: &scene.part.relations,
        styles,
        shrink,
        number: scene.number,
    };
    let blocks = words::read(body, &setting);
    let blank = blocks.iter().all(|block| match block {
        Block::Paragraph(paragraph) => paragraph.words.is_blank(),
        _ => false,
    });
    if blank {
        return None;
    }
    let anchor = match said("anchor") {
        Some("ctr") => Align::Center,
        Some("b") => Align::End,
        _ => Align::Start,
    };
    let inset = [side("lIns", 9.6), side("tIns", 4.8), side("rIns", 9.6), side("bIns", 4.8)];
    Some(Words { blocks, inset, anchor })
}

fn read_table(it: &Element<'_>, scene: &Scene<'_>) -> Table {
    let own = it.child("tblPr");
    let on = |name| own.and_then(|own| own.get(name)).is_some_and(|on| matches!(on, "1" | "true"));
    let plain = own.and_then(|own| own.child("tableStyleId")).map(Element::text);
    let plain = plain.is_some_and(|style| style == PLAIN_TABLE);
    let accent = xml::parse(r#"<fill><schemeClr val="accent1"/></fill>"#);
    let accent = accent.and_then(|accent| scene.theme.colour(&accent, None)).filter(|_| plain);
    let widths = it.child("tblGrid").into_iter().flat_map(|grid| grid.all("gridCol"));
    let widths: Vec<_> = widths.map(|col| col.number("w").unwrap_or(1.0).max(1.0)).collect();
    let mut heights = Vec::new();
    let mut rows = Vec::new();
    for (index, row) in it.all("tr").enumerate() {
        heights.push(row.number("h").map_or(0.0, |height| (height / EMU).clamp(0.0, 5000.0)));
        let head = index == 0 && on("firstRow");
        let band = on("bandRow") && (index + usize::from(!on("firstRow"))) % 2 == 1;
        let ground = accent.map(|accent| match (head, band) {
            (true, _) => accent,
            (_, true) => accent.mix(Color::WHITE, 0.6),
            _ => accent.mix(Color::WHITE, 0.8),
        });
        let mut cells = Vec::new();
        for cell in row.all("tc") {
            if cell.get("hMerge").is_some_and(|on| on == "1") {
                continue;
            }
            let cols = cell.number("gridSpan").map_or(1, |cols| (cols as usize).clamp(1, 200));
            let joined = cell.get("vMerge").is_some_and(|on| on == "1");
            let fill = cell.child("tcPr").and_then(|own| scene.theme.fill(own, None));
            let fill = match fill {
                Some(Fill::Solid(color)) => Some(color),
                Some(_) => None,
                None => ground,
            };
            let ink = (head && accent.is_some())
                .then(|| std::array::from_fn(|_| Level::inked(Color::WHITE, true)));
            let mut styles: Vec<&Levels> = ink.iter().collect();
            styles.push(&scene.deck);
            let setting = Setting {
                theme: &scene.theme,
                relations: &scene.part.relations,
                styles,
                shrink: [1.0; 2],
                number: scene.number,
            };
            let body = cell.child("txBody").filter(|_| !joined);
            let blocks = body.map(|body| words::read(body, &setting)).unwrap_or_default();
            cells.push(TableCell { blocks, cols, joined, fill });
        }
        rows.push(cells);
    }
    let table = Table::sized(rows);
    let widths = if widths.len() >= table.widths.len() { widths } else { table.widths };
    Table { widths, heights, ..table }
}
