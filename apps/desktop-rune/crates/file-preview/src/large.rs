//! Texts too long for the editor: only the lines in view are laid out, and nothing wraps.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use rune::{El, GrowthSpec, Tx, col, el, row, text};
use t3_core::App;
use t3_ui::font;

use crate::asset::MB;
use crate::state::{Content, FileKey, Files};

pub const LIMIT: u64 = 256 * MB;
const MAX_LINES: usize = 5_000_000;
const MAX_LINE: usize = MB as usize;
/// A row draws this much of a line. The rest is still there to search and copy.
const SHOWN: usize = 10_000;
pub const ROW: f32 = 18.0;

pub struct LargeText {
    pub text: Arc<str>,
    /// Where each line starts.
    starts: Arc<[u32]>,
    pub bytes: u64,
}

impl LargeText {
    pub fn new(text: String, bytes: u64) -> Result<Self, &'static str> {
        let breaks = text.bytes().enumerate().filter(|(_, byte)| *byte == b'\n');
        let mut starts = vec![0u32];
        for (at, _) in breaks {
            if at - *starts.last().unwrap_or(&0) as usize > MAX_LINE {
                return Err("A line or record exceeds the 1 MB preview limit.");
            }
            if starts.len() > MAX_LINES {
                return Err("Text previews support up to 5 million rows.");
            }
            starts.push(u32::try_from(at + 1).map_err(|_| "This file is too large to preview.")?);
        }
        let last = *starts.last().unwrap_or(&0) as usize;
        if text.len() - last > MAX_LINE {
            return Err("A line or record exceeds the 1 MB preview limit.");
        }
        if last == text.len() && starts.len() > 1 {
            starts.pop();
        }
        Ok(Self { text: text.into(), starts: starts.into(), bytes })
    }

    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// The bytes of a line counted from 0, without its break.
    pub fn line(&self, index: usize) -> Range<usize> {
        let start = self.starts.get(index).map_or(self.text.len(), |start| *start as usize);
        let end = self.starts.get(index + 1).map_or(self.text.len(), |next| *next as usize);
        start..start + self.text[start..end].trim_end_matches(['\n', '\r']).len()
    }

    pub fn line_at(&self, byte: usize) -> usize {
        self.starts.partition_point(|start| *start as usize <= byte).saturating_sub(1)
    }
}

pub fn scroll_key(key: &FileKey) -> String {
    format!("{}:rows", key.id())
}

/// Scrolls so that a line counted from 0 sits in the middle.
pub fn center(tx: &mut Tx, key: &FileKey, line: usize) {
    let scroll = scroll_key(key);
    tx.read_layout(scroll.clone(), move |_: &mut App, rect: Option<[f32; 4]>, tx: &mut Tx| {
        if let Some([.., height]) = rect {
            let top = (line as f32 * ROW - (height - ROW) / 2.0).max(0.0);
            tx.scroll_to_instant(scroll, 0.0, top);
        }
    });
}

/// The text with its size above and the find bar over it.
pub fn page(app: &App, key: &FileKey, large: &LargeText) -> El {
    let size = crate::load::size_label(app, large.lines(), large.bytes);
    let size = text(size).font(font::TINY).color(app.colors.text_muted);
    let body = col().w_full().grow(1.0).min_h(0.0).child(view(key, large));
    let body = body.children(crate::find::bar(app, key));
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(crate::states::strip(app, el().child(size)))
        .child(body)
}

fn view(key: &FileKey, large: &LargeText) -> El {
    let digits = large.lines().to_string().len().max(3);
    let gutter = digits as f32 * 7.3 + 24.0;
    let of = Rc::new(key.clone());
    let rows = col()
        .key(format!("{}:lines", key.id()))
        .growth(GrowthSpec::default())
        .virtual_rows(
            large.lines(),
            ROW,
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| line(app, &of, index, gutter),
        )
        .virtual_rows_version(large.bytes);
    // Takes the focus so that Ctrl+F reaches this file.
    let scroll = el().key(scroll_key(key)).focusable(true).no_focus_ring();
    scroll.w_full().grow(1.0).min_h(0.0).scroll_xy().child(rows)
}

fn line(app: &App, key: &FileKey, index: usize, gutter: f32) -> El {
    let files = app.get::<Files>();
    let Some(file) = files.file(key) else { return row() };
    let Content::Large(large) = &file.content else { return row() };
    let range = large.line(index);
    let shown = &large.text[range.clone()];
    let shown = shown.char_indices().nth(SHOWN).map_or(shown, |(at, _)| &shown[..at]);
    let mut code = text(shown.to_owned()).font(font::MONO).color(app.colors.text).selectable(true);
    for (found, active) in files.find.within(key, range.start..range.start + shown.len()) {
        let found = found.start - range.start..found.end - range.start;
        code = code.text_highlight(crate::find::highlight(app, found, active));
    }
    let number = text((index + 1).to_string()).font(font::MONO).color(app.colors.text_faint);
    let marked = file.marked == Some(index as u32 + 1);
    let line = row()
        .h(ROW)
        .w_full()
        .items_center()
        .child(row().w(gutter).px(12.0).justify_end().child(number))
        .child(code);
    if marked { line.fill(app.colors.row_selected) } else { line }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_found_without_their_breaks() {
        let large = LargeText::new("one\r\ntwo\n\nfour\n".into(), 15).unwrap();
        let lines: Vec<_> = (0..large.lines()).map(|at| &large.text[large.line(at)]).collect();
        assert_eq!(lines, ["one", "two", "", "four"]);
        assert_eq!([0, 4, 5, 9, 14].map(|byte| large.line_at(byte)), [0, 0, 1, 2, 3]);
        assert_eq!(LargeText::new(String::new(), 0).unwrap().lines(), 1);
        assert!(LargeText::new("x".repeat(MAX_LINE + 2), 0).is_err());
    }
}
