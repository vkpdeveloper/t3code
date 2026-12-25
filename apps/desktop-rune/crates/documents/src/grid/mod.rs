//! The scrolling grid behind tables and sheets.
//!
//! Only rows and columns near the viewport exist. Everything a press can mean, from a cell to a
//! column's edge, is worked out from where it lands in the viewport, so a grid of a million rows
//! costs the same to press on as one of ten.

use std::borrow::Cow;
use std::ops::Range;

use rune::{Align, Color, El, Tx};
use t3_core::App;

use crate::office;
use crate::state::{self, Body, Id};

mod axis;
mod input;
mod view;

pub use axis::Axis;
pub use input::text_width;
pub use view::view;

/// Columns drawn past each side of the viewport.
const SPARE: f32 = 320.0;

/// One cell as it is drawn.
#[derive(Default)]
pub struct Cell<'a> {
    pub text: Cow<'a, str>,
    pub look: Look,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    pub align: Align,
    /// `Start` is the top.
    pub vertical: Align,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub wrap: bool,
    /// Points; `None` is the grid's own size.
    pub size: Option<f32>,
    pub ink: Option<Color>,
    pub fill: Option<Color>,
}

/// A merged block of cells, first and last row and column included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub rows: [usize; 2],
    pub cols: [usize; 2],
}

/// What a grid shows. Rows are counted as drawn, after any sorting.
pub trait Content {
    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cell<'_>>;
    fn row_name(&self, row: usize) -> String;
    fn column_name(&self, col: usize) -> Cow<'_, str>;
    /// Which way this column is sorted, if it is the sorted one. `true` is descending.
    fn sorted(&self, _col: usize) -> Option<bool> {
        None
    }
    fn span(&self, _row: usize, _col: usize) -> Option<Span> {
        None
    }
    fn has_link(&self, _row: usize, _col: usize) -> bool {
        false
    }
    /// What floats over the cells: left, top, width and height from the first of them.
    fn over(&self, _grid: &Grid) -> Vec<([f32; 4], El)> {
        Vec::new()
    }
    /// The rows in the file's own words, when copying all of it.
    fn whole(&self) -> Option<Cow<'_, str>> {
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Named columns that sort when pressed, in the app's colours.
    Table,
    /// Lettered columns that select when pressed, on white paper.
    Sheet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// Row and column where it started, and where it has got to.
    anchor: [usize; 2],
    head: [usize; 2],
}

impl Selection {
    fn rows(&self) -> Range<usize> {
        self.anchor[0].min(self.head[0])..self.anchor[0].max(self.head[0]) + 1
    }

    fn cols(&self) -> Range<usize> {
        self.anchor[1].min(self.head[1])..self.anchor[1].max(self.head[1]) + 1
    }
}

/// What a held press is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hold {
    #[default]
    None,
    Cells,
    Rows,
    Columns,
    /// A header pressed but not yet let go.
    Header(usize),
    /// The column or row being resized, and its size when the press began.
    Width(usize, f32),
    Height(usize, f32),
}

pub struct Grid {
    pub kind: Kind,
    pub columns: Axis,
    pub rows: Axis,
    /// Rows and columns that stay in view.
    pub frozen: [usize; 2],
    pub gutter: f32,
    viewport: [f32; 2],
    offset: [f32; 2],
    /// Columns that exist right now, frozen ones aside.
    shown: Range<usize>,
    selection: Option<Selection>,
    hold: Hold,
    /// Where the pointer last was in the viewport, for cells that scroll under a held press.
    pointer: [f32; 2],
    version: u64,
}

impl Grid {
    pub fn new(kind: Kind, rows: Axis, columns: Axis) -> Self {
        let digits = rows.count().max(1).ilog10() + 1;
        let gutter = match kind {
            Kind::Table => (16.0 + 8.0 * digits as f32).max(56.0),
            Kind::Sheet => 44.0,
        };
        Self {
            kind,
            columns,
            rows,
            frozen: [0; 2],
            gutter,
            viewport: [0.0; 2],
            offset: [0.0; 2],
            shown: 0..0,
            selection: None,
            hold: Hold::None,
            pointer: [0.0; 2],
            version: 0,
        }
    }

    /// The cells changed places, so what was selected is no longer there.
    pub fn reordered(&mut self) {
        self.selection = None;
        self.version += 1;
    }

    pub fn viewport(&self) -> [f32; 2] {
        self.viewport
    }

    /// Takes over the size of the grid that was here before.
    pub fn resize(&mut self, viewport: [f32; 2]) {
        self.viewport = viewport;
        self.window();
    }

    fn header(&self) -> f32 {
        match self.kind {
            Kind::Table => 30.0,
            Kind::Sheet => 20.0,
        }
    }

    /// The sticky block's size: header and frozen rows, gutter and frozen columns.
    fn margins(&self) -> [f32; 2] {
        let [rows, cols] = self.frozen;
        [
            self.gutter + self.columns.start(cols) as f32,
            self.header() + self.rows.start(rows) as f32,
        ]
    }

    /// Finds the columns to draw. Returns whether they changed.
    fn window(&mut self) -> bool {
        let left = f64::from(self.offset[0]) + self.columns.start(self.frozen[1]);
        let right = left + f64::from(self.viewport[0]);
        let first = self.columns.at(left - f64::from(SPARE)).max(self.frozen[1]);
        let last = self.columns.at(right + f64::from(SPARE));
        let count = self.columns.count();
        // Steps of four, so small scrolls do not rebuild every row.
        let shown = (first / 4 * 4).max(self.frozen[1])..((last / 4 + 1) * 4).min(count);
        let changed = shown != self.shown;
        self.shown = shown;
        changed
    }

    /// The cell under a point of the viewport, and `None` on an axis that is over a header.
    fn cell_at(&self, [x, y]: [f32; 2]) -> [Option<usize>; 2] {
        let along = |point: f32, header: f32, margin: f32, offset: f32, axis: &Axis| {
            if point < header {
                return None;
            }
            let scrolled = if point < margin { 0.0 } else { f64::from(offset) };
            Some(axis.at(f64::from(point - header) + scrolled))
        };
        let [left, top] = self.margins();
        [
            along(y, self.header(), top, self.offset[1], &self.rows),
            along(x, self.gutter, left, self.offset[0], &self.columns),
        ]
    }

    /// The offset that brings a cell into view, moving as little as possible.
    fn reveal(&self, [row, col]: [usize; 2]) -> [f32; 2] {
        let along = |index: usize, frozen: usize, margin: f32, side: usize, axis: &Axis| {
            let offset = self.offset[side];
            if index < frozen {
                return offset;
            }
            let before = axis.start(frozen);
            let start = (axis.start(index) - before) as f32;
            let end = (axis.start(index + 1) - before) as f32;
            let room = self.viewport[side] - margin;
            if start < offset {
                start
            } else if end > offset + room {
                (end - room).min(start)
            } else {
                offset
            }
        };
        let [left, top] = self.margins();
        [
            along(col, self.frozen[1], left, 0, &self.columns),
            along(row, self.frozen[0], top, 1, &self.rows),
        ]
    }

    fn extent(&self) -> [usize; 2] {
        [self.rows.count(), self.columns.count()]
    }
}

/// The grid a file shows right now, with what is in it.
pub(crate) fn grid(app: &App, id: Id) -> Option<(&Grid, &dyn Content)> {
    match state::docs(app).body(id)? {
        Body::Table(doc) => Some((&doc.grid, doc.as_ref())),
        Body::Office(office::Document::Sheets(book)) => {
            let sheet = book.sheet()?;
            Some((&sheet.grid, sheet))
        }
        _ => None,
    }
}

fn grid_mut(app: &mut App, id: Id) -> Option<&mut Grid> {
    match app.get_mut::<state::Docs>().body_mut(id)? {
        Body::Table(doc) => Some(&mut doc.grid),
        Body::Office(office::Document::Sheets(book)) => Some(&mut book.sheet_mut()?.grid),
        _ => None,
    }
}

fn scroller(id: Id) -> String {
    format!("grid-{id}")
}

/// Puts the grid back where it was when it was last on screen.
pub fn restore(app: &mut App, tx: &mut Tx, id: Id) {
    if let Some((grid, _)) = grid(app, id) {
        tx.scroll_to_instant(scroller(id), grid.offset[0], grid.offset[1]);
    }
}
