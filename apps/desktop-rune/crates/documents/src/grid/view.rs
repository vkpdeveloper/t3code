use std::ops::Range;

use rune::{
    Align, Color, Cursor, Drag, DragAutoScroll, El, GrowthSpec, KeyEvent, ScrollPos,
    TextDecoration, TextStyle, col, el, row, text,
};
use t3_core::App;
use t3_ui::{Icon, font, icon};

use super::{Cell, Content, Grid, Kind, Look, grid, input, restore, scroller};
use crate::state::Id;

/// The grid of a file, filling its parent.
pub fn view(app: &App, id: Id, label: &str) -> El {
    let Some((grid, content)) = grid(app, id) else {
        return el();
    };
    let ink = Ink::of(app, grid.kind);
    let width = (f64::from(grid.gutter) + grid.columns.total()).max(f64::from(grid.viewport[0]));
    let ready = grid.viewport[0] > 0.0;
    let frozen = grid.frozen[0];
    let count = if ready { grid.rows.count() - frozen } else { 0 };
    let version = (grid.version, grid.shown.start, grid.shown.end);
    let rows = col()
        .key("rows")
        .w(width as f32)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            grid.rows.size(frozen),
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| line(app, id, frozen + index),
        )
        .virtual_row_heights(move |app: &App, index| {
            super::grid(app, id).map(|(grid, _)| grid.rows.size(frozen + index))
        })
        .virtual_row_heights_version(grid.version)
        .virtual_rows_version(version);
    let over = if ready { floating(grid, content, &ink, width as f32) } else { Vec::new() };
    let sheet = col()
        .key(scroller(id))
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll_xy()
        .scroll_drag_auto_scroll(DragAutoScroll::default().on_pointer_drag(true))
        .focusable(true)
        .role("grid")
        .label(label)
        .fill(ink.paper)
        .on_mount(move |app: &mut App, tx| restore(app, tx, id))
        .on_scroll_offset_state(move |app: &mut App, pos: ScrollPos, tx| {
            input::scrolled(app, id, pos, tx);
        })
        .on_drag(move |app: &mut App, drag: &mut Drag, tx| input::drag(app, id, drag, tx))
        .on_key(move |app: &mut App, event: &KeyEvent, tx| input::key(app, id, event, tx))
        .children(ready.then(|| top(app, id, grid, content, &ink, width as f32)))
        .child(rows)
        .children(over);
    el().key("grid").w_full().grow(1.0).min_h(0.0).child(sheet)
}

/// What lies over the cells, under a second copy of the row numbers it would otherwise cover when
/// it scrolls beneath them.
fn floating(grid: &Grid, content: &dyn Content, ink: &Ink, width: f32) -> Vec<El> {
    let mut drawn = Vec::new();
    let mut covered: Vec<Range<usize>> = Vec::new();
    for ([x, y, across, down], it) in content.over(grid) {
        let place = el().absolute(grid.gutter + x, grid.header() + y).size(across, down);
        drawn.push(place.inert().child(it));
        let last = grid.rows.at(f64::from(y + down));
        covered.push(grid.rows.at(f64::from(y))..last + 1);
    }
    covered.sort_by_key(|rows| rows.start);
    let mut next = grid.frozen[0];
    for rows in covered {
        let rows = rows.start.max(next)..rows.end;
        next = next.max(rows.end);
        if rows.is_empty() {
            continue;
        }
        let top = grid.header() + grid.rows.start(rows.start) as f32;
        let height = (grid.rows.start(rows.end) - grid.rows.start(rows.start)) as f32;
        let numbers = rows.filter(|row| grid.rows.size(*row) > 0.0);
        let numbers = numbers.map(|row| held(grid, content, ink, row));
        let numbers = col().key("numbers").sticky_left(0.0).children(numbers);
        drawn.push(row().absolute(0.0, top).size(width, height).child(numbers));
    }
    drawn
}

struct Ink {
    paper: Color,
    text: Color,
    faint: Color,
    line: Color,
    /// Between columns, fainter than between rows.
    rule: Color,
    header: Color,
    selected: Color,
    edge: Color,
}

impl Ink {
    fn of(app: &App, kind: Kind) -> Self {
        let c = &app.colors;
        match kind {
            Kind::Table => Self {
                paper: c.canvas,
                text: c.text_prose,
                faint: c.text_faint,
                line: c.hairline,
                rule: Color::TRANSPARENT,
                header: c.canvas,
                selected: c.accent.alpha(0.16),
                edge: c.focus,
            },
            // A workbook's own colours are picked for white paper.
            Kind::Sheet => Self {
                paper: Color::WHITE,
                text: t3_ui::rgb(0x1f1f1f),
                faint: t3_ui::rgb(0x6b6b6b),
                line: t3_ui::rgb(0xe2e2e2),
                rule: t3_ui::rgb(0xe2e2e2),
                header: t3_ui::rgb(0xf5f5f5),
                selected: c.accent.alpha(0.12),
                edge: c.accent,
            },
        }
    }
}

/// The header and the frozen rows, held at the top.
fn top(app: &App, id: Id, grid: &Grid, content: &dyn Content, ink: &Ink, width: f32) -> El {
    let height = grid.header();
    let selected = grid.selection.map(|selection| selection.cols());
    let heading = |col: usize| {
        let on = selected.as_ref().is_some_and(|cols| cols.contains(&col));
        heading(app, grid, content, ink, col, on)
    };
    let corner = el()
        .key("corner")
        .size(grid.gutter, height)
        .fill(ink.header)
        .border_sides([0.0, 1.0, 1.0, 0.0], ink.line);
    let held =
        row().key("held").sticky_left(0.0).child(corner).children((0..grid.frozen[1]).map(heading));
    let gap = grid.columns.start(grid.shown.start) - grid.columns.start(grid.frozen[1]);
    let headings = row()
        .key("headings")
        .w(width)
        .h(height)
        .fill(ink.header)
        .border_sides([0.0, 0.0, 1.0, 0.0], ink.line)
        .child(held)
        .child(el().key("gap").w(gap as f32))
        .children(grid.shown.clone().map(heading));
    let frozen = (0..grid.frozen[0]).map(|row| line(app, id, row).key(format!("frozen-{row}")));
    let edge = if grid.frozen[0] > 0 { 1.0 } else { 0.0 };
    col()
        .key("top")
        .w(width)
        .sticky_top(0.0)
        .border_sides([0.0, 0.0, edge, 0.0], ink.faint)
        .child(headings)
        .children(frozen)
}

fn heading(app: &App, grid: &Grid, content: &dyn Content, ink: &Ink, col: usize, on: bool) -> El {
    let name = content.column_name(col).into_owned();
    let width = grid.columns.size(col);
    let handle =
        el().pin(None, Some(0.0), Some(0.0), Some(0.0)).w(5.0).cursor(Cursor::ResizeColumn);
    let head = row()
        .key(format!("head-{col}"))
        .size(width, grid.header())
        .items_center()
        .clip_rounded(0.0)
        .role("columnheader");
    let label = text(name.clone()).key("name").truncate().shrink();
    match grid.kind {
        Kind::Sheet => head
            .justify_center()
            .fill(if on { ink.selected } else { Color::TRANSPARENT })
            .border_sides([0.0, 1.0, 1.0, 0.0], ink.line)
            .child(label.font(font::TINY).color(if on { ink.text } else { ink.faint })),
        Kind::Table => {
            let sorted = content.sorted(col).map(|down| {
                let mark = if down { Icon::ArrowDown } else { Icon::ArrowUp };
                icon(mark, 12.0).color(app.colors.text_muted)
            });
            head.px(12.0)
                .gap(4.0)
                .hover_group()
                .cursor(Cursor::Pointer)
                .child(
                    label
                        .font(font::SMALL_MEDIUM)
                        .color(if sorted.is_some() {
                            app.colors.text
                        } else {
                            app.colors.text_muted
                        })
                        .group_color(app.colors.text)
                        .help_when_truncated(name),
                )
                .children(sorted)
        }
    }
    .child(handle)
}

fn line(app: &App, id: Id, index: usize) -> El {
    let Some((grid, content)) = grid(app, id) else {
        return el();
    };
    let ink = Ink::of(app, grid.kind);
    let height = grid.rows.size(index);
    if height <= 0.0 {
        return el();
    }
    let mut shown = grid.shown.clone();
    // A merged block that starts off to the left still has to be drawn.
    if let Some(span) = content.span(index, shown.start).filter(|_| !shown.is_empty()) {
        shown.start = span.cols[0].max(grid.frozen[1]).min(shown.start);
    }
    let frozen = grid.frozen[1];
    let gap = grid.columns.start(shown.start) - grid.columns.start(frozen);
    row()
        .w_full()
        .h(height)
        .border_sides([0.0, 0.0, 1.0, 0.0], ink.line)
        .role("row")
        .child(held(grid, content, &ink, index))
        .child(el().key("gap").w(gap as f32))
        .children(cells(grid, content, &ink, index, shown))
        .children(bar(grid, &ink, index, frozen..grid.columns.count()))
}

/// The row's number and its frozen cells, held at the left.
fn held(grid: &Grid, content: &dyn Content, ink: &Ink, index: usize) -> El {
    let height = grid.rows.size(index);
    let selected = grid.selection.is_some_and(|selection| selection.rows().contains(&index));
    let frozen = 0..grid.frozen[1];
    let number = row()
        .key("number")
        .size(grid.gutter, height)
        .center()
        .fill(if grid.kind == Kind::Sheet { ink.header } else { ink.paper })
        .border_sides([0.0, 1.0, 0.0, 0.0], ink.line)
        .child(
            text(content.row_name(index))
                .font(font::TINY.features("'tnum' 1"))
                .color(if selected { ink.text } else { ink.faint }),
        );
    let number = match grid.kind {
        Kind::Table => number.justify_end().pr(12.0),
        Kind::Sheet => number,
    };
    let rule = if frozen.is_empty() { 0.0 } else { 1.0 };
    let across = grid.gutter + grid.columns.start(frozen.end) as f32;
    // The row's own line is under the paper that hides what scrolls beneath these cells.
    let under = el().key("under").absolute(0.0, height - 1.0).size(across, 1.0).fill(ink.line);
    row()
        .key("held")
        .h(height)
        .sticky_left(0.0)
        .fill(ink.paper)
        .border_sides([0.0, rule, 0.0, 0.0], ink.faint)
        .child(under)
        .child(number)
        .children(cells(grid, content, ink, index, frozen.clone()))
        .children(bar(grid, ink, index, frozen))
}

/// The part of the selection that lies in one row and these columns.
fn bar(grid: &Grid, ink: &Ink, index: usize, cols: Range<usize>) -> Option<El> {
    let selected = grid.selection.filter(|selection| selection.rows().contains(&index))?;
    let (rows, picked) = (selected.rows(), selected.cols());
    let cols = picked.start.max(cols.start)..picked.end.min(cols.end);
    if cols.is_empty() {
        return None;
    }
    let left = grid.gutter + grid.columns.start(cols.start) as f32;
    let width = (grid.columns.start(cols.end) - grid.columns.start(cols.start)) as f32;
    let edges = [
        if rows.start == index { 1.0 } else { 0.0 },
        if cols.end == picked.end { 1.0 } else { 0.0 },
        if rows.end == index + 1 { 1.0 } else { 0.0 },
        if cols.start == picked.start { 1.0 } else { 0.0 },
    ];
    let bar = el().key("selected").absolute(left, 0.0).size(width, grid.rows.size(index));
    Some(bar.fill(ink.selected).border_sides(edges, ink.edge).inert())
}

fn cells(grid: &Grid, content: &dyn Content, ink: &Ink, row: usize, cols: Range<usize>) -> Vec<El> {
    let mut drawn = Vec::with_capacity(cols.len());
    let values = content.cells(row, cols.clone());
    let mut col = cols.start;
    while col < cols.end {
        let cell = &values[col - cols.start];
        let mut end = col + 1;
        let mut height = grid.rows.size(row);
        // Room past the last column, where there is nothing left to run into.
        let mut past = 0.0;
        let span = content.span(row, col);
        if let Some(span) = span {
            end = (span.cols[1] + 1).clamp(col + 1, cols.end);
            height = (grid.rows.start(span.rows[1] + 1) - grid.rows.start(span.rows[0])) as f32;
        } else if grid.kind == Kind::Sheet && spills(cell) {
            // Text runs on over the empty cells beside it.
            let needed = input::text_width(&cell.text) * cell.look.size.unwrap_or(12.0) / 12.0;
            let start = grid.columns.start(col);
            while end < cols.end
                && (grid.columns.start(end) - start) < f64::from(needed + 8.0)
                && values[end - cols.start].text.is_empty()
                && values[end - cols.start].look.fill.is_none()
                && content.span(row, end).is_none()
            {
                end += 1;
            }
            if end == grid.columns.count() {
                past = (needed + 8.0 - (grid.columns.start(end) - start) as f32).max(0.0);
            }
        }
        let width = (grid.columns.start(end) - grid.columns.start(col)) as f32 + past;
        let continues = span.is_some_and(|span| span.rows[0] != row);
        if width > 0.0 {
            let key = format!("cell-{col}");
            let place = || el().key(key.clone()).size(width - past, grid.rows.size(row));
            let split = span.filter(|span| span.cols[0] < col || span.cols[1] >= cols.end);
            drawn.push(if continues {
                place()
            } else if let Some(span) = split {
                // Part of the block is on the other side of the frozen edge.
                let [first, last] = span.cols;
                let from = grid.columns.start(first);
                let whole = (grid.columns.start(last + 1) - from) as f32;
                let left = (from - grid.columns.start(col)) as f32;
                let values = content.cells(row, first..first + 1);
                let link = content.has_link(row, first);
                let whole =
                    values.first().map(|cell| draw(grid.kind, ink, cell, whole, height, link));
                let whole = el().absolute(left, 0.0).children(whole);
                place().child(
                    el().absolute(0.0, 0.0).size(width, height).clip_rounded(0.0).child(whole),
                )
            } else {
                let link = content.has_link(row, col);
                let mut cell = draw(grid.kind, ink, cell, width, height, link);
                if past > 0.0 {
                    cell = cell.border_sides([0.0; 4], ink.rule);
                }
                if span.is_some() || past > 0.0 {
                    place().child(cell.absolute(0.0, 0.0))
                } else {
                    cell.key(key)
                }
            });
        }
        col = end;
    }
    drawn
}

fn spills(cell: &Cell<'_>) -> bool {
    !cell.look.wrap && cell.look.align == Align::Start && !cell.text.is_empty()
}

fn draw(kind: Kind, ink: &Ink, cell: &Cell<'_>, width: f32, height: f32, link: bool) -> El {
    let Look { align, vertical, wrap, fill, size, .. } = cell.look;
    let place = row()
        .size(width, height)
        .clip_rounded(0.0)
        .role("gridcell")
        .fill(fill.unwrap_or(Color::TRANSPARENT))
        .border_sides([0.0, 1.0, 0.0, 0.0], ink.rule);
    let place = match vertical {
        Align::Start => place.items_start(),
        Align::Center => place.items_center(),
        Align::End => place.items_end(),
    };
    if cell.text.is_empty() {
        return place;
    }
    let size = size.unwrap_or(12.0);
    let style = TextStyle::new(size, if cell.look.bold { 600.0 } else { 400.0 })
        .lh((size * 1.35).round())
        .features("'tnum' 1");
    let whole = cell.text.len();
    let color = cell.look.ink.unwrap_or(ink.text);
    let mut words = text(cell.text.to_string())
        .key("text")
        .font(if cell.look.italic { style.italic() } else { style })
        .color(color)
        .align(align)
        .w_full()
        .shrink();
    words = if wrap {
        words.wrap()
    } else {
        words.truncate().help_when_truncated(cell.text.to_string())
    };
    if cell.look.underline || link {
        words = words.text_decoration(TextDecoration::underline(0..whole));
    }
    if cell.look.strike {
        words = words.text_decoration(TextDecoration::strikethrough(0..whole));
    }
    if link {
        words = words.cursor(Cursor::Pointer);
    }
    match kind {
        Kind::Table => place.px(12.0).child(words),
        Kind::Sheet => place.px(3.0).py(1.0).child(words),
    }
}
