//! Text in shapes: each level of a list takes its look from the slide, its layout, its master
//! and the deck, in that order.

use rune::{Align, Color};

use super::theme::Theme;
use crate::flow::{Block, Look, Paragraph, Shift};
use crate::office::package::Relations;
use crate::office::word::number;
use crate::office::xml::Element;
use crate::text::is_web;

/// Slide units to a pixel.
pub const EMU: f32 = 9525.0;
/// Of the text size, for a line that is called single.
const SINGLE: f32 = 1.2;

#[derive(Clone, Debug)]
enum Bullet {
    None,
    Letter(String),
    Number(String, u32),
}

/// A share of the text size, or pixels.
#[derive(Clone, Copy, Debug)]
enum Space {
    Share(f32),
    Exact(f32),
}

impl Space {
    fn read(element: &Element<'_>) -> Option<Self> {
        if let Some(share) = element.child("spcPct") {
            return share.number("val").map(|share| Self::Share(share / 100_000.0));
        }
        let points = element.child("spcPts")?.number("val")?;
        Some(Self::Exact(points / 75.0))
    }

    fn of(self, size: f32) -> f32 {
        match self {
            Self::Share(share) => share * size,
            Self::Exact(pixels) => pixels,
        }
    }
}

/// What one place says about a paragraph and its letters.
#[derive(Clone, Debug, Default)]
pub struct Level {
    align: Option<Align>,
    left: Option<f32>,
    indent: Option<f32>,
    before: Option<Space>,
    after: Option<Space>,
    line: Option<Space>,
    bullet: Option<Bullet>,
    letters: Letters,
}

#[derive(Clone, Debug, Default)]
struct Letters {
    size: Option<f32>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    caps: Option<bool>,
    shift: Option<Shift>,
    mono: Option<bool>,
    ink: Option<Color>,
}

impl Letters {
    fn read(it: &Element<'_>, theme: &Theme) -> Self {
        let on = |name| it.get(name).map(|value| matches!(value, "1" | "true"));
        let face = it.child("latin").and_then(|latin| latin.get("typeface"));
        Self {
            // Hundredths of a point.
            size: it.number("sz").map(|size| size.clamp(100.0, 40_000.0) / 75.0),
            bold: on("b"),
            italic: on("i"),
            underline: it.get("u").map(|line| line != "none"),
            strike: it.get("strike").map(|line| line != "noStrike"),
            caps: it.get("cap").map(|caps| caps == "all"),
            shift: it.number("baseline").map(|by| match by {
                by if by > 0.0 => Shift::Up,
                by if by < 0.0 => Shift::Down,
                _ => Shift::None,
            }),
            mono: face.map(crate::office::word::is_mono),
            ink: it.child("solidFill").and_then(|fill| theme.colour(fill, None)),
        }
    }

    fn over(self, under: &Self) -> Self {
        Self {
            size: self.size.or(under.size),
            bold: self.bold.or(under.bold),
            italic: self.italic.or(under.italic),
            underline: self.underline.or(under.underline),
            strike: self.strike.or(under.strike),
            caps: self.caps.or(under.caps),
            shift: self.shift.or(under.shift),
            mono: self.mono.or(under.mono),
            ink: self.ink.or(under.ink),
        }
    }
}

impl Level {
    pub fn inked(ink: Color, bold: bool) -> Self {
        let letters = Letters { ink: Some(ink), bold: bold.then_some(true), ..Letters::default() };
        Self { letters, ..Self::default() }
    }

    /// From `pPr`, or one level of a list style.
    pub fn read(it: &Element<'_>, theme: &Theme) -> Self {
        let space = |name| it.child(name).and_then(Space::read);
        let bullet = it.elements().find_map(|it| match &*it.name {
            "buNone" => Some(Bullet::None),
            "buChar" => Some(Bullet::Letter(it.get("char").unwrap_or("•").to_owned())),
            "buAutoNum" => {
                let first = it.number("startAt").map_or(1, |first| first as u32);
                Some(Bullet::Number(it.get("type").unwrap_or("arabicPeriod").to_owned(), first))
            }
            "buBlip" => Some(Bullet::Letter("•".into())),
            _ => None,
        });
        Self {
            align: it.get("algn").map(|align| match align {
                "ctr" => Align::Center,
                "r" => Align::End,
                _ => Align::Start,
            }),
            left: it.number("marL").map(|left| left / EMU),
            indent: it.number("indent").map(|indent| indent / EMU),
            before: space("spcBef"),
            after: space("spcAft"),
            line: space("lnSpc"),
            bullet,
            letters: it.child("defRPr").map(|it| Letters::read(it, theme)).unwrap_or_default(),
        }
    }

    pub fn over(self, under: &Self) -> Self {
        Self {
            align: self.align.or(under.align),
            left: self.left.or(under.left),
            indent: self.indent.or(under.indent),
            before: self.before.or(under.before),
            after: self.after.or(under.after),
            line: self.line.or(under.line),
            bullet: self.bullet.or_else(|| under.bullet.clone()),
            letters: self.letters.over(&under.letters),
        }
    }
}

/// The nine levels of a list style.
pub type Levels = [Level; 9];

pub fn levels(style: &Element<'_>, theme: &Theme) -> Levels {
    std::array::from_fn(|at| {
        let own = style.child(&format!("lvl{}pPr", at + 1)).or_else(|| style.child("defPPr"));
        own.map(|own| Level::read(own, theme)).unwrap_or_default()
    })
}

pub struct Setting<'a> {
    pub theme: &'a Theme,
    pub relations: &'a Relations,
    /// From what is nearest to the words to what is furthest.
    pub styles: Vec<&'a Levels>,
    /// Shrinks text that did not fit its shape, and the space between its lines.
    pub shrink: [f32; 2],
    /// The slide's number.
    pub number: usize,
}

/// The paragraphs of a text body.
pub fn read(body: &Element<'_>, setting: &Setting<'_>) -> Vec<Block> {
    let mut counts = [0; 9];
    let mut blocks: Vec<_> = body
        .all("p")
        .map(|paragraph| {
            Block::Paragraph(Box::new(read_paragraph(paragraph, setting, &mut counts)))
        })
        .collect();
    if let Some(Block::Paragraph(first)) = blocks.first_mut() {
        first.before = 0.0;
    }
    if let Some(Block::Paragraph(last)) = blocks.last_mut() {
        last.after = 0.0;
    }
    blocks
}

fn read_paragraph(it: &Element<'_>, setting: &Setting<'_>, counts: &mut [u32; 9]) -> Paragraph {
    let Setting { theme, relations, styles, shrink, number: slide } = setting;
    let own = it.child("pPr");
    let at = own.and_then(|own| own.number("lvl")).map_or(0, |at| (at as usize).min(8));
    let own = own.map(|own| Level::read(own, theme)).unwrap_or_default();
    let level = styles.iter().fold(own, |level, style| level.over(&style[at]));
    let [shrink, tighten] = *shrink;
    let sized = |letters: &Letters| letters.size.unwrap_or(24.0) * shrink;

    // The line is as tall as its first words, not as what the level would have been.
    let first = it.all("r").next().and_then(|run| run.child("rPr"));
    let first = first.or_else(|| it.child("endParaRPr"));
    let first = first.map(|it| Letters::read(it, theme)).unwrap_or_default().over(&level.letters);
    let size = sized(&first);
    let line = match level.line {
        Some(Space::Exact(pixels)) => pixels / size,
        Some(Space::Share(share)) => share * SINGLE * tighten,
        None => SINGLE * tighten,
    };
    let left = level.left.unwrap_or(0.0).clamp(0.0, 2000.0);
    let mut paragraph = Paragraph {
        size,
        line: line.clamp(0.6, 5.0),
        align: level.align.unwrap_or(Align::Start),
        left,
        indent: level.indent.unwrap_or(0.0).clamp(-left, 2000.0),
        before: level.before.map_or(0.0, |space| space.of(size)).clamp(0.0, 1000.0),
        after: level.after.map_or(0.0, |space| space.of(size)).clamp(0.0, 1000.0),
        ..Paragraph::default()
    };
    for run in it.elements() {
        let text = match &*run.name {
            "r" => run.child("t").map(Element::text).unwrap_or_default(),
            "br" => "\n".into(),
            "fld" if run.get("type") == Some("slidenum") => slide.to_string(),
            "fld" => run.child("t").map(Element::text).unwrap_or_default(),
            _ => continue,
        };
        let properties = run.child("rPr");
        let letters = properties.map(|it| Letters::read(it, theme)).unwrap_or_default();
        let letters = letters.over(&level.letters);
        let link = properties.and_then(|it| it.child("hlinkClick")?.get("id"));
        let link = link.and_then(|id| relations.get(id)).map(|relation| relation.target.as_str());
        let on = |it: Option<bool>| it == Some(true);
        let look = Look {
            bold: on(letters.bold),
            italic: on(letters.italic),
            underline: on(letters.underline),
            strike: on(letters.strike),
            mono: on(letters.mono),
            shift: letters.shift.unwrap_or_default(),
            size: Some(sized(&letters)).filter(|own| (own - size).abs() > 0.1),
            ink: letters.ink,
            ..Look::default()
        };
        let text = if on(letters.caps) { text.to_uppercase() } else { text };
        paragraph.words.push(&text, &look, link.filter(|link| is_web(link)));
    }
    counts[at + 1..].fill(0);
    if paragraph.words.is_blank() {
        return paragraph;
    }
    match &level.bullet {
        Some(Bullet::Letter(letter)) => {
            counts[at] = 0;
            let plain = letter.chars().all(|c| !matches!(c, '\u{e000}'..='\u{f8ff}' | '§' | 'Ø'));
            let letter = if plain { letter.clone() } else { "•".into() };
            paragraph.marker = Some(letter);
        }
        Some(Bullet::Number(kind, first)) => {
            let count = first + counts[at];
            counts[at] += 1;
            paragraph.marker = Some(numbered(kind, count));
        }
        Some(Bullet::None) | None => counts[at] = 0,
    }
    if paragraph.marker.is_some() {
        // A marker hangs in the indent, so it needs one.
        paragraph.left = paragraph.left.max(size * 0.9);
    }
    paragraph
}

/// `arabicPeriod`, `alphaLcParenR` and the like.
fn numbered(kind: &str, count: u32) -> String {
    let format = match kind {
        kind if kind.starts_with("alphaLc") => "lowerLetter",
        kind if kind.starts_with("alphaUc") => "upperLetter",
        kind if kind.starts_with("romanLc") => "lowerRoman",
        kind if kind.starts_with("romanUc") => "upperRoman",
        _ => "decimal",
    };
    let count = number(count, format);
    match kind {
        kind if kind.ends_with("ParenBoth") => format!("({count})"),
        kind if kind.ends_with("ParenR") => format!("{count})"),
        kind if kind.ends_with("Period") => format!("{count}."),
        _ => count,
    }
}
