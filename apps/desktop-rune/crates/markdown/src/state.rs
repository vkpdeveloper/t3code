//! What the messages on screen remember between frames.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use rune::Tx;
use rune_kit::{ImageZoom, math};
use t3_core::{App, ThreadRef};

use crate::document::{Doc, Part, Piece};
use crate::media::Media;
use crate::picture::Shot;
use crate::view::Look;

/// Messages kept before the ones not drawn for longest are dropped.
const KEPT: usize = 256;

/// A block of a message: its run of Markdown, then its place among the blocks there.
pub type Block = (usize, usize);

/// What a person changed about how one message is shown.
#[derive(Clone, Default)]
pub struct Choices {
    pub revision: u64,
    pub wrap: HashMap<Block, bool>,
    pub folded: HashSet<(Mark, Block)>,
    pub source: HashSet<Block>,
    pub details: HashMap<usize, bool>,
    pub copied: Option<(Mark, Block)>,
}

/// Diffs are counted apart from other code blocks, and tables have their own order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Code,
    Diff,
    Table,
    CodePicture,
    DiffPicture,
}

pub struct Message {
    /// Never used again for another message, as the renderer caches by it.
    pub id: u64,
    pub doc: RefCell<Doc>,
    pub choices: RefCell<Rc<Choices>>,
    drawn: Cell<u64>,
}

pub struct State {
    messages: RefCell<HashMap<String, Rc<Message>>>,
    next: Cell<u64>,
    turn: Cell<u64>,
    pub media: Rc<Media>,
    pub math: math::Client,
    pub formulas: u64,
    pub menu: Option<LinkMenu>,
    pub table: Option<TableMenu>,
    pub viewer: Option<Viewer>,
    /// What a picture is being taken of.
    pub picture: Option<Shot>,
    /// A gesture can outlive its picture by a moment, and then moves this.
    pub spare: ImageZoom,
}

pub struct LinkMenu {
    pub href: String,
    pub thread: Option<ThreadRef>,
}

/// The table whose copy menu is open.
pub struct TableMenu {
    pub button: String,
    pub look: Rc<Look>,
    pub piece: usize,
    pub place: Place,
}

/// A table's block among those of its run of Markdown, then its place among the tables there.
#[derive(Clone, Copy)]
pub struct Place {
    pub block: usize,
    pub nth: usize,
}

/// A diagram shown over the whole window.
pub struct Viewer {
    pub zoom: ImageZoom,
    pub diagram: String,
}

impl State {
    pub fn new(app: &App) -> Self {
        let math = math::Client::default();
        if let Some(handle) = app.handle.clone() {
            math.set_waker(Arc::new(move || {
                handle.update(|app: &mut App, _: &mut Tx| {
                    let state = app.get_mut::<State>();
                    if state.math.changed() {
                        state.formulas += 1;
                    }
                });
            }));
        }
        Self {
            messages: RefCell::default(),
            next: Cell::new(1),
            turn: Cell::new(0),
            media: Rc::new(Media::new(app)),
            math,
            formulas: 0,
            menu: None,
            table: None,
            viewer: None,
            picture: None,
            spare: ImageZoom::new(),
        }
    }

    pub fn message(&self, key: &str) -> Rc<Message> {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let mut messages = self.messages.borrow_mut();
        if let Some(message) = messages.get(key) {
            message.drawn.set(turn);
            return message.clone();
        }
        if messages.len() >= KEPT {
            let mut turns: Vec<u64> = messages.values().map(|m| m.drawn.get()).collect();
            turns.sort_unstable();
            let oldest = turns[KEPT / 4];
            // What a person opened or folded is worth more than the room it takes.
            messages.retain(|_, m| m.drawn.get() > oldest || m.choices.borrow().revision > 0);
        }
        let id = self.next.get();
        self.next.set(id + 1);
        let message = Rc::new(Message {
            id,
            doc: RefCell::default(),
            choices: RefCell::default(),
            drawn: Cell::new(turn),
        });
        messages.insert(key.to_owned(), message.clone());
        message
    }

    pub fn find(&self, key: &str) -> Option<Rc<Message>> {
        self.messages.borrow().get(key).cloned()
    }
}

pub fn choose(app: &mut App, key: &str, change: impl FnOnce(&mut Choices)) {
    let Some(message) = app.get::<State>().find(key) else { return };
    let mut choices = message.choices.borrow_mut();
    let choices = Rc::make_mut(&mut choices);
    change(choices);
    choices.revision += 1;
}

/// Puts `mark` on the clipboard button that was pressed, for a moment.
pub fn copied(app: &mut App, key: &str, mark: (Mark, Block)) {
    choose(app, key, |choices| choices.copied = Some(mark));
    let key = key.to_owned();
    t3_ui::after(app, std::time::Duration::from_millis(1500), move |app, _| {
        choose(app, &key, |choices| {
            choices.copied.take_if(|shown| *shown == mark);
        });
    });
}

/// Runs of Markdown in the order they are drawn, which is how they are numbered.
pub fn piece(parts: &[Part], wanted: usize) -> Option<&Piece> {
    fn walk<'a>(parts: &'a [Part], left: &mut usize) -> Option<&'a Piece> {
        parts.iter().find_map(|part| match part {
            Part::Text(piece) if *left == 0 => Some(piece),
            Part::Text(_) => {
                *left -= 1;
                None
            }
            Part::Details(details) => walk(&details.body, left),
            Part::Alert(alert) => walk(&alert.body, left),
        })
    }
    walk(parts, &mut { wanted })
}
