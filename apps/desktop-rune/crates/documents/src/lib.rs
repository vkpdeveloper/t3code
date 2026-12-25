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
