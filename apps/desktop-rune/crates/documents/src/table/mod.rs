//! Tables: CSV and TSV, JSON lines, and Parquet.
//!
//! Text formats stay as the file's own bytes with an index of where rows start, and cells are
//! read when they are drawn. Sorting only reorders row numbers.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use rune::{Cx, El, Tx, col};
use t3_core::App;
use t3_prefs::t;

use crate::chrome;
use crate::grid::{self, Axis, Cell, Content, Grid, Kind, Look};
use crate::state::{self, Entry, Failure, Id};

mod delimited;
mod json_lines;
mod parquet;
mod sort;

const ROWS: usize = 5_000_000;
const COLUMNS: usize = 1024;
/// One line of a text table.
const RECORD: usize = 1 << 20;
/// Rows are placed with `f32`s, which hold every multiple of 28 up to about 2.4 million rows and
/// of 24 up to the limit. Any other height drifts, and a press lands on the wrong row.
fn row_height(count: usize) -> f32 {
    if count <= 2_000_000 { 28.0 } else { 24.0 }
}

const TOO_MANY_ROWS: &str = "Text previews support up to 5 million rows.";
const LONG_RECORD: &str = "A line or record exceeds the 1 MB preview limit.";
const CUT_COLUMNS: &str = "Showing the first 1,024 columns. Source and Save retain every column.";

/// Rows of text cells, in the file's order.
pub trait Rows: Send + Sync {
    fn count(&self) -> usize;
    fn columns(&self) -> &[String];
    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cow<'_, str>>;
    /// The file as text, for copying all of it.
    fn whole(&self) -> Option<Cow<'_, str>> {
        None
    }
}

struct Sorting {
    column: usize,
    down: bool,
    /// Absent while it is being worked out.
    order: Option<Vec<u32>>,
}

pub struct Document {
    rows: Arc<dyn Rows>,
    notice: Option<&'static str>,
    sorting: Option<Sorting>,
    /// The order on screen until a newly asked for one is ready.
    generation: u64,
    pub grid: Grid,
}

impl Document {
    fn new(rows: impl Rows + 'static, notice: Option<&'static str>) -> Result<Self, Failure> {
        if rows.columns().is_empty() {
            return Err("This file is empty.".into());
        }
        let count = rows.count();
        let sample: Vec<_> =
            (0..count.min(19)).map(|row| rows.cells(row, 0..rows.columns().len())).collect();
        let many = rows.columns().len() > 30;
        let widths = rows.columns().iter().enumerate().map(|(col, name)| {
            let cells = sample.iter().map(|row| grid::text_width(&row[col]) + 26.0);
            let head = grid::text_width(name) * 1.06 + 42.0;
            if many { 160.0 } else { cells.fold(head, f32::max).clamp(96.0, 320.0) }
        });
        let columns = Axis::of(widths);
        let grid = Grid::new(Kind::Table, Axis::even(count, row_height(count)), columns);
        Ok(Self { rows: Arc::new(rows), notice, sorting: None, generation: 0, grid })
    }

    /// The file's row drawn at a place.
    fn row(&self, place: usize) -> usize {
        let order = self.sorting.as_ref().and_then(|sorting| sorting.order.as_ref());
        order.map_or(place, |order| order[place] as usize)
    }
}

impl Content for Document {
    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cell<'_>> {
        let cells = self.rows.cells(self.row(row), cols).into_iter();
        let look = || Look { vertical: rune::Align::Center, ..Look::default() };
        cells.map(|text| Cell { text, look: look() }).collect()
    }

    fn row_name(&self, row: usize) -> String {
        (self.row(row) + 1).to_string()
    }

    fn column_name(&self, col: usize) -> Cow<'_, str> {
        self.rows.columns()[col].as_str().into()
    }

    fn sorted(&self, col: usize) -> Option<bool> {
        self.sorting.as_ref().filter(|sorting| sorting.column == col).map(|sorting| sorting.down)
    }

    fn whole(&self) -> Option<Cow<'_, str>> {
        if self.sorting.is_some() { None } else { self.rows.whole() }
    }
}

pub fn open_delimited(bytes: &Arc<[u8]>, path: &str) -> Result<Document, Failure> {
    let tabs = !path.to_ascii_lowercase().ends_with(".csv");
    let table = delimited::Delimited::open(bytes, tabs)?;
    let notice = table.cut.then_some(CUT_COLUMNS);
    Document::new(table, notice)
}

pub fn open_json_lines(bytes: &Arc<[u8]>) -> Result<Document, Failure> {
    let table = json_lines::JsonLines::open(bytes)?;
    let notice = table.cut.then_some(CUT_COLUMNS);
    Document::new(table, notice)
}

pub fn open_parquet(bytes: &Arc<[u8]>) -> Result<Document, Failure> {
    let table = parquet::Packed::open(bytes)?;
    let notice = table.notice;
    Document::new(table, notice)
}

/// Sorts by a column: up, then down, then back to the file's own order.
pub fn sort_by(app: &mut App, id: Id, column: usize) {
    let handle = app.handle.clone();
    let Some(doc) = state::table_mut(app, id) else {
        return;
    };
    let last = doc.sorting.as_ref().filter(|sorting| sorting.column == column);
    let down = match last.map(|sorting| sorting.down) {
        None => false,
        Some(false) => true,
        Some(true) => {
            doc.sorting = None;
            doc.generation += 1;
            return doc.grid.reordered();
        }
    };
    doc.generation += 1;
    let generation = doc.generation;
    // The old order stays on screen until the new one is ready.
    let order = doc.sorting.take().and_then(|sorting| sorting.order);
    doc.sorting = Some(Sorting { column, down, order });
    let rows = doc.rows.clone();
    let sort = move || {
        let order = sort::order(&*rows, column, down);
        let show = move |app: &mut App, tx: &mut Tx| {
            let doc = state::table_mut(app, id).filter(|doc| doc.generation == generation);
            if let Some(doc) = doc {
                doc.sorting = Some(Sorting { column, down, order: Some(order) });
                doc.grid.reordered();
                tx.instant();
            }
        };
        if let Some(handle) = handle {
            handle.update(show);
        }
    };
    let _ = std::thread::Builder::new().name("table-sort".into()).spawn(sort);
}

pub fn view(app: &App, _cx: &mut Cx<App>, id: Id, entry: &Entry, doc: &Document) -> El {
    let status = [
        chrome::count(app, "{count} row", "{count} rows", doc.rows.count()),
        chrome::count(app, "{count} column", "{count} columns", doc.rows.columns().len()),
        chrome::size(app, entry.size()),
    ];
    col()
        .key(format!("document-{id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(chrome::bar(app).child(chrome::status(app, status.join(" · "))))
        .children(doc.notice.map(|line| chrome::notice(app, line)))
        .child(grid::view(app, id, &t(app, "Table", &[])))
}
