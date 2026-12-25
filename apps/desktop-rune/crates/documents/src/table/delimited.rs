//! Comma, semicolon and tab separated values, quoted as spreadsheets quote them.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

use super::{COLUMNS, LONG_RECORD, RECORD, ROWS, Rows, TOO_MANY_ROWS};
use crate::state::Failure;
use crate::text;

/// The file's own bytes when they are UTF-8, or its text decoded once.
pub enum Text {
    File { bytes: Arc<[u8]>, start: usize },
    Decoded(String),
}

impl Text {
    pub fn read(bytes: &Arc<[u8]>) -> Result<Self, Failure> {
        Ok(match text::decode(bytes)? {
            // Everything but a leading byte order mark was already UTF-8.
            Cow::Borrowed(text) => {
                Self::File { bytes: bytes.clone(), start: bytes.len() - text.len() }
            }
            Cow::Owned(text) => Self::Decoded(text),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        match self {
            Self::File { bytes, start } => &bytes[*start..],
            Self::Decoded(text) => text.as_bytes(),
        }
    }
}

pub struct Delimited {
    text: Text,
    comma: u8,
    columns: Vec<String>,
    /// Where each row after the header starts, then where the last one ends.
    starts: Vec<u32>,
    /// More columns than are shown.
    pub cut: bool,
}

/// One record's end, the start of the next, and how many cells it has.
struct Record {
    end: usize,
    next: usize,
    cells: usize,
}

/// Reads to the end of the record at `start`. Line breaks inside quotes belong to it.
fn record(bytes: &[u8], start: usize, comma: u8) -> Result<Record, Failure> {
    let mut quoted = false;
    let mut fresh = true;
    let mut cells = 1;
    let limit = bytes.len().min(start + RECORD);
    let mut at = start;
    while at < limit {
        let byte = bytes[at];
        if quoted {
            quoted = byte != b'"';
        } else if byte == b'"' {
            // A quote only opens a cell at its start, or reopens one after a doubled quote.
            quoted = fresh || bytes[at - 1] == b'"';
        } else if byte == comma {
            cells += 1;
            fresh = true;
            at += 1;
            continue;
        } else if byte == b'\n' || byte == b'\r' {
            let pair = byte == b'\r' && bytes.get(at + 1) == Some(&b'\n');
            return Ok(Record { end: at, next: at + 1 + usize::from(pair), cells });
        }
        fresh = false;
        at += 1;
    }
    if limit < bytes.len() {
        return Err(LONG_RECORD.into());
    }
    Ok(Record { end: limit, next: limit, cells })
}

/// The cells of one record, unquoted.
fn cells(record: &[u8], comma: u8) -> impl Iterator<Item = Cow<'_, str>> {
    let mut rest = Some(record);
    std::iter::from_fn(move || {
        let bytes = rest?;
        if bytes.first() != Some(&b'"') {
            let end = bytes.iter().position(|byte| *byte == comma);
            rest = end.map(|end| &bytes[end + 1..]);
            return Some(String::from_utf8_lossy(&bytes[..end.unwrap_or(bytes.len())]));
        }
        let mut at = 1;
        let mut doubled = false;
        while at < bytes.len() {
            if bytes[at] == b'"' {
                if bytes.get(at + 1) != Some(&b'"') {
                    break;
                }
                doubled = true;
                at += 1;
            }
            at += 1;
        }
        let inside = String::from_utf8_lossy(&bytes[1..at.min(bytes.len())]);
        let after = (at + 1).min(bytes.len());
        let tail = &bytes[after..];
        let end = tail.iter().position(|byte| *byte == comma);
        rest = end.map(|end| &tail[end + 1..]);
        let tail = &tail[..end.unwrap_or(tail.len())];
        let mut cell = if doubled { inside.replace("\"\"", "\"").into() } else { inside };
        if !tail.is_empty() {
            cell.to_mut().push_str(&String::from_utf8_lossy(tail));
        }
        Some(cell)
    })
}

/// Semicolons when they split the first records evenly and commas do not.
fn separator(bytes: &[u8], start: usize) -> u8 {
    let spread = |comma: u8| {
        let mut at = start;
        let mut counts = Vec::new();
        while at < bytes.len() && counts.len() < 20 {
            let Ok(record) = record(bytes, at, comma) else {
                break;
            };
            if record.end > at {
                counts.push(record.cells);
            }
            at = record.next;
        }
        let first = counts.first().copied().unwrap_or(1);
        let even = counts.iter().filter(|count| **count == first).count();
        (first > 1).then_some((even * 1000 / counts.len().max(1), first))
    };
    if spread(b';') > spread(b',') { b';' } else { b',' }
}

impl Delimited {
    pub fn open(bytes: &Arc<[u8]>, tabs: bool) -> Result<Self, Failure> {
        let text = Text::read(bytes)?;
        let bytes = text.bytes();
        let blank = |at: usize| bytes[at..].iter().take_while(|b| b"\r\n".contains(b)).count();
        let mut at = blank(0);
        let mut comma = if tabs { b'\t' } else { separator(bytes, at) };
        // Excel's own way of saying which separator it used.
        if let Some(named) = bytes[at..].strip_prefix(b"sep=").and_then(<[u8]>::first) {
            let first = record(bytes, at, 0)?;
            if first.end == at + 5 {
                comma = *named;
                at = first.next;
            }
        }
        if at >= bytes.len() {
            return Err("This file is empty.".into());
        }
        let header = record(bytes, at, comma)?;
        let mut columns: Vec<String> = cells(&bytes[at..header.end], comma)
            .take(COLUMNS)
            .map(|name| name.trim().to_owned())
            .collect();
        let mut widest = header.cells;
        let mut starts = Vec::new();
        let mut at = header.next;
        while at < bytes.len() {
            let row = record(bytes, at, comma)?;
            if row.end > at || columns.len() > 1 && row.next < bytes.len() {
                if starts.len() == ROWS {
                    return Err(TOO_MANY_ROWS.into());
                }
                starts.push(at as u32);
                widest = widest.max(row.cells);
            }
            at = row.next;
        }
        starts.push(at as u32);
        columns.resize(widest.min(COLUMNS), String::new());
        Ok(Self { comma, columns, starts, cut: widest > COLUMNS, text })
    }
}

impl Rows for Delimited {
    fn count(&self) -> usize {
        self.starts.len() - 1
    }

    fn columns(&self) -> &[String] {
        &self.columns
    }

    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cow<'_, str>> {
        let bytes = &self.text.bytes()[self.starts[row] as usize..self.starts[row + 1] as usize];
        let end = record(bytes, 0, self.comma).map_or(bytes.len(), |record| record.end);
        let mut found: Vec<_> =
            cells(&bytes[..end], self.comma).skip(cols.start).take(cols.len()).collect();
        found.resize(cols.len(), Cow::Borrowed(""));
        found
    }

    fn whole(&self) -> Option<Cow<'_, str>> {
        Some(String::from_utf8_lossy(self.text.bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(text: &str) -> Delimited {
        Delimited::open(&Arc::from(text.as_bytes()), false).unwrap()
    }

    fn row(table: &Delimited, row: usize) -> Vec<String> {
        let cells = table.cells(row, 0..table.columns.len());
        cells.into_iter().map(Cow::into_owned).collect()
    }

    #[test]
    fn reads_quoted_cells() {
        let table = open("\u{feff}\r\nname,note\r\n\"a, \"\"b\"\"\",\"two\nlines\"\r\nc\"d,\r\n");
        assert_eq!(table.columns, ["name", "note"]);
        assert_eq!(table.count(), 2);
        assert_eq!(row(&table, 0), ["a, \"b\"", "two\nlines"]);
        assert_eq!(row(&table, 1), ["c\"d", ""]);
    }

    #[test]
    fn finds_the_separator() {
        assert_eq!(open("a;b\n1,5;2\n2,5;3\n").columns, ["a", "b"]);
        assert_eq!(open("a,b\n1;5,2\n").columns, ["a", "b"]);
        assert_eq!(open("sep=;\na;b,c\n1;2\n").columns, ["a", "b,c"]);
    }

    #[test]
    fn makes_room_for_long_rows_and_pads_short_ones() {
        let table = open("a,b\n1,2,3\n4\n");
        assert_eq!(table.columns, ["a", "b", ""]);
        assert_eq!(row(&table, 1), ["4", "", ""]);
        assert_eq!(open("only").count(), 0);
    }

    #[test]
    fn refuses_endless_records() {
        let long = format!("a\n\"{}", "x".repeat(RECORD + 1));
        assert!(Delimited::open(&Arc::from(long.as_bytes()), false).is_err());
    }
}
