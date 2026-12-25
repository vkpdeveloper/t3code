//! Styles of OpenDocument files: a name in a family, what it is based on, then the family's own.

use std::collections::HashMap;

use rune::{Align, Color};

use crate::flow::Shift;
use crate::office::slides::Fill;
use crate::office::word::{Line, Para, Run, is_mono};
use crate::office::xml::Element;

/// `2.5cm`, `12pt` and the like, in pixels.
pub fn length(value: &str) -> Option<f32> {
    let value = value.trim();
    let digits = value.trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%');
    let unit = match &value[digits.len()..] {
        "in" => 96.0,
        "cm" => 96.0 / 2.54,
        "mm" => 96.0 / 25.4,
        "pt" => 96.0 / 72.0,
        "pc" => 16.0,
        "px" => 1.0,
        _ => return None,
    };
    let number: f32 = digits.parse().ok()?;
    Some((number * unit).clamp(-100_000.0, 100_000.0))
}

pub fn colour(value: &str) -> Option<Color> {
    let value = value.strip_prefix('#').filter(|value| value.len() == 6)?;
    u32::from_str_radix(value, 16).ok().map(Color::srgb)
}

fn share(value: &str) -> Option<f32> {
    value.strip_suffix('%')?.trim().parse::<f32>().ok().map(|share| share / 100.0)
}

fn read_run(it: &Element<'_>) -> Run {
    let drawn = |name| it.get(name).map(|line| line != "none");
    let shift = it.get("text-position").and_then(|at| at.split(' ').next()).map(|at| match at {
        "super" => Shift::Up,
        "sub" => Shift::Down,
        at => match share(at) {
            Some(at) if at > 0.0 => Shift::Up,
            Some(at) if at < 0.0 => Shift::Down,
            _ => Shift::None,
        },
    });
    let bold = |weight: &str| weight == "bold" || weight.parse().is_ok_and(|it: u32| it >= 600);
    Run {
        bold: it.exact("fo:font-weight").map(bold),
        italic: it.exact("fo:font-style").map(|style| style != "normal"),
        underline: drawn("text-underline-style"),
        strike: drawn("text-line-through-style"),
        caps: it.get("text-transform").map(|case| case == "uppercase"),
        hidden: it.exact("text:display").map(|display| display == "none"),
        mono: it.exact("style:font-name").or(it.exact("fo:font-family")).map(is_mono),
        shift,
        size: it.exact("fo:font-size").and_then(length).map(|size| size.clamp(1.0, 600.0)),
        ink: it.exact("fo:color").and_then(colour),
        mark: it.get("background-color").and_then(colour),
    }
}

fn read_para(it: &Element<'_>) -> Para {
    let side = |name| it.exact(name).and_then(length);
    let whole = side("fo:margin");
    let line = it.exact("fo:line-height");
    let line = line
        .and_then(|line| share(line).map(Line::Share).or_else(|| length(line).map(Line::Exact)));
    Para {
        align: it.exact("fo:text-align").map(|align| match align {
            "center" => Align::Center,
            "end" | "right" => Align::End,
            _ => Align::Start,
        }),
        left: side("fo:margin-left").or(whole),
        right: side("fo:margin-right").or(whole),
        first: side("fo:text-indent"),
        before: side("fo:margin-top").or(whole),
        after: side("fo:margin-bottom").or(whole),
        line: line.or_else(|| side("style:line-height-at-least").map(Line::AtLeast)),
        fill: it.get("background-color").and_then(colour),
        new_page: it.exact("fo:break-before").map(|at| at == "page"),
        ..Para::default()
    }
}

/// How a shape is painted and holds its words.
#[derive(Default)]
pub struct Graphic {
    pub fill: Option<Fill>,
    /// `Some(None)` when it says there is no line.
    pub line: Option<Option<(f32, Color)>>,
    pub anchor: Option<Align>,
    pub inset: [Option<f32>; 4],
}

fn read_graphic(it: &Element<'_>) -> Graphic {
    let fill = match it.get("fill") {
        Some("none") => Some(Fill::None),
        Some("solid") | None => it.get("fill-color").and_then(colour).map(Fill::Solid),
        Some(_) => None,
    };
    let ink = it.get("stroke-color").and_then(colour);
    let line = match it.get("stroke") {
        Some("none") => Some(None),
        None if ink.is_none() => None,
        _ => {
            let size = it.get("stroke-width").and_then(length).unwrap_or(1.0);
            Some(Some((size, ink.unwrap_or(Color::srgb(0x3465a4)))))
        }
    };
    let side = |name| it.exact(name).or(it.exact("fo:padding")).and_then(length);
    Graphic {
        fill,
        line,
        anchor: it.get("textarea-vertical-align").map(|at| match at {
            "middle" => Align::Center,
            "bottom" => Align::End,
            _ => Align::Start,
        }),
        inset: ["fo:padding-left", "fo:padding-top", "fo:padding-right", "fo:padding-bottom"]
            .map(side),
    }
}

/// What stands before an item of a list.
pub struct ListLevel {
    pub bullet: Option<String>,
    pub format: &'static str,
    pub around: [String; 2],
    pub start: u32,
    pub left: Option<f32>,
}

#[derive(Default)]
pub struct Styles<'a> {
    named: HashMap<(&'a str, &'a str), &'a Element<'a>>,
    plain: HashMap<&'a str, &'a Element<'a>>,
    lists: HashMap<&'a str, &'a Element<'a>>,
}

impl<'a> Styles<'a> {
    pub fn add(&mut self, root: &'a Element<'a>) {
        for part in ["styles", "automatic-styles"] {
            for it in root.child(part).into_iter().flat_map(Element::elements) {
                match &*it.name {
                    "style" => {
                        let own = it.exact("style:family").zip(it.exact("style:name"));
                        self.named.extend(own.map(|own| (own, it)));
                    }
                    "default-style" => {
                        self.plain.extend(it.exact("style:family").map(|family| (family, it)));
                    }
                    "list-style" => {
                        self.lists.extend(it.exact("style:name").map(|name| (name, it)));
                    }
                    _ => {}
                }
            }
        }
    }

    /// The style, what it is based on, and so on.
    fn chain(&self, family: &str, name: &str) -> Vec<&'a Element<'a>> {
        let mut chain = Vec::new();
        let mut next = self.named.get(&(family, name)).copied();
        // Styles based on each other in a ring end here.
        while let Some(style) = next.filter(|_| chain.len() < 12) {
            chain.push(style);
            let parent = style.get("parent-style-name");
            next = parent.and_then(|parent| self.named.get(&(family, parent)).copied());
        }
        chain
    }

    pub fn run(&self, family: &str, name: &str) -> Run {
        let chain = self.chain(family, name).into_iter();
        let runs = chain.filter_map(|style| style.child("text-properties")).map(read_run);
        runs.fold(Run::default(), |run, under| run.over(&under))
    }

    pub fn para(&self, family: &str, name: &str) -> Para {
        let chain = self.chain(family, name).into_iter();
        let paras = chain.filter_map(|style| style.child("paragraph-properties")).map(read_para);
        paras.fold(Para::default(), |para, under| para.over(&under))
    }

    /// What a family is like where no style says.
    pub fn plain(&self, family: &str) -> (Run, Para) {
        let own = self.plain.get(family);
        let part = |name| own.and_then(|own| own.child(name));
        (
            part("text-properties").map(read_run).unwrap_or_default(),
            part("paragraph-properties").map(read_para).unwrap_or_default(),
        )
    }

    pub fn list_of(&self, family: &str, name: &str) -> Option<&'a str> {
        let mut chain = self.chain(family, name).into_iter();
        chain.find_map(|style| style.get("list-style-name")).filter(|name| !name.is_empty())
    }

    pub fn graphic(&self, family: &str, name: &str) -> Graphic {
        let mut done = Graphic::default();
        for style in self.chain(family, name) {
            let Some(own) = style.child("graphic-properties") else { continue };
            let own = read_graphic(own);
            done.fill = done.fill.or(own.fill);
            done.line = done.line.or(own.line);
            done.anchor = done.anchor.or(own.anchor);
            done.inset = std::array::from_fn(|side| done.inset[side].or(own.inset[side]));
        }
        done
    }

    /// One property of a style or of what it is based on.
    pub fn property(
        &self,
        family: &str,
        name: &str,
        part: &str,
        property: &str,
    ) -> Option<&'a str> {
        let mut chain = self.chain(family, name).into_iter();
        chain.find_map(|style| style.child(part)?.get(property))
    }

    pub fn level(&self, list: &str, at: usize) -> Option<ListLevel> {
        let wanted = (at + 1).to_string();
        let mut levels = self.lists.get(list)?.elements();
        let level = levels.find(|level| level.get("level") == Some(&wanted))?;
        let bullet = match &*level.name {
            "list-level-style-bullet" => {
                let bullet = level.get("bullet-char").unwrap_or("•");
                let odd = bullet.contains(|c| matches!(c, '\u{e000}'..='\u{f8ff}'));
                Some(if odd { "•".into() } else { bullet.to_owned() })
            }
            "list-level-style-image" => Some("•".into()),
            _ => None,
        };
        let format = match level.get("num-format") {
            Some("a") => "lowerLetter",
            Some("A") => "upperLetter",
            Some("i") => "lowerRoman",
            Some("I") => "upperRoman",
            Some("") => "none",
            _ => "decimal",
        };
        let own = level.child("list-level-properties");
        let label = own.and_then(|own| own.child("list-level-label-alignment"));
        let left = label.and_then(|label| label.get("margin-left")).and_then(length);
        let left = left.or_else(|| {
            let side = |name| own.and_then(|own| own.get(name)).and_then(length);
            Some(side("space-before").unwrap_or(0.0) + side("min-label-width")?)
        });
        let around =
            ["num-prefix", "num-suffix"].map(|side| level.get(side).unwrap_or("").to_owned());
        let start = level.get("start-value").and_then(|start| start.parse().ok()).unwrap_or(1);
        Some(ListLevel { bullet, format, around, start, left })
    }
}
