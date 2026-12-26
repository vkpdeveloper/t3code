//! The copy menu under a table.

use rune::{ClipboardContent, Cx, El, Tx, el};
use rune_kit::markdown::{Block, Table, parse};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Menu, MenuItem};

use crate::formats;
use crate::state::{Mark, State, TableMenu, copied, piece};
use crate::view::NOTES;

const MENU: &str = "markdown-table";

#[derive(Clone, Copy)]
enum Format {
    Markdown,
    Csv,
    Html,
    Chat,
}

pub fn open(app: &mut App, tx: &mut Tx, table: TableMenu) {
    app.get_mut::<State>().table = Some(table);
    t3_ui::open(app, tx, MENU);
}

/// The menu hangs from the button in the message, which cannot hold it: rows there are cached.
pub fn menu(app: &App, cx: &mut Cx<App>, open: &TableMenu) -> El {
    let Some([x, y, w, h]) = cx.window_layout(&open.button) else { return el() };
    if !t3_ui::is_open(app, MENU) {
        return el();
    }
    let trigger = t3_ui::menu(app, MENU, el().size(w, h), |menu| {
        let item = |menu: Menu, label: String, format: Format| {
            menu.item(MenuItem::new(label).on_select(move |app, tx| copy(app, tx, format)))
        };
        let menu = item(menu, t!(app, "Copy as Markdown"), Format::Markdown);
        let menu = item(menu, t!(app, "Copy as CSV"), Format::Csv);
        let menu = item(menu, t!(app, "Copy as HTML"), Format::Html);
        item(menu, t!(app, "Copy for chat apps"), Format::Chat)
    });
    el().absolute(x, y).size(w, h).child(trigger)
}

fn copy(app: &mut App, tx: &mut Tx, format: Format) {
    let Some(open) = app.get_mut::<State>().table.take() else { return };
    let Some(message) = app.get::<State>().find(&open.message) else { return };
    let found = {
        let doc = message.doc.borrow();
        let source = match open.piece.checked_sub(NOTES) {
            Some(note) => doc.notes.get(note).map(|(_, text)| text.as_str()),
            None => piece(&doc.parts, open.piece).map(|piece| piece.text.as_str()),
        };
        source.and_then(|source| find(parse(source), &open))
    };
    let Some(table) = found else { return };
    match format {
        Format::Markdown => t3_ui::copy(tx, formats::markdown(&table)),
        Format::Csv => t3_ui::copy(tx, formats::csv(&table)),
        Format::Html => {
            let html = formats::html(&table);
            tx.copy_rich(ClipboardContent::new(html.clone()).with_html(html));
        }
        Format::Chat => {
            let (text, html) = formats::chat(&table);
            tx.copy_rich(ClipboardContent::new(text).with_html(html));
        }
    }
    copied(app, &open.message, (Mark::Table, (open.piece, block(&open.headers, open.rows))));
}

/// Tables have no place of their own in the renderer, so they go by what is in them.
pub fn block(headers: &[String], rows: usize) -> usize {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (headers, rows).hash(&mut hasher);
    hasher.finish() as usize
}

fn find(blocks: Vec<Block>, wanted: &TableMenu) -> Option<Table> {
    blocks.into_iter().find_map(|block| match block {
        Block::Table(table) => {
            let same = table.rows.len() == wanted.rows
                && table.head.len() == wanted.headers.len()
                && table.head.iter().zip(&wanted.headers).all(|(a, b)| a.text.trim() == b.trim());
            same.then_some(table)
        }
        Block::Quote(inner) => find(inner, wanted),
        Block::List { items, .. } => items.into_iter().find_map(|item| find(item, wanted)),
        _ => None,
    })
}
