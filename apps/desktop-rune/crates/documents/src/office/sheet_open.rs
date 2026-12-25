use std::io::Cursor;
use std::sync::Arc;

use calamine::{
    Data, DataRef, ExcelDateTime, HorizontalAlignment, Reader, SheetVisible, Style,
    VerticalAlignment, Xls, XlsError, XlsOptions, Xlsb, Xlsx, XlsxError,
};
use quick_xml::events::{BytesStart, Event};
use rune::{Align, Color};

use super::number::{self, Written};
use super::package::Package;
use super::sheet::{Book, Cells, Link, Merges, Sheet, place};
use super::sheet_charts::{self, Placed};
use super::sheet_layout::{Layout, parts};
use super::slides::theme::Theme;
use super::{BROKEN, Format, xml};
use crate::grid::{Axis, Grid, Kind, Look, Span, text_width};
use crate::state::Failure;
use crate::text::is_web;

const ROWS: usize = 250_000;
const COLUMNS: usize = 1024;
/// In all sheets together.
const CELLS: usize = 2_000_000;
const TEXT: usize = 256 << 20;
const LOCKED: &str = "This file is protected with a password. Open it in another app to view it.";
const HEIGHT: f32 = 20.0;

type Source = Cursor<Arc<[u8]>>;

/// How much more the workbook may hold.
struct Room {
    cells: usize,
    text: usize,
}

impl Room {
    fn take(&mut self, cells: &Cells) {
        self.cells = self.cells.saturating_sub(cells.len());
        self.text = self.text.saturating_sub(cells.text_bytes());
    }

    fn is_over(&self, cells: &Cells) -> bool {
        cells.len() >= self.cells || cells.text_bytes() >= self.text
    }
}

pub fn open(format: Format, bytes: &Arc<[u8]>) -> Result<Book, Failure> {
    let source = Cursor::new(bytes.clone());
    let mut room = Room { cells: CELLS, text: TEXT };
    let sheets = match format {
        Format::Xls => xls(source, &mut room)?,
        // An encrypted workbook is not a zip archive but the older kind of container.
        _ if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0]) => return Err(LOCKED.into()),
        _ => {
            let mut package = Package::open(bytes)?;
            match format {
                Format::Xlsb => xlsb(source, &mut room)?,
                Format::Ods => ods(&mut package, &mut room)?,
                _ => xlsx(source, &mut package, &mut room)?,
            }
        }
    };
    Ok(Book { sheets, at: 0, plain: format != Format::Xlsx })
}

fn xlsx(source: Source, package: &mut Package, room: &mut Room) -> Result<Vec<Sheet>, Failure> {
    let mut book: Xlsx<_> = Xlsx::new(source).map_err(|error| match error {
        XlsxError::Password => Failure::from(LOCKED),
        _ => Failure::from(BROKEN),
    })?;
    let parts = parts(package);
    let theme = package.relations("xl/workbook.xml");
    let theme = theme.values().find(|relation| relation.kind == "theme");
    let theme = theme.and_then(|theme| package.text(&theme.target));
    let theme = theme.and_then(|source| Some(Theme::read(&xml::parse(&source)?)));
    let theme = theme.unwrap_or_default();
    let old = book.has_1904_epoch();
    let mut sheets = Vec::new();
    for name in visible(&book) {
        let mut cells = Cells::default();
        let part = parts.get(&name);
        let charts = part.map(|part| sheet_charts::read(package, part, &theme));
        let (charts, mut cut) = charts.unwrap_or_default();
        let Ok(mut reader) = book.worksheet_cells_reader(&name) else {
            // A chart can have a tab of its own, without cells.
            if !charts.is_empty() {
                sheets.push(finish(name, cells, Merges::default(), charts, None, cut));
            }
            continue;
        };
        cells.looks = reader.styles().iter().map(look).collect();
        cells.looks.truncate(usize::from(u16::MAX) / 2);
        let styles = cells.looks.len();
        let formats: Vec<_> = reader
            .styles()
            .iter()
            .map(|style| {
                let code = style.number_format.as_ref().map(|format| format.format_code.as_str());
                code.filter(|code| *code != "General").map(|code| number::Format::new(code, old))
            })
            .collect();
        while let Ok(Some((cell, style))) = reader.next_cell_with_style_id() {
            let (row, col) = cell.get_position();
            let (row, col) = (row as usize, col as usize);
            if row >= ROWS || room.is_over(&cells) {
                cut = true;
                break;
            }
            if col >= COLUMNS {
                cut = true;
                continue;
            }
            let format = formats.get(style).and_then(Option::as_ref);
            let (written, side) = write(cell.get_value(), format);
            let mut look = style;
            if side != Align::Start && look < styles && cells.looks[look].align == Align::Start {
                look = aligned(&mut cells.looks, look, side);
            }
            if let Some(ink) = written.ink {
                look = inked(&mut cells.looks, look, ink);
            }
            cells.push(row, col, look, &written.text);
        }
        drop(reader);
        room.take(&cells);
        let source = part.and_then(|part| package.text(part));
        let layout = Layout::read(source.as_deref().unwrap_or_default());
        let mut merges = Merges::default();
        for area in book.merge_cells_by_sheet_name(&name).unwrap_or_default() {
            merges.push(span(area.start, area.end));
        }
        let mut sheet = finish(name.clone(), cells, merges, charts, Some(&layout), cut);
        for link in book.hyperlinks_by_sheet_name(&name).unwrap_or_default() {
            let target = match (&link.target, &link.location) {
                (Some(address), _) if is_web(address) => Link::Web(address.clone()),
                (None, Some(location)) => match place(location) {
                    Some(place) => place,
                    None => continue,
                },
                _ => continue,
            };
            let area = span(link.range.start, link.range.end);
            // A link over a whole column is still only pressed where there are cells.
            for row in area.rows[0]..=area.rows[1].min(area.rows[0] + 1000) {
                for col in area.cols[0]..=area.cols[1].min(area.cols[0] + 50) {
                    sheet.links.insert([row, col], target.clone());
                }
            }
        }
        sheets.push(sheet);
    }
    Ok(sheets)
}

fn visible<R: Reader<Source>>(book: &R) -> Vec<String> {
    let shown =
        book.sheets_metadata().iter().filter(|sheet| sheet.visible == SheetVisible::Visible);
    shown.map(|sheet| sheet.name.clone()).collect()
}

/// Styles leave the side to the value: words start, numbers end, and the rest sits between.
fn aligned(looks: &mut Vec<Look>, look: usize, side: Align) -> usize {
    let wanted = Look { align: side, ..looks[look].clone() };
    find_or_add(looks, look, wanted)
}

fn inked(looks: &mut Vec<Look>, look: usize, ink: Color) -> usize {
    let Some(base) = looks.get(look) else {
        return look;
    };
    let wanted = Look { ink: Some(ink), ..base.clone() };
    find_or_add(looks, look, wanted)
}

fn find_or_add(looks: &mut Vec<Look>, look: usize, wanted: Look) -> usize {
    if let Some(at) = looks.iter().rposition(|other| *other == wanted) {
        return at;
    }
    if looks.len() >= usize::from(u16::MAX) {
        return look;
    }
    looks.push(wanted);
    looks.len() - 1
}

fn span(start: (u32, u32), end: (u32, u32)) -> Span {
    let clamp = |at: u32, count: usize| (at as usize).min(count - 1);
    Span {
        rows: [clamp(start.0, ROWS), clamp(end.0, ROWS).max(clamp(start.0, ROWS))],
        cols: [clamp(start.1, COLUMNS), clamp(end.1, COLUMNS).max(clamp(start.1, COLUMNS))],
    }
}

fn look(style: &Style) -> Look {
    let ink = |color: calamine::Color| t3_ui::rgb(color.to_argb() & 0x00ff_ffff);
    let mut look = Look { vertical: Align::End, size: Some(11.0 * 4.0 / 3.0), ..Look::default() };
    if let Some(font) = &style.font {
        look.bold = font.is_bold();
        look.italic = font.is_italic();
        look.underline = font.has_underline();
        look.strike = font.has_strikethrough();
        look.ink = font.color.map(ink);
        look.size = font.size.map(|size| (size as f32).clamp(4.0, 96.0) * 4.0 / 3.0).or(look.size);
    }
    if let Some(fill) = style.fill.as_ref().filter(|fill| fill.is_visible()) {
        look.fill = fill.get_color().map(ink);
    }
    if let Some(alignment) = &style.alignment {
        look.align = match alignment.horizontal {
            HorizontalAlignment::Center
            | HorizontalAlignment::CenterContinuous
            | HorizontalAlignment::Distributed => Align::Center,
            HorizontalAlignment::Right => Align::End,
            _ => Align::Start,
        };
        look.vertical = match alignment.vertical {
            VerticalAlignment::Top | VerticalAlignment::Justify => Align::Start,
            VerticalAlignment::Center | VerticalAlignment::Distributed => Align::Center,
            _ => Align::End,
        };
        look.wrap = alignment.wrap_text;
    }
    look
}

/// A value as text, and the side it sits on when its style names none.
fn write(value: &DataRef<'_>, format: Option<&number::Format>) -> (Written, Align) {
    let plain = |text: String| Written { text, ink: None };
    let number = |value: f64| match format {
        Some(format) => format.number(value),
        None => plain(number::general(value)),
    };
    let words = |text: &str| match format {
        Some(format) => plain(format.text(text).into_owned()),
        None => plain(text.to_owned()),
    };
    match value {
        DataRef::Int(value) => (number(*value as f64), Align::End),
        DataRef::Float(value) => (number(*value), Align::End),
        DataRef::DateTime(value) => (moment(value, format), Align::End),
        DataRef::String(text) => (words(text), Align::Start),
        DataRef::SharedString(text) => (words(text), Align::Start),
        DataRef::DateTimeIso(text) | DataRef::DurationIso(text) => {
            (plain(text.clone()), Align::End)
        }
        DataRef::Bool(value) => {
            (plain(if *value { "TRUE" } else { "FALSE" }.into()), Align::Center)
        }
        DataRef::Error(error) => (plain(error.to_string()), Align::Center),
        DataRef::Empty => (Written::default(), Align::Start),
    }
}

fn moment(value: &ExcelDateTime, format: Option<&number::Format>) -> Written {
    if let Some(format) = format {
        return format.number(value.as_f64());
    }
    let (year, month, day, hour, minute, second, _) = value.to_ymd_hms_milli();
    let date = format!("{year:04}-{month:02}-{day:02}");
    let time = format!("{hour:02}:{minute:02}:{second:02}");
    let number = value.as_f64();
    let text = if value.is_duration() {
        let seconds = (number * 86_400.0).round() as i64;
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else if number < 1.0 {
        time
    } else if number.fract() == 0.0 {
        date
    } else {
        format!("{date} {time}")
    };
    Written { text, ink: None }
}

/// Words on the left, numbers on the right, the rest between, for formats read without styles.
fn plain_looks() -> Vec<Look> {
    let look = |align| Look { align, vertical: Align::Center, ..Look::default() };
    [Align::Start, Align::Center, Align::End].map(look).to_vec()
}

fn plain_look(side: Align) -> usize {
    match side {
        Align::Start => 0,
        Align::Center => 1,
        Align::End => 2,
    }
}

fn xlsb(source: Source, room: &mut Room) -> Result<Vec<Sheet>, Failure> {
    let mut book: Xlsb<_> = Xlsb::new(source).map_err(|_| Failure::from(BROKEN))?;
    let mut sheets = Vec::new();
    for name in visible(&book) {
        let mut cells = Cells::with(plain_looks());
        let mut cut = false;
        let Ok(mut reader) = book.worksheet_cells_reader(&name) else {
            continue;
        };
        while let Ok(Some(cell)) = reader.next_cell() {
            let (row, col) = cell.get_position();
            if row as usize >= ROWS || room.is_over(&cells) {
                cut = true;
                break;
            }
            let (written, side) = write(cell.get_value(), None);
            if col as usize >= COLUMNS || written.text.is_empty() {
                cut |= col as usize >= COLUMNS;
                continue;
            }
            cells.push(row as usize, col as usize, plain_look(side), &written.text);
        }
        drop(reader);
        room.take(&cells);
        sheets.push(finish(name, cells, Merges::default(), Vec::new(), None, cut));
    }
    Ok(sheets)
}

fn xls(source: Source, room: &mut Room) -> Result<Vec<Sheet>, Failure> {
    let mut options = XlsOptions::default();
    options.max_cells = 4 * CELLS;
    let mut book = Xls::new_with_options(source, options).map_err(|error| match error {
        XlsError::Password => Failure::from(LOCKED),
        _ => Failure::from(BROKEN),
    })?;
    let mut sheets = Vec::new();
    for name in visible(&book) {
        let Ok(range) = book.worksheet_range(&name) else {
            continue;
        };
        let mut cells = Cells::with(plain_looks());
        let mut cut = false;
        let (top, left) = range.start().unwrap_or_default();
        for (row, col, value) in range.used_cells() {
            let (row, col) = (row + top as usize, col + left as usize);
            if row >= ROWS || room.is_over(&cells) {
                cut = true;
                break;
            }
            let (written, side) = write(&borrowed(value), None);
            cells.push(row, col, plain_look(side), &written.text);
        }
        room.take(&cells);
        sheets.push(finish(name, cells, Merges::default(), Vec::new(), None, cut));
    }
    Ok(sheets)
}

fn borrowed(value: &Data) -> DataRef<'_> {
    match value {
        Data::Int(value) => DataRef::Int(*value),
        Data::Float(value) => DataRef::Float(*value),
        Data::String(text) => DataRef::SharedString(text),
        Data::Bool(value) => DataRef::Bool(*value),
        Data::DateTime(value) => DataRef::DateTime(*value),
        Data::DateTimeIso(text) => DataRef::DateTimeIso(text.clone()),
        Data::DurationIso(text) => DataRef::DurationIso(text.clone()),
        Data::Error(error) => DataRef::Error(error.clone()),
        Data::Empty => DataRef::Empty,
    }
}

/// OpenDocument sheets carry each cell as it was last shown. They are read here rather than by
/// calamine, which would make room for every cell a repeat count claims.
fn ods(package: &mut Package, room: &mut Room) -> Result<Vec<Sheet>, Failure> {
    let source = package.text("content.xml").ok_or(BROKEN)?;
    let mut reader = quick_xml::Reader::from_str(&source);
    let mut sheets = Vec::new();
    let mut name = String::new();
    // Styles that hide the sheets they are on, and whether this sheet has one.
    let mut hiding = Vec::new();
    let (mut style, mut hidden) = (String::new(), false);
    let mut cells = Cells::with(plain_looks());
    let mut merges = Merges::default();
    let mut cut = false;
    let (mut row, mut col, mut row_repeat) = (0_usize, 0_usize, 1_usize);
    // The cell being read: how often it repeats, its side, and its words so far.
    let mut open: Option<(usize, Align, String)> = None;
    let mut in_words = 0;
    // What each repeated row holds, to write it out again.
    let mut line: Vec<(usize, Align, String)> = Vec::new();
    loop {
        let (tag, empty) = match reader.read_event() {
            Ok(Event::Start(tag)) => (tag, false),
            Ok(Event::Empty(tag)) => (tag, true),
            Ok(Event::Text(text)) if in_words > 0 => {
                if let Some((_, _, words)) = &mut open {
                    words.push_str(&text.into_inner());
                }
                continue;
            }
            Ok(Event::GeneralRef(name)) if in_words > 0 => {
                if let Some((_, _, words)) = &mut open {
                    let name = format!("&{};", &*name);
                    words.push_str(&quick_xml::escape::unescape(&name).unwrap_or_default());
                }
                continue;
            }
            Ok(Event::End(tag)) => {
                let tag = tag.name();
                match xml::local(tag.as_ref()) {
                    "p" => in_words -= i32::from(in_words > 0),
                    "table-cell" => {
                        if let Some((repeat, side, words)) = open.take() {
                            hold(&mut line, &mut col, repeat, side, words, &mut cut);
                        }
                    }
                    "table-row" => {
                        // Only the empty rows at a sheet's end repeat by the million.
                        let repeat = if line.is_empty() { 0 } else { row_repeat };
                        for at in row..row.saturating_add(repeat) {
                            if at >= ROWS || room.is_over(&cells) {
                                cut = true;
                                break;
                            }
                            for (col, side, words) in &line {
                                cells.push(at, *col, plain_look(*side), words);
                            }
                        }
                        row = row.saturating_add(row_repeat);
                        line.clear();
                    }
                    "table" => {
                        room.take(&cells);
                        let done = std::mem::take(&mut cells);
                        let merges = std::mem::take(&mut merges);
                        if !hidden {
                            let name = std::mem::take(&mut name);
                            sheets.push(finish(name, done, merges, Vec::new(), None, cut));
                        }
                        cut = false;
                    }
                    _ => {}
                }
                continue;
            }
            Ok(Event::Eof) | Err(_) => break,
            Ok(_) => continue,
        };
        let kind = tag.name();
        let kind = xml::local(kind.as_ref());
        let repeat = |name: &str| attribute(&tag, name).and_then(|n| n.parse::<usize>().ok());
        match kind {
            "style" => style = attribute(&tag, "style:name").unwrap_or_default(),
            "table-properties" => {
                if attribute(&tag, "table:display").as_deref() == Some("false") {
                    hiding.push(style.clone());
                }
            }
            "table" => {
                name = attribute(&tag, "table:name").unwrap_or_default();
                hidden = attribute(&tag, "table:style-name").is_some_and(|it| hiding.contains(&it));
                row = 0;
            }
            "table-row" => {
                col = 0;
                row_repeat = repeat("table:number-rows-repeated").unwrap_or(1).max(1);
                if empty {
                    row = row.saturating_add(row_repeat);
                }
            }
            "table-cell" | "covered-table-cell" => {
                let count = repeat("table:number-columns-repeated").unwrap_or(1).max(1);
                let cols = repeat("table:number-columns-spanned").unwrap_or(1).clamp(1, COLUMNS);
                let rows = repeat("table:number-rows-spanned").unwrap_or(1).clamp(1, ROWS);
                if cols * rows > 1 {
                    let end = ((row + rows - 1) as u32, (col + cols - 1) as u32);
                    merges.push(span((row as u32, col as u32), end));
                }
                let side = match attribute(&tag, "office:value-type").as_deref() {
                    Some("float" | "percentage" | "currency" | "date" | "time") => Align::End,
                    Some("boolean") => Align::Center,
                    _ => Align::Start,
                };
                if empty {
                    col = col.saturating_add(count);
                } else if kind == "table-cell" {
                    open = Some((count, side, String::new()));
                }
            }
            "p" if !empty => {
                in_words += 1;
                if let Some((_, _, words)) = open.as_mut().filter(|(_, _, words)| !words.is_empty())
                {
                    words.push('\n');
                }
            }
            "s" => {
                if let Some((_, _, words)) = &mut open {
                    let count = repeat("text:c").unwrap_or(1).min(200);
                    words.extend(std::iter::repeat_n(' ', count));
                }
            }
            _ => {}
        }
    }
    Ok(sheets)
}

fn attribute(tag: &BytesStart<'_>, name: &str) -> Option<String> {
    let found = tag.attributes().with_checks(false).flatten().find(|it| it.key.as_ref() == name)?;
    let value: &str = found.value.as_ref();
    Some(quick_xml::escape::unescape(value).ok()?.into_owned())
}

fn hold(
    line: &mut Vec<(usize, Align, String)>,
    col: &mut usize,
    repeat: usize,
    side: Align,
    words: String,
    cut: &mut bool,
) {
    let end = col.saturating_add(repeat);
    if !words.is_empty() {
        *cut |= end > COLUMNS;
        line.extend((*col..end.min(COLUMNS)).map(|col| (col, side, words.clone())));
    }
    *col = end;
}

/// Works out sizes once the cells are known.
fn finish(
    name: String,
    cells: Cells,
    merges: Merges,
    charts: Vec<Placed>,
    layout: Option<&Layout>,
    cut: bool,
) -> Sheet {
    let mut rows = cells.rows();
    let (mut count, mut widest) = cells.extent();
    for [down, across] in charts.iter().map(Placed::extent) {
        rows = rows.max(down.min(ROWS));
        count = count.max(across.min(COLUMNS));
    }
    widest.resize(count, String::new());
    let (heights, widths): (Vec<f32>, Vec<f32>) = match layout {
        Some(layout) => (
            (0..rows).map(|row| layout.height(row).unwrap_or(HEIGHT)).collect(),
            layout.columns(count),
        ),
        None => {
            let widths = widest.iter().map(|text| (text_width(text) + 14.0).clamp(64.0, 320.0));
            (vec![22.0; rows], widths.collect())
        }
    };
    let mut grid = Grid::new(Kind::Sheet, Axis::of(heights), Axis::of(widths));
    if let Some(layout) = layout {
        let [frozen_rows, frozen_cols] = layout.frozen;
        grid.frozen = [frozen_rows.min(rows), frozen_cols.min(count)];
    }
    grid.gutter = 28.0 + 7.0 * rows.max(1).ilog10() as f32;
    Sheet { name, cells, merges, links: Default::default(), charts, grid, cut }
}
