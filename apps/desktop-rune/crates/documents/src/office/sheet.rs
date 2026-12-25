//! Workbooks: sheets of cells already written out as text, with their looks beside them.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;

use rune::{Color, El, Key, KeyEvent, Tx, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::font;

use super::Document;
use super::sheet_charts::Placed;
use crate::chrome;
use crate::grid::{self, Cell, Content, Grid, Look, Span};
use crate::state::{self, Entry, Id};

pub struct Book {
    pub sheets: Vec<Sheet>,
    pub at: usize,
    /// Values without their formats, as older and other formats give them.
    pub plain: bool,
}

impl Book {
    pub fn sheet(&self) -> Option<&Sheet> {
        self.sheets.get(self.at)
    }

    pub fn sheet_mut(&mut self) -> Option<&mut Sheet> {
        self.sheets.get_mut(self.at)
    }
}

pub struct Sheet {
    pub name: String,
    pub cells: Cells,
    pub merges: Merges,
    pub links: HashMap<[usize; 2], Link>,
    pub charts: Vec<Placed>,
    pub grid: Grid,
    /// Not all of the sheet is here.
    pub cut: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    Web(String),
    Cell { sheet: Option<String>, cell: [usize; 2] },
}

impl Sheet {
    pub fn link(&self, row: usize, col: usize) -> Option<&Link> {
        self.links.get(&[row, col])
    }
}

/// Every cell that holds something, packed row by row.
#[derive(Default)]
pub struct Cells {
    text: String,
    cells: Vec<Stored>,
    /// Where each row's cells start.
    rows: Vec<u32>,
    pub looks: Vec<Look>,
}

struct Stored {
    col: u16,
    look: u16,
    /// Where its text starts; it ends where the next cell's does.
    text: u32,
}

impl Cells {
    pub fn with(looks: Vec<Look>) -> Self {
        Self { looks, ..Self::default() }
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn text_bytes(&self) -> usize {
        self.text.len()
    }

    /// Adds a cell. They must come in order; one that does not is left out.
    pub fn push(&mut self, row: usize, col: usize, look: usize, text: &str) -> bool {
        let last = self.cells.last().map_or(0, |cell| cell.col as usize + 1);
        let behind = row + 1 < self.rows.len();
        let same = row + 1 == self.rows.len() && self.rows[row] as usize != self.cells.len();
        if behind || (same && col < last) {
            return false;
        }
        self.rows.resize(self.rows.len().max(row + 1), self.cells.len() as u32);
        let text_start = self.text.len() as u32;
        self.cells.push(Stored { col: col as u16, look: look as u16, text: text_start });
        self.text.push_str(text);
        true
    }

    /// How many columns are in use, and the longest text in each near the top.
    pub fn extent(&self) -> (usize, Vec<String>) {
        let count = self.cells.iter().map(|cell| cell.col as usize + 1).max().unwrap_or(0);
        let mut widest = vec![String::new(); count];
        for at in 0..self.row(200.min(self.rows())).start {
            let cell = self.cell(at);
            let longest = &mut widest[self.cells[at].col as usize];
            if cell.text.len() > longest.len() {
                *longest = cell.text.into_owned();
            }
        }
        (count, widest)
    }

    fn row(&self, row: usize) -> Range<usize> {
        let edge = |row: usize| self.rows.get(row).map_or(self.cells.len(), |at| *at as usize);
        edge(row)..edge(row + 1)
    }

    fn cell(&self, at: usize) -> Cell<'_> {
        let stored = &self.cells[at];
        let end = self.cells.get(at + 1).map_or(self.text.len(), |next| next.text as usize);
        let look = self.looks.get(stored.look as usize).cloned().unwrap_or_default();
        Cell { text: self.text[stored.text as usize..end].into(), look }
    }
}

#[derive(Default)]
pub struct Merges {
    spans: Vec<Span>,
    /// Which span covers a cell, for spans small enough to list.
    cells: HashMap<[u32; 2], u32>,
    large: Vec<Span>,
}

impl Merges {
    pub fn push(&mut self, span: Span) {
        let count =
            (span.rows[1] - span.rows[0] + 1).saturating_mul(span.cols[1] - span.cols[0] + 1);
        if count < 2 {
            return;
        }
        if count > 2000 || self.cells.len() > 400_000 {
            if self.large.len() < 200 {
                self.large.push(span);
            }
            return;
        }
        let index = self.spans.len() as u32;
        self.spans.push(span);
        for row in span.rows[0]..=span.rows[1] {
            for col in span.cols[0]..=span.cols[1] {
                self.cells.insert([row as u32, col as u32], index);
            }
        }
    }

    fn at(&self, row: usize, col: usize) -> Option<Span> {
        if let Some(index) = self.cells.get(&[row as u32, col as u32]) {
            return Some(self.spans[*index as usize]);
        }
        let covers = |span: &&Span| {
            (span.rows[0]..=span.rows[1]).contains(&row)
                && (span.cols[0]..=span.cols[1]).contains(&col)
        };
        self.large.iter().find(covers).copied()
    }
}

impl Content for Sheet {
    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cell<'_>> {
        let mut found: Vec<Cell<'_>> = Vec::new();
        found.resize_with(cols.len(), Cell::default);
        let stored = self.cells.row(row);
        let first = self.cells.cells[stored.clone()]
            .partition_point(|cell| (cell.col as usize) < cols.start);
        for at in stored.start + first..stored.end {
            let col = self.cells.cells[at].col as usize;
            if col >= cols.end {
                break;
            }
            found[col - cols.start] = self.cells.cell(at);
        }
        found
    }

    fn row_name(&self, row: usize) -> String {
        (row + 1).to_string()
    }

    fn column_name(&self, col: usize) -> Cow<'_, str> {
        letters(col).into()
    }

    fn span(&self, row: usize, col: usize) -> Option<Span> {
        self.merges.at(row, col)
    }

    fn over(&self, grid: &Grid) -> Vec<([f32; 4], El)> {
        self.charts.iter().map(|chart| chart.draw(grid)).collect()
    }

    fn has_link(&self, row: usize, col: usize) -> bool {
        self.links.contains_key(&[row, col])
    }
}

/// `A`, `Z`, `AA`.
fn letters(col: usize) -> String {
    let mut name = Vec::new();
    let mut left = col + 1;
    while left > 0 {
        left -= 1;
        name.push(b'A' + (left % 26) as u8);
        left /= 26;
    }
    name.iter().rev().map(|letter| char::from(*letter)).collect()
}

/// Shows a sheet by its name.
pub fn open(app: &mut App, tx: &mut Tx, id: Id, name: &str) {
    let Some(Document::Sheets(book)) = state::office(app, id) else {
        return;
    };
    let same = |sheet: &Sheet| sheet.name.eq_ignore_ascii_case(name);
    if let Some(at) = book.sheets.iter().position(same) {
        turn(app, tx, id, at);
    }
}

fn turn(app: &mut App, tx: &mut Tx, id: Id, at: usize) {
    let Some(Document::Sheets(book)) = state::office_mut(app, id) else {
        return;
    };
    let viewport = book.sheet().map(|sheet| sheet.grid.viewport());
    book.at = at.min(book.sheets.len().saturating_sub(1));
    if let Some((sheet, viewport)) = book.sheet_mut().zip(viewport) {
        sheet.grid.resize(viewport);
    }
    grid::restore(app, tx, id);
    tx.instant();
}

pub fn view(app: &App, id: Id, entry: &Entry, book: &Book, page: El) -> El {
    let Some(sheet) = book.sheet() else {
        return page.child(chrome::empty(app, "This workbook has no visible sheets."));
    };
    let count = chrome::count(app, "{count} sheet", "{count} sheets", book.sheets.len());
    let status = format!("{count} · {}", chrome::size(app, entry.size()));
    let plain = "Cell values only. Charts, images, and formatting are not shown.";
    let cut = "Preview limited. Save it or open it in another app to read all of it.";
    let body = if sheet.cells.len() == 0 && sheet.charts.is_empty() {
        chrome::empty(app, "This sheet is empty.")
    } else {
        grid::view(app, id, &sheet.name)
    };
    page.child(chrome::bar(app).child(chrome::status(app, status)))
        .children(book.plain.then(|| chrome::notice(app, plain)))
        .children(sheet.cut.then(|| chrome::notice(app, cut)))
        .child(body)
        .child(tabs(app, id, book))
}

fn tabs(app: &App, id: Id, book: &Book) -> El {
    let c = &app.colors;
    let (at, last) = (book.at, book.sheets.len().saturating_sub(1));
    let tab = |(index, sheet): (usize, &Sheet)| {
        let on = index == at;
        row()
            .key(format!("tab-{index}"))
            .h(28.0)
            .max_w(200.0)
            .px(10.0)
            .items_center()
            .radius(8.0)
            .fill(if on { c.accent_soft() } else { Color::TRANSPARENT })
            .hover_fill(if on { c.accent_soft() } else { c.hover() })
            .role("tab")
            .a11y_selected(on)
            .on_press(move |app: &mut App, tx: &mut Tx| turn(app, tx, id, index))
            .child(
                text(sheet.name.clone())
                    .font(font::SMALL)
                    .color(if on { c.text } else { c.text_muted })
                    .truncate()
                    .shrink()
                    .help_when_truncated(sheet.name.clone()),
            )
    };
    row()
        .key("tabs")
        .w_full()
        .h(40.0)
        .px(8.0)
        .items_center()
        .scroll_x()
        .focusable(true)
        .role("tablist")
        .label(t(app, "Sheets", &[]))
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .on_key(move |app: &mut App, event: &KeyEvent, tx| {
            let to = match event.key {
                Key::Left => at.checked_sub(1).unwrap_or(last),
                Key::Right => {
                    if at == last {
                        0
                    } else {
                        at + 1
                    }
                }
                Key::Home => 0,
                Key::End => last,
                _ => return false,
            };
            turn(app, tx, id, to);
            true
        })
        .child(row().gap(2.0).children(book.sheets.iter().enumerate().map(tab)))
}

/// A cell written as `Sheet!B5` or `'My sheet'!$B$5`.
pub fn place(location: &str) -> Option<Link> {
    let (sheet, cell) = match location.rsplit_once('!') {
        Some((sheet, cell)) => {
            let sheet = sheet.trim_start_matches('#');
            let quoted = sheet.strip_prefix('\'').and_then(|sheet| sheet.strip_suffix('\''));
            (Some(quoted.map_or(sheet.to_owned(), |sheet| sheet.replace("''", "'"))), cell)
        }
        None => (None, location),
    };
    let cell = cell.split(':').next()?.replace('$', "");
    let split = cell.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = cell.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let col =
        letters.bytes().fold(0, |col, c| col * 26 + usize::from(c.to_ascii_uppercase() - b'A') + 1);
    let row = digits.parse::<usize>().ok()?.checked_sub(1)?;
    Some(Link::Cell { sheet, cell: [row, col - 1] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_columns_and_reads_them_back() {
        for (col, name) in [(0, "A"), (25, "Z"), (26, "AA"), (701, "ZZ"), (702, "AAA")] {
            assert_eq!(letters(col), name);
            let link = place(&format!("'It''s'!${name}$7"));
            assert_eq!(link, Some(Link::Cell { sheet: Some("It's".into()), cell: [6, col] }));
        }
        assert_eq!(place("SomeName"), None);
    }

    #[test]
    fn finds_cells_among_gaps() {
        let mut cells = Cells::default();
        assert!(cells.push(1, 2, 0, "a"));
        assert!(cells.push(1, 5, 0, ""));
        assert!(!cells.push(1, 4, 0, "late"));
        assert!(cells.push(4, 0, 0, "b"));
        assert!(!cells.push(3, 0, 0, "late"));
        assert_eq!(cells.row(0), 0..0);
        assert_eq!(cells.row(1), 0..2);
        assert_eq!(cells.row(3), 2..2);
        assert_eq!(cells.row(4), 2..3);
        assert_eq!(cells.cell(0).text, "a");
        assert_eq!(cells.cell(2).text, "b");
    }
}
