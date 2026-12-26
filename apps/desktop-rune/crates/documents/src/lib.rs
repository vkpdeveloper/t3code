//! PDF, spreadsheet, Word, slides, EPUB, notebook and table viewers.
//!
//! [`viewer`] draws any file [`supports`] knows from its bytes. Files are decoded on their own
//! thread and kept by content, so the same bytes open once however often they are drawn. Nothing
//! in a file is ever run or fetched: links leave the app only when pressed.

use std::sync::Arc;

use rune::{Cx, El};
use t3_core::App;

mod chrome;
mod flow;
mod grid;
mod html;
mod notebook;
mod office;
mod pdf;
mod picture;
mod state;
mod table;
mod text;

pub fn register(app: &mut App) {
    app.insert(state::Docs::default());
}

/// Whether [`viewer`] can draw a file with this name.
pub fn supports(path: &str) -> bool {
    state::Kind::of(path).is_some()
}

/// Draws a PDF, sheet, document, book, notebook or table.
pub fn viewer(app: &App, cx: &mut Cx<App>, path: &str, bytes: &Arc<[u8]>) -> El {
    state::view(app, cx, path, bytes)
}

/// The readable part of an HTML attachment, without scripts, images or navigation.
pub struct Html(Vec<flow::Block>);

impl Html {
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let source = std::str::from_utf8(bytes).ok()?;
        let mut page = html::parse(source);
        page.remove_links();
        let blocks = html::blocks(&page, 14.0, &mut |_| None);
        (!blocks.is_empty()).then_some(Self(blocks))
    }

    pub fn draw(&self, app: &App, width: f32, zoom: f32) -> El {
        let paper = flow::Paper::app(app, zoom);
        let inert: flow::Follow = std::rc::Rc::new(|_, _, _| {});
        let blocks = self.0.iter().map(|block| flow::draw(block, &paper, width, &inert));
        rune::col().w_full().selection_group(true).children(blocks)
    }
}
