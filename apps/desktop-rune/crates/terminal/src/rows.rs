//! Cells to drawn rows. A row that looks the same keeps its `Rc`, so Rune reuses its shaped text
//! and only moves it when the screen scrolls.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::selection::SelectionRange;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{Color as Ansi, CursorShape, NamedColor};
use rune::{Color, GridRow, LineCap, Path, Shape, Span, TextStyle};

use crate::boxes;
use crate::emulator::Engine;
use crate::palette::Theme;

/// A cell in points. Both sides are whole device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub w: f32,
    pub h: f32,
    /// One device pixel.
    pub px: f32,
    pub style: TextStyle,
}

/// What lies over the cells.
#[derive(Default)]
pub struct Marks<'a> {
    pub focused: bool,
    pub found: &'a [(Point, Point)],
    pub current: Option<(Point, Point)>,
    /// The link under the pointer, one range of columns per buffer line.
    pub link: &'a [(Line, Range<usize>)],
}

pub struct Frame {
    pub cols: u16,
    pub rows: Vec<Rc<GridRow>>,
    /// The cursor's column and row, when it is on screen.
    pub caret: Option<(u16, u16)>,
    pub offset: usize,
    pub history: usize,
}

#[derive(Default)]
pub struct RowCache {
    rows: Vec<(u64, Rc<GridRow>)>,
    look: Option<(Metrics, Theme)>,
    /// How many rows were built anew, for measuring.
    pub built: u64,
}

impl RowCache {
    pub fn frame(&mut self, engine: &Engine, metrics: Metrics, marks: &Marks) -> Frame {
        let theme = engine.theme;
        if self.look != Some((metrics, theme)) {
            self.rows.clear();
            self.look = Some((metrics, theme));
        }
        let term = &engine.term;
        let (cols, offset) = (term.columns(), engine.offset());
        let selection = term.selection.as_ref().and_then(|selection| selection.to_range(term));
        let cursor = cursor(engine, marks.focused);
        let mut caret = None;

        let previous = std::mem::take(&mut self.rows);
        let mut spare: Vec<Option<(u64, Rc<GridRow>)>> = previous.into_iter().map(Some).collect();
        let mut moved: Option<HashMap<u64, Vec<usize>>> = None;
        for row in 0..term.screen_lines() {
            let line = Line(row as i32 - offset as i32);
            let cells = &term.grid()[line];
            let cells = &cells[Column(0)..Column(cols)];
            let look = Look {
                cells,
                theme: &theme,
                engine,
                metrics,
                selected: selection.and_then(|range| columns(&range, line, cols)),
                found: marks
                    .found
                    .iter()
                    .filter_map(|found| spans_line(found, line, cols))
                    .map(|cols| (cols, false))
                    .chain(
                        marks
                            .current
                            .and_then(|found| spans_line(&found, line, cols))
                            .map(|cols| (cols, true)),
                    )
                    .collect(),
                link: marks.link.iter().find(|(at, _)| *at == line).map(|(_, cols)| cols.clone()),
                cursor: cursor.filter(|(_, point)| point.line == line).map(|(shape, point)| {
                    caret = Some((point.column.0 as u16, row as u16));
                    (shape, point.column.0)
                }),
            };
            let hash = look.hash();
            let same =
                spare.get(row).is_some_and(|kept| matches!(kept, Some((h, _)) if *h == hash));
            let at = if same {
                Some(row)
            } else {
                // Rows further down are still to be matched in place, so take the earliest twin
                // that is not one of them.
                let moved = moved.get_or_insert_with(|| {
                    let mut moved: HashMap<u64, Vec<usize>> = HashMap::new();
                    for (at, kept) in spare.iter().enumerate() {
                        if let Some((hash, _)) = kept {
                            moved.entry(*hash).or_default().push(at);
                        }
                    }
                    moved
                });
                moved
                    .get(&hash)
                    .and_then(|places| places.iter().copied().find(|at| spare[*at].is_some()))
            };
            let drawn = match at.and_then(|at| spare[at].take()) {
                Some((_, drawn)) => drawn,
                None => {
                    self.built += 1;
                    Rc::new(look.draw())
                }
            };
            self.rows.push((hash, drawn));
        }
        Frame {
            cols: cols as u16,
            rows: self.rows.iter().map(|(_, row)| Rc::clone(row)).collect(),
            caret,
            offset,
            history: term.history_size(),
        }
    }
}

fn cursor(engine: &Engine, focused: bool) -> Option<(CursorShape, Point)> {
    let term = &engine.term;
    let shape = term.cursor_style().shape;
    if !term.mode().contains(TermMode::SHOW_CURSOR) || shape == CursorShape::Hidden {
        return None;
    }
    let mut point = term.grid().cursor.point;
    if term.grid()[point].flags.contains(Flags::WIDE_CHAR_SPACER) && point.column.0 > 0 {
        point.column -= 1;
    }
    Some((if focused { shape } else { CursorShape::HollowBlock }, point))
}

fn columns(range: &SelectionRange, line: Line, cols: usize) -> Option<Range<usize>> {
    if line < range.start.line || line > range.end.line {
        return None;
    }
    let first = if range.is_block || line == range.start.line { range.start.column.0 } else { 0 };
    let last = if range.is_block || line == range.end.line { range.end.column.0 } else { cols - 1 };
    Some(first..last.min(cols - 1) + 1)
}

fn spans_line(&(start, end): &(Point, Point), line: Line, cols: usize) -> Option<Range<usize>> {
    columns(&SelectionRange::new(start, end, false), line, cols)
}

struct Look<'a> {
    cells: &'a [Cell],
    theme: &'a Theme,
    engine: &'a Engine,
    metrics: Metrics,
    selected: Option<Range<usize>>,
    /// The bool marks the match the find bar is on.
    found: Vec<(Range<usize>, bool)>,
    link: Option<Range<usize>>,
    cursor: Option<(CursorShape, usize)>,
}

struct Mix(u64);

impl Mix {
    fn add(&mut self, value: u64) {
        let wide = u128::from(self.0 ^ value ^ 0x9e37_79b9_7f4a_7c15) * 0xa076_1d64_78bd_642f;
        self.0 = (wide >> 64) as u64 ^ wide as u64 ^ value.rotate_left(32);
    }

    fn range(&mut self, range: &Range<usize>) {
        self.add((range.start as u64) << 32 | range.end as u64);
    }
}

fn color_bits(color: Ansi) -> u64 {
    match color {
        Ansi::Named(name) => name as u64,
        Ansi::Indexed(index) => 1 << 24 | u64::from(index),
        Ansi::Spec(c) => 2 << 24 | u64::from(c.r) << 16 | u64::from(c.g) << 8 | u64::from(c.b),
    }
}

/// How one cell's glyph is painted.
#[derive(Clone, Copy, PartialEq)]
struct Ink {
    color: Color,
    bold: bool,
    italic: bool,
}

impl Look<'_> {
    fn hash(&self) -> u64 {
        let mut mix = Mix(self.cells.len() as u64);
        for cell in self.cells {
            mix.add(u64::from(u32::from(cell.c)) << 16 | u64::from(cell.flags.bits()));
            mix.add(color_bits(cell.fg) << 32 | color_bits(cell.bg));
            if cell.extra.is_some() {
                cell.zerowidth().unwrap_or_default().iter().for_each(|c| mix.add(u64::from(*c)));
                mix.add(cell.underline_color().map_or(1 << 40, color_bits));
            }
        }
        if let Some(range) = &self.selected {
            mix.add(1);
            mix.range(range);
        }
        for (range, current) in &self.found {
            mix.add(2 + u64::from(*current));
            mix.range(range);
        }
        if let Some(range) = &self.link {
            mix.add(4);
            mix.range(range);
        }
        if let Some((shape, col)) = self.cursor {
            mix.add(5 + shape as u64);
            mix.add(col as u64);
        }
        mix.0
    }

    fn colors(&self, col: usize, cell: &Cell) -> (Color, Option<Color>) {
        let overrides = self.engine.term.colors();
        let resolve = |color| self.theme.resolve(color, overrides);
        let mut text = resolve(cell.fg);
        let mut back = (cell.bg != Ansi::Named(NamedColor::Background)).then(|| resolve(cell.bg));
        if cell.flags.contains(Flags::INVERSE) {
            let under = back.unwrap_or_else(|| resolve(cell.bg));
            back = Some(text);
            text = under;
        }
        if cell.flags.contains(Flags::DIM) {
            text = Theme::dim(text);
        }
        if self.link.as_ref().is_some_and(|range| range.contains(&col)) {
            text = self.theme.link;
        }
        if self.selected.as_ref().is_some_and(|range| range.contains(&col)) {
            back = Some(self.theme.selection);
        }
        for (range, current) in &self.found {
            if range.contains(&col) {
                back = Some(self.theme.found.alpha(if *current { 0.7 } else { 0.28 }));
            }
        }
        if let Some((CursorShape::Block, at)) = self.cursor
            && (at == col || (at + 1 == col && cell.flags.contains(Flags::WIDE_CHAR_SPACER)))
        {
            text = self.theme.background;
            back = Some(self.theme.cursor);
        }
        (text, back)
    }

    fn draw(&self) -> GridRow {
        let Metrics { w, h, px, style } = self.metrics;
        let mut text = String::with_capacity(self.cells.len());
        let mut spans: Vec<Span> = Vec::new();
        let mut run: Option<(usize, Ink)> = None;
        let mut fills: Vec<(u16, u16, Color)> = Vec::new();
        let mut pinned: Vec<(u16, u16, String, Ink)> = Vec::new();
        let mut shape = Shape::new();
        let mut drawn = false;

        let finish = |run: &mut Option<(usize, Ink)>, end: usize, spans: &mut Vec<Span>| {
            if let Some((start, ink)) = run.take()
                && end > start
            {
                spans.push(span(start, end, ink));
            }
        };
        for (col, cell) in self.cells.iter().enumerate() {
            let (color, back) = self.colors(col, cell);
            if let Some(back) = back {
                match fills.last_mut() {
                    Some((_, end, last)) if *end == col as u16 && *last == back => *end += 1,
                    _ => fills.push((col as u16, col as u16 + 1, back)),
                }
            }
            let hidden = cell.flags.intersects(
                Flags::HIDDEN | Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER,
            );
            let ink = Ink {
                color,
                bold: cell.flags.contains(Flags::BOLD),
                italic: cell.flags.contains(Flags::ITALIC),
            };
            let marks = cell.zerowidth().unwrap_or_default();
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            if hidden || cell.c <= ' ' {
                text.push(' ');
            } else if boxes::draws(cell.c) {
                let at = boxes::Cell { x: col as f32 * w, w, h, px };
                shape = boxes::draw(shape, cell.c, at, color);
                drawn = true;
                text.push(' ');
            } else if wide || !marks.is_empty() || cell.c > '\u{24f}' {
                // Fallback fonts have their own widths, so these keep to their column alone.
                let glyph = std::iter::once(cell.c).chain(marks.iter().copied()).collect();
                pinned.push((col as u16, if wide { 2 } else { 1 }, glyph, ink));
                text.push(' ');
            } else {
                if run.is_none_or(|(_, current)| current != ink) {
                    finish(&mut run, text.len(), &mut spans);
                    run = Some((text.len(), ink));
                }
                text.push(cell.c);
            }
            if cell.flags.intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
                || self.link.as_ref().is_some_and(|range| range.contains(&col))
            {
                shape = self.lines(shape, col, cell, color);
                drawn = true;
            }
        }
        finish(&mut run, text.len(), &mut spans);
        text.truncate(text.trim_end_matches(' ').len());
        spans.retain_mut(|span| {
            span.end = span.end.min(text.len() as u32);
            span.start < span.end
        });

        if let Some((cursor, col)) = self.cursor {
            let color = self.theme.cursor;
            let wide = self.cells[col].flags.contains(Flags::WIDE_CHAR);
            let (x, width) = (col as f32 * w, if wide { 2.0 * w } else { w });
            let line = (2.0 * px).max((1.5 / px).round() * px);
            let rects: &[[f32; 4]] = match cursor {
                CursorShape::Beam => &[[x, 0.0, line, h]],
                CursorShape::Underline => &[[x, h - line, width, line]],
                CursorShape::HollowBlock => &[
                    [x, 0.0, width, px],
                    [x, h - px, width, px],
                    [x, px, px, h - 2.0 * px],
                    [x + width - px, px, px, h - 2.0 * px],
                ],
                CursorShape::Block | CursorShape::Hidden => &[],
            };
            for rect in rects {
                shape = shape.rect(*rect, color);
                drawn = true;
            }
        }

        let wraps = self.cells.last().is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE));
        let mut row = GridRow::new(text, spans, style).color(self.theme.text).wraps(wraps);
        for (start, end, color) in fills {
            row = row.fill(start, end, color);
        }
        for (col, width, glyph, ink) in pinned {
            let mut style = if ink.italic { style.italic() } else { style };
            if ink.bold {
                style.weight = BOLD;
            }
            row = row.cell(col, width, glyph, style, ink.color);
        }
        if drawn { row.shape(shape) } else { row }
    }

    /// Underlines and strikes, drawn so they join from cell to cell.
    fn lines(&self, shape: Shape, col: usize, cell: &Cell, color: Color) -> Shape {
        let Metrics { w, h, px, .. } = self.metrics;
        let x = col as f32 * w;
        let thick = (h / 16.0 / px).round().max(1.0) * px;
        let mut shape = shape;
        if cell.flags.contains(Flags::STRIKEOUT) {
            let y = (h * 0.55 / px).round() * px;
            shape = shape.rect([x, y, w, thick], color);
        }
        let overrides = self.engine.term.colors();
        let under = cell.underline_color().map_or(color, |c| self.theme.resolve(c, overrides));
        let y = h - 2.0 * thick;
        if cell.flags.contains(Flags::UNDERCURL) {
            let (low, high) = (h - thick, h - 4.0 * thick);
            let path = Path::new().move_to([x, low]).cubic_to(
                [x + w * 0.4, low],
                [x + w * 0.1, high],
                [x + w * 0.5, high],
            );
            let path = path.cubic_to([x + w * 0.9, high], [x + w * 0.6, low], [x + w, low]);
            shape.stroke_path(&path, thick, LineCap::Butt, under)
        } else if cell.flags.contains(Flags::DOUBLE_UNDERLINE) {
            shape.rect([x, y - 2.0 * thick, w, thick], under).rect([x, y, w, thick], under)
        } else if cell.flags.contains(Flags::DOTTED_UNDERLINE) {
            let step = 2.0 * thick;
            let count = (w / step).ceil() as usize;
            // Whole steps from the row's start, so dots stay even across cells.
            let first = (x / step).ceil() * step;
            (0..count)
                .map(|n| first + n as f32 * step)
                .filter(|at| *at < x + w)
                .fold(shape, |shape, at| shape.rect([at, y, thick, thick], under))
        } else if cell.flags.contains(Flags::DASHED_UNDERLINE) {
            let dash = (w * 0.6 / px).round() * px;
            shape.rect([x, y, dash, thick], under)
        } else if cell.flags.contains(Flags::UNDERLINE)
            || self.link.as_ref().is_some_and(|range| range.contains(&col))
        {
            shape.rect([x, y, w, thick], under)
        } else {
            shape
        }
    }
}

const BOLD: f32 = 700.0;

fn span(start: usize, end: usize, ink: Ink) -> Span {
    let span = Span::new(start, end).color(ink.color);
    let span = if ink.bold { span.weight(BOLD) } else { span };
    if ink.italic { span.italic() } else { span }
}
