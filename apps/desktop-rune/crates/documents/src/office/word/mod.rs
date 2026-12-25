//! Word files, on the pages they were written for.

use rune::{El, col, el};
use t3_core::App;

use super::{Document, paged};
use crate::chrome;
use crate::flow::{Block, Paper, draw, open_web};
use crate::state::{Entry, Id};

mod numbering;
mod pages;
mod read;
mod styles;

pub use numbering::{bullet, number};
pub use pages::Pages;
pub use read::open;
pub use styles::{Line, Para, Run, is_mono};

pub struct Text {
    pub pages: Vec<Page>,
    pub fit: paged::Fit,
    /// Said above the pages when something was left out.
    pub notice: Option<&'static str>,
}

#[derive(Default)]
pub struct Page {
    pub sheet: Sheet,
    pub header: Vec<Block>,
    pub blocks: Vec<Block>,
    /// Footnotes.
    pub notes: Vec<Block>,
    pub footer: Vec<Block>,
}

#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub size: [f32; 2],
    /// Top, right, bottom, left.
    pub margins: [f32; 4],
    /// From the edges of the sheet to the header and footer.
    pub header: f32,
    pub footer: f32,
}

impl Default for Sheet {
    /// US Letter with inch margins, Word's own fallback.
    fn default() -> Self {
        Self { size: [816.0, 1056.0], margins: [96.0; 4], header: 48.0, footer: 48.0 }
    }
}

impl Sheet {
    /// The room for text.
    pub fn width(&self) -> f32 {
        (self.size[0] - self.margins[1] - self.margins[3]).max(60.0)
    }

    pub fn height(&self) -> f32 {
        (self.size[1] - self.margins[0] - self.margins[2]).max(60.0)
    }
}

pub fn view(app: &App, id: Id, entry: &Entry, text: &Text, page: El) -> El {
    let count = text.pages.len();
    let pages = paged::Pages { count, size, fixed: false, draw: sheet };
    page.child(paged::bar(app, entry, ["{count} page", "{count} pages"], count))
        .children(text.notice.map(|notice| chrome::notice(app, notice)))
        .child(paged::view(app, id, &text.fit, pages))
}

fn size(doc: &Document, index: usize) -> [f32; 2] {
    match doc {
        Document::Text(text) => text.pages.get(index).map_or([1.0; 2], |page| page.sheet.size),
        _ => [1.0; 2],
    }
}

fn sheet(_: &App, doc: &Document, index: usize, scale: f32) -> El {
    let Document::Text(text) = doc else {
        return el();
    };
    let Some(Page { sheet, header, blocks, notes, footer }) = text.pages.get(index) else {
        return el();
    };
    let paper = Paper::white(scale);
    let follow = open_web();
    let width = sheet.width();
    let set = |blocks: &[Block]| {
        let blocks: Vec<_> =
            blocks.iter().map(|block| draw(block, &paper, width, &follow)).collect();
        col().w_full().children(blocks)
    };
    let [top, right, bottom, left] = sheet.margins.map(|margin| margin * scale);
    let rule = el().w(150.0 * scale).h(1.0).fill(paper.line);
    let notes = (!notes.is_empty())
        .then(|| col().w_full().pt(12.0 * scale).gap(6.0 * scale).child(rule).child(set(notes)));
    col()
        .w_full()
        .min_h(sheet.size[1] * scale)
        .pl(left)
        .pr(right)
        .child(col().w_full().min_h(top).pt(sheet.header * scale).child(set(header)))
        .child(col().w_full().child(set(blocks)))
        .child(el().grow(1.0))
        .children(notes)
        .child(
            col().w_full().min_h(bottom).justify_end().pb(sheet.footer * scale).child(set(footer)),
        )
}
