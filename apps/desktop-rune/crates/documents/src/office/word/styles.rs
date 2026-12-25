//! How Word text looks: defaults, then styles and what they are based on, then what a
//! paragraph or run says for itself.

use std::collections::HashMap;

use rune::{Align, Color};

use crate::flow::{Look, Paragraph, Shift};
use crate::office::xml::Element;

/// Of the text size, for a line that is called single.
const SINGLE: f32 = 1.2;

pub fn points(twentieths: f32) -> f32 {
    twentieths / 15.0
}

/// `1`, `true` and nothing at all all mean yes.
fn on(element: &Element<'_>) -> bool {
    !matches!(element.get("val"), Some("0" | "false" | "off" | "none"))
}

pub fn colour(value: &str) -> Option<Color> {
    if value.len() != 6 {
        return None;
    }
    u32::from_str_radix(value, 16).ok().map(Color::srgb)
}

fn highlight(name: &str) -> Option<Color> {
    Some(Color::srgb(match name {
        "yellow" => 0xffff00,
        "green" => 0x00ff00,
        "cyan" => 0x00ffff,
        "magenta" => 0xff00ff,
        "blue" => 0x0000ff,
        "red" => 0xff0000,
        "darkBlue" => 0x000080,
        "darkCyan" => 0x008080,
        "darkGreen" => 0x008000,
        "darkMagenta" => 0x800080,
        "darkRed" => 0x800000,
        "darkYellow" => 0x808000,
        "darkGray" => 0x808080,
        "lightGray" => 0xc0c0c0,
        "black" => 0x000000,
        _ => return None,
    }))
}

/// The fill of a shaded paragraph, cell or run.
pub fn shade(element: &Element<'_>) -> Option<Color> {
    colour(element.child("shd")?.get("fill")?)
}

#[derive(Clone, Debug, Default)]
pub struct Run {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<bool>,
    pub strike: Option<bool>,
    pub caps: Option<bool>,
    pub hidden: Option<bool>,
    pub mono: Option<bool>,
    pub shift: Option<Shift>,
    pub size: Option<f32>,
    pub ink: Option<Color>,
    pub mark: Option<Color>,
}

impl Run {
    pub fn read(properties: &Element<'_>) -> Self {
        let mut run = Self::default();
        for it in properties.elements() {
            match &*it.name {
                "b" => run.bold = Some(on(it)),
                "i" => run.italic = Some(on(it)),
                "u" => run.underline = Some(on(it)),
                "strike" | "dstrike" => run.strike = Some(on(it)),
                "caps" => run.caps = Some(on(it)),
                "vanish" => run.hidden = Some(on(it)),
                "sz" => run.size = it.number("val").map(|half| half.clamp(2.0, 400.0) * 2.0 / 3.0),
                "color" => run.ink = it.get("val").and_then(colour),
                "highlight" => run.mark = it.get("val").and_then(highlight),
                "shd" => run.mark = run.mark.or_else(|| it.get("fill").and_then(colour)),
                "rFonts" => run.mono = it.get("ascii").map(is_mono),
                "vertAlign" => {
                    run.shift = Some(match it.get("val") {
                        Some("superscript") => Shift::Up,
                        Some("subscript") => Shift::Down,
                        _ => Shift::None,
                    });
                }
                _ => {}
            }
        }
        run
    }

    /// `self` where it says something, `under` elsewhere.
    pub fn over(self, under: &Self) -> Self {
        Self {
            bold: self.bold.or(under.bold),
            italic: self.italic.or(under.italic),
            underline: self.underline.or(under.underline),
            strike: self.strike.or(under.strike),
            caps: self.caps.or(under.caps),
            hidden: self.hidden.or(under.hidden),
            mono: self.mono.or(under.mono),
            shift: self.shift.or(under.shift),
            size: self.size.or(under.size),
            ink: self.ink.or(under.ink),
            mark: self.mark.or(under.mark),
        }
    }

    pub fn size(&self) -> f32 {
        self.size.unwrap_or(40.0 / 3.0)
    }

    pub fn is_caps(&self) -> bool {
        self.caps == Some(true)
    }

    pub fn is_hidden(&self) -> bool {
        self.hidden == Some(true)
    }

    /// The look of words in a paragraph set at `size`.
    pub fn look(&self, size: f32) -> Look {
        Look {
            bold: self.bold == Some(true),
            italic: self.italic == Some(true),
            underline: self.underline == Some(true),
            strike: self.strike == Some(true),
            mono: self.mono == Some(true),
            code: false,
            shift: self.shift.unwrap_or_default(),
            size: Some(self.size()).filter(|own| (own - size).abs() > 0.1),
            ink: self.ink,
            mark: self.mark,
        }
    }
}

pub fn is_mono(font: &str) -> bool {
    let font = font.to_ascii_lowercase();
    ["mono", "courier", "consolas", "menlo", "code"].iter().any(|name| font.contains(name))
}

#[derive(Clone, Debug, Default)]
pub struct Para {
    pub align: Option<Align>,
    pub left: Option<f32>,
    pub right: Option<f32>,
    /// Before the first line, negative when it hangs.
    pub first: Option<f32>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    /// A share of the text size, or an exact height.
    pub line: Option<Line>,
    /// A list and the level in it.
    pub list: Option<String>,
    pub level: Option<usize>,
    pub fill: Option<Color>,
    pub outline: Option<u8>,
    pub new_page: Option<bool>,
    /// No space between paragraphs of the same style.
    pub close: Option<bool>,
}

#[derive(Clone, Copy, Debug)]
pub enum Line {
    Share(f32),
    Exact(f32),
    AtLeast(f32),
}

impl Para {
    pub fn read(properties: &Element<'_>) -> Self {
        let mut para = Self { fill: shade(properties), ..Self::default() };
        for it in properties.elements() {
            match &*it.name {
                "jc" => {
                    para.align = Some(match it.get("val") {
                        Some("center") => Align::Center,
                        Some("right" | "end") => Align::End,
                        _ => Align::Start,
                    });
                }
                "ind" => {
                    let side = |name| it.number(name).map(points);
                    para.left = side("left").or_else(|| side("start"));
                    para.right = side("right").or_else(|| side("end"));
                    let hanging = side("hanging").map(|hanging| -hanging);
                    para.first = hanging.or_else(|| side("firstLine"));
                }
                "spacing" => {
                    para.before = it.number("before").map(points);
                    para.after = it.number("after").map(points);
                    para.line = it.number("line").map(|line| match it.get("lineRule") {
                        Some("exact") => Line::Exact(points(line)),
                        Some("atLeast") => Line::AtLeast(points(line)),
                        _ => Line::Share(line / 240.0),
                    });
                }
                "numPr" => {
                    let own = |name| it.child(name).and_then(|own| own.get("val"));
                    para.list = own("numId").map(str::to_owned);
                    para.level = own("ilvl").and_then(|level| level.parse().ok());
                }
                "outlineLvl" => {
                    let level = it.number("val").filter(|level| (0.0..6.0).contains(level));
                    para.outline = level.map(|level| level as u8 + 1);
                }
                "pageBreakBefore" => para.new_page = Some(on(it)),
                "contextualSpacing" => para.close = Some(on(it)),
                _ => {}
            }
        }
        para
    }

    pub fn over(self, under: &Self) -> Self {
        Self {
            align: self.align.or(under.align),
            left: self.left.or(under.left),
            right: self.right.or(under.right),
            first: self.first.or(under.first),
            before: self.before.or(under.before),
            after: self.after.or(under.after),
            line: self.line.or(under.line),
            list: self.list.or_else(|| under.list.clone()),
            level: self.level.or(under.level),
            fill: self.fill.or(under.fill),
            outline: self.outline.or(under.outline),
            new_page: self.new_page.or(under.new_page),
            close: self.close.or(under.close),
        }
    }

    /// An empty paragraph laid out like this, its words set at `size`.
    pub fn paragraph(&self, size: f32) -> Paragraph {
        let line = match self.line {
            Some(Line::Share(share)) => (share * SINGLE).clamp(0.8, 6.0),
            Some(Line::Exact(height)) => (height / size).clamp(0.8, 10.0),
            Some(Line::AtLeast(height)) => (height / size).clamp(SINGLE, 10.0),
            None => SINGLE,
        };
        let limit = |side: Option<f32>| side.unwrap_or(0.0).clamp(0.0, 600.0);
        Paragraph {
            size,
            line,
            align: self.align.unwrap_or(Align::Start),
            left: limit(self.left),
            right: limit(self.right),
            indent: self.first.unwrap_or(0.0).clamp(-limit(self.left), 400.0),
            before: limit(self.before),
            after: limit(self.after),
            fill: self.fill,
            heading: self.outline.unwrap_or(0),
            ..Paragraph::default()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Style {
    pub run: Run,
    pub para: Para,
    pub lines: bool,
    /// A table's first row.
    pub head: Head,
}

#[derive(Clone, Debug, Default)]
pub struct Head {
    pub run: Run,
    pub fill: Option<Color>,
}

#[derive(Default)]
pub struct Styles {
    pub base: Style,
    styles: HashMap<String, Style>,
    plain: Option<String>,
}

/// Whether a table's borders are drawn.
pub fn has_lines(properties: &Element<'_>) -> bool {
    let borders = properties.child("tblBorders");
    borders.is_some_and(|borders| {
        borders.elements().any(|side| !matches!(side.get("val"), Some("nil" | "none") | None))
    })
}

impl Styles {
    pub fn read(root: &Element<'_>) -> Self {
        let run = |element: &Element<'_>| element.child("rPr").map(Run::read).unwrap_or_default();
        let para = |element: &Element<'_>| element.child("pPr").map(Para::read).unwrap_or_default();
        let mut base = Style::default();
        if let Some(defaults) = root.child("docDefaults") {
            base.run = defaults.child("rPrDefault").map(run).unwrap_or_default();
            base.para = defaults.child("pPrDefault").map(para).unwrap_or_default();
        }
        let all: HashMap<_, _> =
            root.all("style").filter_map(|style| Some((style.get("styleId")?, style))).collect();
        let mut styles = HashMap::with_capacity(all.len());
        for (&id, &style) in &all {
            let mut done = Style::default();
            let mut next = Some(style);
            // Styles that are based on each other in a ring end here.
            for _ in 0..12 {
                let Some(style) = next else { break };
                done.run = done.run.over(&run(style));
                done.para = done.para.over(&para(style));
                done.lines |= style.child("tblPr").is_some_and(has_lines);
                for part in style.all("tblStylePr") {
                    let cell = part.child("tcPr");
                    done.lines |= cell.is_some_and(|cell| cell.child("tcBorders").is_some());
                    if part.get("type") == Some("firstRow") {
                        done.head.run = std::mem::take(&mut done.head.run).over(&run(part));
                        done.head.fill = done.head.fill.or_else(|| shade(cell?));
                    }
                }
                next = style
                    .child("basedOn")
                    .and_then(|base| base.get("val"))
                    .and_then(|base| all.get(base).copied());
            }
            styles.insert(id.to_owned(), done);
        }
        let plain = root.all("style").find(|style| {
            style.get("type") == Some("paragraph")
                && matches!(style.get("default"), Some("1" | "true"))
        });
        let plain = plain.and_then(|style| style.get("styleId")).map(str::to_owned);
        Self { base, styles, plain }
    }

    pub fn get(&self, id: &str) -> Option<&Style> {
        self.styles.get(id)
    }

    /// The style of a paragraph that names none.
    pub fn plain(&self) -> Option<&str> {
        self.plain.as_deref()
    }
}
