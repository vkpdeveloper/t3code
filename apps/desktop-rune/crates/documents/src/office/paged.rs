//! White pages one under the other, shrunk to fit the width.

use rune::{Color, El, GrowthSpec, ScrollPos, ScrollSpec, col, el, row};
use t3_core::App;
use t3_prefs::t;

use super::Document;
use crate::chrome;
use crate::state::{self, Entry, Id};

const GAP: f32 = 16.0;

/// Remembers how wide the last layout was, which is only known after it.
#[derive(Default)]
pub struct Fit(f32);

impl Fit {
    fn scale(&self, width: f32) -> f32 {
        ((self.0 - 2.0 * GAP) / width.max(1.0)).clamp(0.05, 1.0)
    }
}

pub struct Pages {
    pub count: usize,
    pub size: fn(&Document, usize) -> [f32; 2],
    /// Slides never grow past their size. Text does when its font runs wider than the one the
    /// page was written in.
    pub fixed: bool,
    /// Fills a page, at a scale.
    pub draw: fn(&App, &Document, usize, f32) -> El,
}

pub fn view(app: &App, id: Id, fit: &Fit, pages: Pages) -> El {
    let Pages { count, size, fixed, draw } = pages;
    let measured = fit.0 > 0.0;
    let version = (measured, fit.0.to_bits());
    let list = col()
        .key("pages")
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows(
            if measured { count } else { 0 },
            900.0,
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| {
                let Some(doc) = state::office(app, id) else {
                    return row();
                };
                let [width, height] = size(doc, index);
                let scale = doc.fit().map_or(1.0, |fit| fit.scale(width));
                let sheet = el().key("sheet").w(width * scale).fill(Color::WHITE).shadow(
                    1.0,
                    6.0,
                    app.colors.shade(),
                );
                let sheet = if fixed {
                    sheet.h(height * scale).clip_rounded(0.0)
                } else {
                    sheet.min_h(height * scale)
                };
                let sheet = sheet.child(draw(app, doc, index, scale));
                let bottom = if index + 1 == count { GAP } else { 0.0 };
                row().w_full().justify_center().pt(GAP).pb(bottom).child(sheet)
            },
        )
        .virtual_rows_version(version);
    let list = if fixed {
        let height = move |app: &App, index: usize| {
            let doc = state::office(app, id)?;
            let [width, height] = size(doc, index);
            let bottom = if index + 1 == count { GAP } else { 0.0 };
            Some(height * doc.fit()?.scale(width) + GAP + bottom)
        };
        list.virtual_row_heights(height).virtual_row_heights_version(version)
    } else {
        list
    };
    col()
        .key(format!("pages-{id}"))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .focusable(true)
        .fill(app.colors.canvas)
        .on_scroll_offset_state(move |app: &mut App, pos: ScrollPos, tx| {
            let fit = state::office_mut(app, id).and_then(Document::fit_mut);
            match fit {
                Some(fit) if fit.0 != pos.viewport[0] => {
                    fit.0 = pos.viewport[0];
                    tx.instant();
                }
                _ => tx.live_only(),
            }
        })
        .child(list)
}

/// How many pages, and that they are shown to fit.
pub fn bar(app: &App, entry: &Entry, [one, many]: [&str; 2], count: usize) -> El {
    let count = chrome::count(app, one, many, count);
    let size = chrome::size(app, entry.size());
    let line = format!("{count} · {size} · {}", t(app, "Fit to width", &[]));
    chrome::bar(app).child(chrome::status(app, line))
}
