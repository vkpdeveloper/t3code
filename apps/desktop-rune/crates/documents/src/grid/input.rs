use rune::{Drag, Key, KeyEvent, Phase, ScrollPos, Tx};
use t3_core::App;
use t3_prefs::t;
use t3_ui::Toast;

use super::{Content, Grid, Hold, Kind, Selection, grid, grid_mut, scroller};
use crate::state::{self, Body, Id};
use crate::{office, table};

/// How near a header's edge a press takes hold of it.
const EDGE: f32 = 4.0;
const MIN_WIDTH: f32 = 32.0;
const MIN_HEIGHT: f32 = 12.0;
const COPIED_CELLS: usize = 200_000;

pub fn scrolled(app: &mut App, id: Id, pos: ScrollPos, tx: &mut Tx) {
    let Some(grid) = grid_mut(app, id) else {
        return;
    };
    let first = grid.viewport[0] <= 0.0;
    grid.viewport = pos.viewport;
    if !first {
        grid.offset = pos.offset;
    }
    let mut changed = grid.window() || first;
    if matches!(grid.hold, Hold::Cells | Hold::Rows | Hold::Columns) {
        changed |= extend(grid);
    }
    if changed { tx.instant() } else { tx.live_only() }
}

/// Moves the selection's end under the pointer. Returns whether it moved.
fn extend(grid: &mut Grid) -> bool {
    let [row, col] = grid.cell_at(grid.pointer);
    let [last_row, last_col] = grid.extent().map(|count| count.saturating_sub(1));
    // Over a header, the first cell in view.
    let row = row.unwrap_or_else(|| grid.rows.at(f64::from(grid.offset[1])));
    let col = col.unwrap_or_else(|| grid.columns.at(f64::from(grid.offset[0])));
    let head = match grid.hold {
        Hold::Rows => [row, last_col],
        Hold::Columns => [last_row, col],
        _ => [row, col],
    };
    let Some(selection) = &mut grid.selection else {
        return false;
    };
    let moved = selection.head != head;
    selection.head = head;
    grid.version += u64::from(moved);
    moved
}

pub fn drag(app: &mut App, id: Id, drag: &Drag, tx: &mut Tx) {
    let Some(grid) = grid_mut(app, id) else {
        return;
    };
    grid.pointer = [drag.x, drag.y];
    tx.instant();
    match drag.phase {
        Phase::Down => press(app, id, drag, tx),
        Phase::Move => match grid.hold {
            Hold::Width(col, width) => {
                grid.columns.resize(col, (width + drag.dx).max(MIN_WIDTH));
                grid.window();
                grid.version += 1;
            }
            Hold::Height(row, height) => {
                grid.rows.resize(row, (height + drag.dy).max(MIN_HEIGHT));
                grid.version += 1;
            }
            Hold::Cells | Hold::Rows | Hold::Columns => {
                if !extend(grid) {
                    tx.live_only();
                }
            }
            Hold::Header(_) | Hold::None => tx.live_only(),
        },
        Phase::Up => {
            let hold = std::mem::take(&mut grid.hold);
            let still = drag.dx.abs() < 4.0 && drag.dy.abs() < 4.0 && !drag.cancelled;
            match hold {
                Hold::Header(col) if still => table::sort_by(app, id, col),
                Hold::Cells if still && !drag.press_mods.shift => follow(app, id, tx),
                _ => {}
            }
        }
    }
}

fn press(app: &mut App, id: Id, drag: &Drag, tx: &mut Tx) {
    let Some(grid) = grid_mut(app, id) else {
        return;
    };
    let point = [drag.x, drag.y];
    let [last_row, last_col] = grid.extent().map(|count| count.saturating_sub(1));
    if grid.rows.count() == 0 && grid.kind == Kind::Sheet {
        return;
    }
    let near = |[x, y]: [f32; 2]| {
        let before = grid.cell_at([x - EDGE, y - EDGE]);
        let after = grid.cell_at([x + EDGE, y + EDGE]);
        [before, after]
    };
    let (hold, selection) = match grid.cell_at(point) {
        [None, None] => (Hold::None, Some(([0, 0], [last_row, last_col]))),
        [None, Some(col)] => {
            let [before, after] = near(point).map(|cell| cell[1]);
            // The edge of a column is the one to its left's to move.
            let edge = if before != after { before } else { None };
            let end = grid.columns.start(col + 1) - f64::from(drag.x - grid.gutter);
            let scrolled = if drag.x < grid.margins()[0] { 0.0 } else { f64::from(grid.offset[0]) };
            let last_edge = col == last_col && (end - scrolled).abs() < f64::from(EDGE);
            match edge.or(last_edge.then_some(col)) {
                Some(col) if drag.clicks == 2 => {
                    return fit(app, id, col);
                }
                Some(col) => (Hold::Width(col, grid.columns.size(col)), None),
                None if grid.kind == Kind::Table => (Hold::Header(col), None),
                None => (Hold::Columns, Some(([0, col], [last_row, col]))),
            }
        }
        [Some(row), None] => {
            let [before, after] = near(point).map(|cell| cell[0]);
            match before.filter(|_| before != after && grid.kind == Kind::Sheet) {
                Some(row) => (Hold::Height(row, grid.rows.size(row)), None),
                None => (Hold::Rows, Some(([row, 0], [row, last_col]))),
            }
        }
        [Some(row), Some(col)] => (Hold::Cells, Some(([row, col], [row, col]))),
    };
    grid.hold = hold;
    if let Some((anchor, head)) = selection {
        let start = grid.selection.filter(|_| drag.press_mods.shift);
        let anchor = start.map_or(anchor, |old| old.anchor);
        grid.selection = Some(Selection { anchor, head });
        grid.version += 1;
    }
    tx.focus(scroller(id), false);
}

/// Widens a column to what is in it, judged by the rows in view.
fn fit(app: &mut App, id: Id, col: usize) {
    let Some((grid, content)) = grid(app, id) else {
        return;
    };
    let top = grid.rows.at(f64::from(grid.offset[1]));
    let rows = top..(top + 60).min(grid.rows.count());
    let widest = rows
        .flat_map(|row| content.cells(row, col..col + 1))
        .map(|cell| text_width(&cell.text))
        .fold(text_width(&content.column_name(col)) + 14.0, f32::max);
    if let Some(grid) = grid_mut(app, id) {
        grid.columns.resize(col, (widest + 26.0).clamp(48.0, 640.0));
        grid.window();
        grid.version += 1;
    }
}

/// About how wide text sets at the grid's size. Wide scripts take twice the room.
pub fn text_width(text: &str) -> f32 {
    let line = text.lines().next().unwrap_or_default();
    line.chars()
        .take(200)
        .map(|c| match c {
            'i' | 'l' | 'j' | '.' | ',' | '\'' | ' ' | ':' | '|' => 3.6,
            'm' | 'w' | 'M' | 'W' | '@' | '%' => 10.0,
            '0'..='9' | '-' => 7.7,
            'A'..='Z' => 8.2,
            c if (c as u32) < 0x1100 => 6.8,
            _ => 12.0,
        })
        .sum()
}

fn follow(app: &mut App, id: Id, tx: &mut Tx) {
    let cell = grid(app, id).and_then(|(grid, _)| Some(grid.selection?.head));
    let Some([row, col]) = cell else {
        return;
    };
    let link = match state::docs(app).body(id) {
        Some(Body::Office(office::Document::Sheets(book))) => {
            book.sheet().and_then(|sheet| sheet.link(row, col)).cloned()
        }
        _ => None,
    };
    match link {
        Some(office::sheet::Link::Web(address)) => t3_ui::open_link(app, tx, &address),
        Some(office::sheet::Link::Cell { sheet, cell }) => {
            if let Some(name) = sheet {
                office::sheet::open(app, tx, id, &name);
            }
            select(app, id, cell, false, tx);
        }
        None => {}
    }
}

fn select(app: &mut App, id: Id, head: [usize; 2], extend: bool, tx: &mut Tx) {
    let Some(grid) = grid_mut(app, id) else {
        return;
    };
    let [rows, cols] = grid.extent();
    if rows == 0 || cols == 0 {
        return;
    }
    let head = [head[0].min(rows - 1), head[1].min(cols - 1)];
    let anchor = grid.selection.filter(|_| extend).map_or(head, |old| old.anchor);
    grid.selection = Some(Selection { anchor, head });
    grid.version += 1;
    let offset = grid.reveal(head);
    if offset != grid.offset {
        tx.scroll_to_instant(scroller(id), offset[0], offset[1]);
    }
    tx.instant();
}

pub fn key(app: &mut App, id: Id, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.is_command('c') {
        return copy(app, id, tx);
    }
    let Some(grid) = grid_mut(app, id) else {
        return false;
    };
    let [rows, cols] = grid.extent();
    if rows == 0 || cols == 0 {
        return false;
    }
    if event.is_command('a') {
        grid.selection = Some(Selection { anchor: [0, 0], head: [rows - 1, cols - 1] });
        grid.version += 1;
        tx.instant();
        return true;
    }
    let far = event.mods.cmd || event.mods.ctrl;
    let page = ((grid.viewport[1] - grid.margins()[1]) / grid.rows.size(0).max(1.0)) as usize;
    let page = page.saturating_sub(1).max(1);
    let Some(selection) = grid.selection else {
        // Nothing is selected yet, so the keys move the view.
        let line = 29.0;
        let [x, y] = grid.offset;
        let screen = page as f32 * grid.rows.size(0);
        let to = match &event.key {
            Key::Down => [x, y + line],
            Key::Up => [x, y - line],
            Key::Left => [x - 40.0, y],
            Key::Right => [x + 40.0, y],
            Key::PageDown => [x, y + screen],
            Key::PageUp => [x, y - screen],
            Key::Text(text) if text == " " => {
                [x, if event.mods.shift { y - screen } else { y + screen }]
            }
            Key::Home => [0.0, 0.0],
            Key::End => [x, grid.rows.total() as f32],
            _ => return false,
        };
        tx.scroll_to_instant(scroller(id), to[0].max(0.0), to[1].max(0.0));
        tx.live_only();
        return true;
    };
    let [row, col] = selection.head;
    let head = match event.key {
        Key::Up => [if far { 0 } else { row.saturating_sub(1) }, col],
        Key::Down => [if far { rows - 1 } else { row + 1 }, col],
        Key::Left => [row, if far { 0 } else { col.saturating_sub(1) }],
        Key::Right => [row, if far { cols - 1 } else { col + 1 }],
        Key::PageUp => [row.saturating_sub(page), col],
        Key::PageDown => [row + page, col],
        Key::Home => [if far { 0 } else { row }, 0],
        Key::End => [if far { rows - 1 } else { row }, cols - 1],
        Key::Escape => {
            grid.selection = None;
            grid.version += 1;
            tx.instant();
            return true;
        }
        _ => return false,
    };
    select(app, id, head, event.mods.shift, tx);
    true
}

/// Copies the selected cells as rows of tab separated text.
fn copy(app: &mut App, id: Id, tx: &mut Tx) -> bool {
    let Some((grid, content)) = grid(app, id) else {
        return false;
    };
    let Some(selection) = grid.selection else {
        return false;
    };
    let (rows, cols) = (selection.rows(), selection.cols());
    let everything = [rows.len(), cols.len()] == grid.extent();
    if let Some(whole) = content.whole().filter(|_| everything) {
        t3_ui::copy(tx, whole);
        return true;
    }
    if rows.len().saturating_mul(cols.len()) > COPIED_CELLS {
        let line = t(app, "Select fewer than 200,000 cells to copy.", &[]);
        t3_ui::toast(app, tx, Toast::warning(line));
        return true;
    }
    let copied = tab_separated(content, selection);
    t3_ui::copy(tx, copied);
    true
}

/// Cells holding a tab, a line break or a quote are quoted, as spreadsheets expect.
fn tab_separated(content: &dyn Content, selection: Selection) -> String {
    let cols = selection.cols();
    let mut copied = String::new();
    for row in selection.rows() {
        for (index, cell) in content.cells(row, cols.clone()).iter().enumerate() {
            if index > 0 {
                copied.push('\t');
            }
            if cell.text.contains(['\t', '\n', '\r', '"']) {
                copied.push('"');
                copied.push_str(&cell.text.replace('"', "\"\""));
                copied.push('"');
            } else {
                copied.push_str(&cell.text);
            }
        }
        copied.push('\n');
    }
    copied.pop();
    copied
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;
    use std::ops::Range;

    use super::*;
    use crate::grid::Cell;

    struct Cells([[&'static str; 3]; 2]);

    impl Content for Cells {
        fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cell<'_>> {
            let cell = |text: &&'static str| Cell { text: (*text).into(), ..Cell::default() };
            self.0[row][cols].iter().map(cell).collect()
        }
        fn row_name(&self, _: usize) -> String {
            String::new()
        }
        fn column_name(&self, _: usize) -> Cow<'_, str> {
            "".into()
        }
    }

    #[test]
    fn copies_what_is_selected_whichever_way_it_was_dragged() {
        let cells = Cells([["a", "b\tc", ""], ["d", "say \"hi\"", "e"]]);
        let selection = Selection { anchor: [1, 2], head: [0, 1] };
        assert_eq!(tab_separated(&cells, selection), "\"b\tc\"\t\n\"say \"\"hi\"\"\"\te");
    }
}
