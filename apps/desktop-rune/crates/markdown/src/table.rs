//! The copy menu under a table.

use rune::{ClipboardContent, Cx, El, Tx, el};
use rune_kit::markdown::{Block, Markdown, MarkdownStyle, Table, TableFrame, parse};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Menu, MenuItem};

use crate::formats;
use crate::picture::{self, Shot};
use crate::state::{self, Mark, Place, State, TableMenu, copied, piece};
use crate::view::NOTES;

const MENU: &str = "markdown-table";

#[derive(Clone, Copy)]
enum Format {
    Markdown,
    Csv,
    Html,
    Chat,
    Picture,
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
        let menu = item(menu, t!(app, "Copy for chat apps"), Format::Chat);
        item(menu, t!(app, "Copy as PNG"), Format::Picture)
    });
    el().absolute(x, y).size(w, h).child(trigger)
}

fn copy(app: &mut App, tx: &mut Tx, format: Format) {
    let Some(open) = app.get_mut::<State>().table.take() else { return };
    let Some(message) = app.get::<State>().find(&open.look.key) else { return };
    let mark = mark(open.piece, open.place);
    let doc = message.doc.borrow();
    let source = match open.piece.checked_sub(NOTES) {
        Some(note) => doc.notes.get(note).map(|(_, text)| text.as_str()),
        None => piece(&doc.parts, open.piece).map(|piece| piece.text.as_str()),
    };
    let Some(source) = source else { return };
    let Some(table) = find(parse(source), open.place) else { return };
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
        Format::Picture => {
            // One inside a list or a quote is not a run of whole lines, so it is written anew.
            let plan =
                Markdown::new(source).table_plan(open.place.block, &MarkdownStyle::neutral(true));
            let source = match plan {
                Some(plan) => plan.source().to_owned(),
                None => formats::markdown(&table),
            };
            let key = open.look.key.clone();
            return picture::copy(app, tx, &key, mark, Shot::Table { source, look: open.look });
        }
    }
    copied(app, &open.look.key, mark);
}

pub fn place(frame: &TableFrame<'_>) -> Place {
    let block = frame.key.strip_prefix('b').and_then(|block| block.parse().ok());
    Place { block: block.unwrap_or_default(), nth: frame.sub_index }
}

/// What the button of a table shows its check for.
pub fn mark(piece: usize, place: Place) -> (Mark, state::Block) {
    (Mark::Table, (piece, place.block << 16 | place.nth))
}

fn find(blocks: Vec<Block>, place: Place) -> Option<Table> {
    fn walk(block: Block, left: &mut usize) -> Option<Table> {
        match block {
            Block::Table(table) if *left == 0 => Some(table),
            Block::Table(_) => {
                *left -= 1;
                None
            }
            Block::Quote(inner) => inner.into_iter().find_map(|block| walk(block, left)),
            Block::List { items, .. } => {
                items.into_iter().flatten().find_map(|block| walk(block, left))
            }
            _ => None,
        }
    }
    walk(blocks.into_iter().nth(place.block)?, &mut { place.nth })
}
