//! How a workbook's sheets are laid out: sizes, hidden rows and columns, and frozen panes. The
//! cells themselves are read elsewhere.

use std::collections::HashMap;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use super::package::Package;
use super::xml;

#[derive(Default)]
pub struct Layout {
    /// First and last column, and their width.
    columns: Vec<(usize, usize, f32)>,
    rows: HashMap<usize, f32>,
    width: Option<f32>,
    height: Option<f32>,
    /// Rows without a height of their own are hidden.
    hidden: bool,
    pub frozen: [usize; 2],
}

/// Column widths are counted in digits of the default font.
fn width(digits: f32) -> f32 {
    (digits.clamp(0.0, 255.0) * 7.0).round() + 5.0
}

fn points(points: f32) -> f32 {
    (points.clamp(0.0, 409.0) * 4.0 / 3.0).round()
}

impl Layout {
    pub fn columns(&self, count: usize) -> Vec<f32> {
        let mut widths = vec![self.width.unwrap_or(64.0); count];
        for (first, last, width) in &self.columns {
            if *first < count {
                widths[*first..count.min(last + 1)].fill(*width);
            }
        }
        widths
    }

    pub fn height(&self, row: usize) -> Option<f32> {
        let own = self.rows.get(&row).copied();
        own.or(if self.hidden { Some(0.0) } else { self.height })
    }

    pub fn read(source: &str) -> Self {
        let mut layout = Self::default();
        let mut reader = Reader::from_str(source);
        let mut row = 0;
        loop {
            match reader.read_event() {
                Ok(Event::Start(tag) | Event::Empty(tag)) => layout.tag(&tag, &mut row),
                Ok(Event::Eof) | Err(_) => return layout,
                Ok(_) => {}
            }
        }
    }

    fn tag(&mut self, tag: &BytesStart<'_>, row: &mut usize) {
        let name = tag.name();
        let name = xml::local(name.as_ref());
        if !matches!(name, "row" | "col" | "pane" | "sheetFormatPr") {
            return;
        }
        let attributes: Vec<_> = tag.attributes().with_checks(false).flatten().collect();
        let get = |name: &str| {
            let found = attributes.iter().find(|attribute| attribute.key.as_ref() == name);
            found.map(|attribute| -> &str { attribute.value.as_ref() })
        };
        let number = |name: &str| {
            get(name)
                .and_then(|value| value.parse::<f32>().ok())
                .filter(|number| number.is_finite())
        };
        let on = |name: &str| matches!(get(name), Some("1" | "true"));
        match name {
            "row" => {
                let own = get("r").and_then(|r| r.parse::<usize>().ok()).filter(|r| *r > 0);
                let at = own.map_or(*row, |own| own - 1);
                *row = at + 1;
                let height = if on("hidden") { Some(0.0) } else { number("ht").map(points) };
                if let Some(height) = height {
                    self.rows.insert(at, height);
                }
            }
            "col" => {
                let place =
                    |name| get(name).and_then(|at| at.parse::<usize>().ok()?.checked_sub(1));
                let size = if on("hidden") { Some(0.0) } else { number("width").map(width) };
                if let (Some(first), Some(last), Some(size)) = (place("min"), place("max"), size)
                    && first <= last
                {
                    self.columns.push((first, last, size));
                }
            }
            "pane" if matches!(get("state"), Some("frozen" | "frozenSplit")) => {
                let split = |name| number(name).unwrap_or(0.0).clamp(0.0, 100.0) as usize;
                self.frozen = [split("ySplit"), split("xSplit")];
            }
            "sheetFormatPr" => {
                self.width = number("defaultColWidth").map(width);
                self.height = number("defaultRowHeight").map(points);
                self.hidden = on("zeroHeight");
            }
            _ => {}
        }
    }
}

/// Every sheet's part of the package, by the sheet's name.
pub fn parts(package: &mut Package) -> HashMap<String, String> {
    let relations = package.relations("xl/workbook.xml");
    let source = package.text("xl/workbook.xml").unwrap_or_default();
    let root = xml::parse(&source).unwrap_or_default();
    let sheets = root.child("sheets").into_iter().flat_map(|sheets| sheets.all("sheet"));
    let part = |sheet: &xml::Element<'_>| {
        let relation = relations.get(sheet.exact("r:id").or_else(|| sheet.get("id"))?)?;
        Some((sheet.get("name")?.to_owned(), relation.target.clone()))
    };
    sheets.filter_map(part).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sizes_and_panes() {
        let layout = Layout::read(
            "<worksheet><sheetViews><sheetView><pane xSplit=\"1\" ySplit=\"2\" state=\"frozen\"/>\
             </sheetView></sheetViews><sheetFormatPr defaultRowHeight=\"15\"/><cols>\
             <col min=\"2\" max=\"3\" width=\"10\"/><col min=\"5\" max=\"16384\" hidden=\"1\"/></cols>\
             <sheetData><row r=\"2\" ht=\"30\"/><row hidden=\"1\"/></sheetData></worksheet>",
        );
        assert_eq!(layout.frozen, [2, 1]);
        assert_eq!(layout.columns(6), [64.0, 75.0, 75.0, 64.0, 0.0, 0.0]);
        assert_eq!([0, 1, 2].map(|row| layout.height(row)), [Some(20.0), Some(40.0), Some(0.0)]);
    }
}
