//! Ebooks: chapters in reading order, set in the app's own type and colours.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use rune::{Cx, El, GrowthSpec, ScrollSpec, Tx, col, row};
use rune_kit::ComboboxOption;
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, SearchSelect};

use super::package::{Package, Pictures, resolve};
use super::{Document, xml};
use crate::flow::{Block, Follow, Paper, draw};
use crate::state::{self, Entry, Failure, Id};
use crate::text::is_web;
use crate::{chrome, html};

const NO_CHAPTERS: &str = "This EPUB has no chapters or too many chapters to preview.";
const PROTECTED: &str = "This ebook requires a reader that supports its DRM.";
const CHAPTERS: usize = 2_000;
/// Markup read from one book.
const MARKUP: usize = 48 << 20;
const WIDTH: f32 = 680.0;
const SIZE: f32 = 15.0;
/// Of the reading size, per press.
const STEP: f32 = 0.25;

pub struct Book {
    chapters: Vec<Chapter>,
    at: usize,
    scale: f32,
}

struct Chapter {
    path: String,
    name: Option<String>,
    blocks: Vec<Block>,
}

pub fn open(bytes: &Arc<[u8]>) -> Result<Book, Failure> {
    let mut package = Package::open(bytes)?;
    if is_protected(&mut package) {
        return Err(PROTECTED.into());
    }
    let unreadable = || Failure::from("This EPUB has no readable package.");
    let container = package.text("META-INF/container.xml").ok_or_else(unreadable)?;
    let container = xml::parse(&container).ok_or_else(unreadable)?;
    let root = container.find("rootfile").and_then(|root| root.get("full-path"));
    let root = root.ok_or_else(unreadable)?;
    let folder = root.rsplit_once('/').map_or("", |(folder, _)| folder);
    let source = package.text(root).ok_or_else(unreadable)?;
    let opf = xml::parse(&source).ok_or_else(unreadable)?;
    let manifest = opf.child("manifest").ok_or_else(unreadable)?;
    let spine = opf.child("spine").ok_or_else(unreadable)?;
    let items: HashMap<_, _> = manifest
        .all("item")
        .filter_map(|item| Some((item.get("id")?, resolve(folder, &plain(item.get("href")?)))))
        .collect();
    let nav = manifest.all("item").find(|item| {
        item.get("properties").is_some_and(|kinds| kinds.split(' ').any(|kind| kind == "nav"))
    });
    let nav = nav.and_then(|item| item.get("id")).or_else(|| spine.get("toc"));
    let names = nav.and_then(|id| items.get(id)).map(|path| names(&mut package, path));
    let names = names.unwrap_or_default();

    let order: Vec<_> = spine
        .all("itemref")
        .filter_map(|item| Some((items.get(item.get("idref")?)?, item.get("linear") != Some("no"))))
        .collect();
    if order.is_empty() || order.len() > CHAPTERS {
        return Err(NO_CHAPTERS.into());
    }
    let mut pictures = Pictures::default();
    let mut left = MARKUP;
    let chapters = order.iter().map(|(path, _)| {
        let source = package.text(path).unwrap_or_default();
        let source = if source.len() <= left { source } else { String::new() };
        left -= source.len();
        let page = html::parse(&source);
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let body = page.find("body").unwrap_or(&page);
        let blocks = html::blocks(body, SIZE, &mut |address| {
            pictures.read(&mut package, resolve(folder, &plain(address)))
        });
        let name = names.get(*path).cloned().or_else(|| html::heading(body));
        Chapter { path: (*path).clone(), name, blocks }
    });
    let chapters: Vec<_> = chapters.collect();
    if chapters.iter().all(|chapter| chapter.blocks.is_empty()) {
        return Err(NO_CHAPTERS.into());
    }
    let at = order.iter().position(|(_, linear)| *linear).unwrap_or(0);
    Ok(Book { chapters, at, scale: 1.0 })
}

/// Fonts may be scrambled with these two and still be read by anyone.
fn is_protected(package: &mut Package) -> bool {
    if package.bytes("META-INF/license.lcpl").is_some() {
        return true;
    }
    let Some(source) = package.text("META-INF/encryption.xml") else {
        return false;
    };
    let root = xml::parse(&source).unwrap_or_default();
    root.all("EncryptedData").any(|data| {
        let method = data.child("EncryptionMethod").and_then(|method| method.get("Algorithm"));
        !matches!(
            method,
            Some("http://www.idpf.org/2008/embedding" | "http://ns.adobe.com/pdf/enc#RC")
        )
    })
}

/// Chapter names by path, from either kind of table of contents.
fn names(package: &mut Package, path: &str) -> HashMap<String, String> {
    let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
    let source = package.text(path).unwrap_or_default();
    let root = xml::parse(&source).unwrap_or_default();
    let mut found = HashMap::new();
    let mut waiting = vec![&root];
    while let Some(element) = waiting.pop() {
        let (address, name) = match &*element.name {
            "a" => (element.get("href"), Some(element.text())),
            "navPoint" => (
                element.child("content").and_then(|content| content.get("src")),
                element.child("navLabel").map(xml::Element::text),
            ),
            _ => (None, None),
        };
        if let (Some(address), Some(name)) = (address, name) {
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            if !name.is_empty() {
                // Reading goes in order, so a chapter keeps the name of its first entry.
                found.entry(resolve(folder, &plain(address))).or_insert(name);
            }
        }
        let children: Vec<_> = element.elements().collect();
        waiting.extend(children.into_iter().rev());
    }
    found
}

/// An address without its fragment, and with its escapes read.
fn plain(address: &str) -> String {
    let address = address.split(['#', '?']).next().unwrap_or_default();
    let mut bytes = Vec::with_capacity(address.len());
    let mut rest = address.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = |byte: &u8| char::from(*byte).to_digit(16);
        let code = match (first, after) {
            (b'%', [high, low, ..]) => hex(high).zip(hex(low)),
            _ => None,
        };
        match code {
            Some((high, low)) => {
                bytes.push((high * 16 + low) as u8);
                rest = &after[2..];
            }
            None => {
                bytes.push(*first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn book_mut(app: &mut App, id: Id) -> Option<&mut Book> {
    match state::office_mut(app, id)? {
        Document::Book(book) => Some(book),
        _ => None,
    }
}

fn scroller(id: Id) -> String {
    format!("book-{id}")
}

fn turn(app: &mut App, tx: &mut Tx, id: Id, to: usize) {
    let Some(book) = book_mut(app, id) else {
        return;
    };
    if to < book.chapters.len() {
        book.at = to;
        tx.scroll_to_instant(scroller(id), 0.0, 0.0);
        tx.instant();
    }
}

fn follow(id: Id) -> Follow {
    Rc::new(move |app, address, tx| {
        if is_web(address) {
            return t3_ui::open_link(app, tx, address);
        }
        let Some(book) = book_mut(app, id) else {
            return;
        };
        let path = plain(address);
        if path.is_empty() {
            return;
        }
        let here = &book.chapters[book.at].path;
        let folder = here.rsplit_once('/').map_or("", |(folder, _)| folder);
        let path = resolve(folder, &path);
        if let Some(to) = book.chapters.iter().position(|chapter| chapter.path == path) {
            turn(app, tx, id, to);
        }
    })
}

fn resize(app: &mut App, id: Id, to: f32) {
    if let Some(book) = book_mut(app, id) {
        book.scale = to.clamp(0.5, 2.0);
    }
}

pub fn view(app: &App, _cx: &mut Cx<App>, id: Id, entry: &Entry, book: &Book, page: El) -> El {
    let (at, scale, count) = (book.at, book.scale, book.chapters.len());
    let numbers = [("p", (at + 1).into()), ("n", count.into())];
    let line = t(app, "Chapter {p} of {n}", &numbers);
    let line = format!("{line} · {}", chrome::size(app, entry.size()));
    let options = book.chapters.iter().enumerate().map(|(index, chapter)| {
        let fallback = || t(app, "Chapter {n}", &[("n", (index + 1).into())]);
        ComboboxOption::new(index.to_string(), chapter.name.clone().unwrap_or_else(fallback))
    });
    let chapters = SearchSelect::new(format!("chapters-{id}"), t(app, "Chapter", &[]))
        .options(options.collect())
        .current(at.to_string())
        .on_change(move |app, chosen, tx| {
            if let Ok(to) = chosen.parse() {
                turn(app, tx, id, to);
            }
        });
    let reset = Button::new(format!("{}%", (scale * 100.0).round()))
        .key("reset")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .tooltip(t(app, "Reset reading size", &[]))
        .on_press(move |app, _| resize(app, id, 1.0));
    let bar = chrome::bar(app)
        .child(chrome::tool(app, Icon::ChevronLeft, "Previous chapter", at > 0, move |app, tx| {
            turn(app, tx, id, at.saturating_sub(1));
        }))
        .child(row().flex_basis(220.0).shrink().min_w(136.0).child(chapters.build(app)))
        .child(chrome::tool(
            app,
            Icon::ChevronRight,
            "Next chapter",
            at + 1 < count,
            move |app, tx| {
                turn(app, tx, id, at + 1);
            },
        ))
        .child(row().grow(1.0).shrink().min_w(0.0).px(8.0).child(chrome::status(app, line)))
        .child(chrome::tool(
            app,
            Icon::Minus,
            "Decrease reading size",
            scale > 0.5,
            move |app, _| {
                resize(app, id, scale - STEP);
            },
        ))
        .child(row().min_w(56.0).justify_center().child(reset.build(app)))
        .child(chrome::tool(
            app,
            Icon::Plus,
            "Increase reading size",
            scale < 2.0,
            move |app, _| {
                resize(app, id, scale + STEP);
            },
        ));

    let blocks = book.chapters[at].blocks.len();
    let list = col()
        .key(format!("chapter-{at}"))
        .w_full()
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows(
            blocks,
            90.0,
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| {
                let Some(Document::Book(book)) = state::office(app, id) else {
                    return row();
                };
                let Some(block) =
                    book.chapters.get(at).and_then(|chapter| chapter.blocks.get(index))
                else {
                    return row();
                };
                let paper = Paper::app(app, book.scale);
                let inner = draw(block, &paper, WIDTH / book.scale, &follow(id));
                let [top, bottom] =
                    [index == 0, index + 1 == blocks].map(|edge| if edge { 32.0 } else { 0.0 });
                let place = row().w_full().justify_center().px(24.0).pt(top).pb(bottom);
                place.child(col().w_full().max_w(WIDTH).shrink().child(inner))
            },
        )
        .virtual_rows_version((at, scale.to_bits()));
    let reader = col()
        .key(scroller(id))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .focusable(true)
        .fill(app.colors.canvas)
        .child(list);
    page.child(bar).child(reader)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_addresses() {
        assert_eq!(plain("a%20b/%C3%A9.xhtml#x"), "a b/é.xhtml");
        assert_eq!(plain("100%"), "100%");
    }
}
