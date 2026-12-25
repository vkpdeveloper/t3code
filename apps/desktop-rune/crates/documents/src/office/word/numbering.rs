//! Bullets and numbers in front of list paragraphs.

use std::collections::HashMap;

use super::styles::Para;
use crate::office::xml::Element;

const LEVELS: usize = 9;

#[derive(Default)]
pub struct Lists {
    /// The levels each list uses.
    lists: HashMap<String, List>,
    /// How far each set of levels has counted. Lists that share levels count on together.
    counts: HashMap<String, [Option<u32>; LEVELS]>,
}

struct List {
    levels: Vec<Level>,
    shared: String,
}

#[derive(Clone, Default)]
struct Level {
    start: u32,
    format: String,
    text: String,
    para: Para,
}

fn level(element: &Element<'_>) -> Level {
    let value = |name| element.child(name).and_then(|it| it.get("val"));
    Level {
        start: value("start").and_then(|start| start.parse().ok()).unwrap_or(1),
        format: value("numFmt").unwrap_or("decimal").to_owned(),
        text: value("lvlText").unwrap_or_default().to_owned(),
        para: element.child("pPr").map(Para::read).unwrap_or_default(),
    }
}

pub struct Marker {
    pub text: String,
    pub para: Para,
}

impl Lists {
    pub fn read(root: &Element<'_>) -> Self {
        let shapes: HashMap<_, Vec<_>> = root
            .all("abstractNum")
            .filter_map(|shape| {
                Some((shape.get("abstractNumId")?, shape.all("lvl").map(level).collect()))
            })
            .collect();
        let lists = root.all("num").filter_map(|list| {
            let id = list.get("numId")?;
            let shape = list.child("abstractNumId")?.get("val")?;
            let mut levels = shapes.get(shape)?.clone();
            let mut shared = shape.to_owned();
            for change in list.all("lvlOverride") {
                let at = change.get("ilvl").and_then(|at| at.parse::<usize>().ok()).unwrap_or(0);
                let Some(own) = levels.get_mut(at) else { continue };
                if let Some(changed) = change.child("lvl") {
                    *own = level(changed);
                }
                let start = change.child("startOverride").and_then(|start| start.get("val"));
                if let Some(start) = start.and_then(|start| start.parse().ok()) {
                    own.start = start;
                }
                shared = format!("{shape}/{id}");
            }
            Some((id.to_owned(), List { levels, shared }))
        });
        Self { lists: lists.collect(), counts: HashMap::new() }
    }

    /// Counts one paragraph of a list and says what stands before it.
    pub fn next(&mut self, list: &str, at: usize) -> Option<Marker> {
        let list = self.lists.get(list)?;
        let at = at.min(LEVELS - 1);
        let level = list.levels.get(at)?;
        let counts = self.counts.entry(list.shared.clone()).or_default();
        counts[at] = Some(counts[at].map_or(level.start, |count| count.saturating_add(1)));
        counts[at + 1..].fill(None);
        let text = match level.format.as_str() {
            "none" => String::new(),
            "bullet" => bullet(&level.text),
            _ => {
                let mut text = String::new();
                let mut letters = level.text.chars();
                while let Some(letter) = letters.next() {
                    if letter != '%' {
                        text.push(letter);
                        continue;
                    }
                    let Some(from) = letters.next().and_then(|digit| digit.to_digit(10)) else {
                        continue;
                    };
                    let from = (from as usize).saturating_sub(1);
                    let Some(other) = list.levels.get(from) else { continue };
                    let count = counts.get(from).copied().flatten().unwrap_or(other.start);
                    text.push_str(&number(count, &other.format));
                }
                text
            }
        };
        Some(Marker { text, para: level.para.clone() })
    }
}

/// Bullets are often letters of a symbol font nobody has here.
pub fn bullet(text: &str) -> String {
    match text.chars().next() {
        Some('o') => "◦".into(),
        Some('\u{f0a7}' | '\u{a7}') => "▪".into(),
        Some('\u{f0fc}') => "✓".into(),
        Some('\u{f0d8}') => "➢".into(),
        Some('\u{e000}'..='\u{f8ff}') | None => "•".into(),
        Some(_) => text.to_owned(),
    }
}

pub fn number(count: u32, format: &str) -> String {
    match format {
        "lowerLetter" => letters(count),
        "upperLetter" => letters(count).to_uppercase(),
        "lowerRoman" => roman(count),
        "upperRoman" => roman(count).to_uppercase(),
        "decimalZero" => format!("{count:02}"),
        _ => count.to_string(),
    }
}

/// a to z, then aa to zz.
fn letters(count: u32) -> String {
    let count = count.max(1) - 1;
    let letter = char::from(b'a' + (count % 26) as u8);
    std::iter::repeat_n(letter, (count / 26 + 1).min(20) as usize).collect()
}

fn roman(count: u32) -> String {
    const STEPS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    if count == 0 || count > 10_000 {
        return count.to_string();
    }
    let mut left = count;
    let mut out = String::new();
    for (step, text) in STEPS {
        while left >= step {
            out.push_str(text);
            left -= step;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::xml;

    #[test]
    fn counts_levels() {
        let source = r#"<numbering><abstractNum abstractNumId="0">
            <lvl ilvl="0"><start val="1"/><numFmt val="decimal"/><lvlText val="%1."/></lvl>
            <lvl ilvl="1"><start val="1"/><numFmt val="lowerRoman"/><lvlText val="%1.%2)"/></lvl>
            </abstractNum><num numId="4"><abstractNumId val="0"/></num></numbering>"#;
        let mut lists = Lists::read(&xml::parse(source).unwrap());
        let mut next = |at| lists.next("4", at).unwrap().text;
        assert_eq!([0, 1, 1, 0, 1].map(&mut next), ["1.", "1.i)", "1.ii)", "2.", "2.i)"]);
        assert_eq!([number(28, "lowerLetter"), number(1994, "upperRoman")], ["bb", "MCMXCIV"]);
    }
}
