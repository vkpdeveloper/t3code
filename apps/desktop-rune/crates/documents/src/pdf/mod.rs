//! PDF pages: drawn at the size they are shown, searchable, and selectable.

use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

use rune::{Pixels, PositionedText, TextEdit, Tx};
use t3_core::App;

use crate::state::{self, Id};

mod find;
mod links;
mod text;
mod view;
mod worker;

pub use view::view;
pub use worker::serve;

use links::Link;
use worker::{Order, Worker};

const GAP: f64 = 16.0;
const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 3.0;
const STEP: f32 = 0.25;
/// Enough for a page that fills a large screen, small enough to hold several.
const PAGE_PIXELS: f32 = 8_000_000.0;
/// Pages kept drawn to each side of the ones on screen.
const NEARBY: usize = 3;

pub struct Drawn {
    scale: f32,
    /// `None` when the page could not be drawn.
    pixels: Option<Pixels>,
    text: Option<PositionedText>,
    links: Vec<Link>,
}

pub struct Hit {
    page: usize,
    ranges: Vec<Range<usize>>,
    /// How far down the page the first one is, in page points.
    down: f32,
}

#[derive(Default)]
pub struct Find {
    open: bool,
    pub query: TextEdit,
    generation: u64,
    busy: bool,
    failed: Option<&'static str>,
    /// Pages with a match, in order.
    hits: Vec<Hit>,
    at: usize,
}

impl Find {
    fn finish(&mut self, generation: u64, outcome: Result<(), &'static str>) {
        if generation == self.generation {
            self.busy = false;
            self.failed = outcome.err();
        }
    }
}

pub struct Document {
    sizes: Vec<[f32; 2]>,
    /// Heights of the pages before each one, at 100%.
    tops: Vec<f64>,
    widest: f32,
    /// The file has more pages than are shown.
    cut: bool,
    worker: Worker,
    drawn: HashMap<usize, Drawn>,
    /// `None` fits the page to the width.
    zoom: Option<f32>,
    viewport: [f32; 2],
    offset: [f32; 2],
    density: f32,
    current: usize,
    /// Moves on whenever a row would draw differently.
    version: u64,
    pub find: Find,
}

impl Document {
    fn new(sizes: Vec<[f32; 2]>, cut: bool, worker: Worker) -> Self {
        let tops = sizes
            .iter()
            .scan(0.0, |top, size| {
                let start = *top;
                *top += f64::from(size[1]);
                Some(start)
            })
            .collect();
        Self {
            widest: sizes.iter().fold(1.0, |widest, size| size[0].max(widest)),
            sizes,
            tops,
            cut,
            worker,
            drawn: HashMap::new(),
            zoom: None,
            viewport: [0.0; 2],
            offset: [0.0; 2],
            density: 1.0,
            current: 0,
            version: 0,
            find: Find::default(),
        }
    }

    /// Points on screen to a page point.
    fn scale(&self) -> f32 {
        let fit = (self.viewport[0] - 2.0 * GAP as f32) / self.widest;
        self.zoom.unwrap_or(fit).clamp(0.05, 8.0)
    }

    fn top(&self, page: usize, scale: f32) -> f64 {
        GAP * (page + 1) as f64 + self.tops[page] * f64::from(scale)
    }

    /// The page at or after a distance down the document.
    fn page_at(&self, y: f64, scale: f32) -> usize {
        let after = |page: usize| self.top(page, scale) + f64::from(self.sizes[page][1] * scale);
        let (mut low, mut high) = (0, self.sizes.len() - 1);
        while low < high {
            let middle = (low + high) / 2;
            if after(middle) < y { low = middle + 1 } else { high = middle }
        }
        low
    }

    fn width(&self, scale: f32) -> f32 {
        (self.widest * scale + 2.0 * GAP as f32).max(self.viewport[0])
    }

    fn visible(&self) -> Range<usize> {
        let (scale, top) = (self.scale(), f64::from(self.offset[1]));
        let last = self.page_at(top + f64::from(self.viewport[1]), scale);
        self.page_at(top, scale)..last + 1
    }

    fn order(&self, page: usize) -> Order {
        let [width, height] = self.sizes[page];
        let most = (PAGE_PIXELS / (width * height)).sqrt();
        // The rasteriser's own limit on a side.
        let side = 16_000.0 / width.max(height);
        let scale = self.scale() * self.density.clamp(1.0, 2.0);
        Order { page, scale: scale.min(most).min(side) }
    }

    /// Asks for the pages on screen, then their neighbours, and lets go of the far ones.
    fn fetch(&mut self) {
        if self.viewport[0] <= 0.0 {
            return;
        }
        let shown = self.visible();
        let near = shown.start.saturating_sub(NEARBY)..(shown.end + NEARBY).min(self.sizes.len());
        self.drawn.retain(|page, _| near.contains(page));
        let after = shown.end..(shown.end + 1).min(self.sizes.len());
        let before = shown.start.saturating_sub(1)..shown.start;
        let wanted = shown.chain(after).chain(before).map(|page| self.order(page));
        let missing = wanted.filter(|order| {
            let ready = self.drawn.get(&order.page);
            ready.is_none_or(|ready| (ready.scale / order.scale - 1.0).abs() > 0.01)
        });
        self.worker.draw(missing.collect());
    }
}

fn scroller(id: Id) -> String {
    format!("pdf-{id}")
}

fn drawn(app: &mut App, tx: &mut Tx, id: Id, page: usize, drawn: Drawn) {
    if let Some(doc) = state::pdf_mut(app, id) {
        doc.drawn.insert(page, drawn);
        doc.version += 1;
        doc.fetch();
        tx.instant();
    }
}

fn found(app: &mut App, tx: &mut Tx, id: Id, generation: u64, hit: Hit) {
    let Some(doc) = state::pdf_mut(app, id) else {
        return;
    };
    if doc.find.generation != generation {
        return;
    }
    let first = doc.find.hits.is_empty();
    doc.find.hits.push(hit);
    doc.version += 1;
    if first {
        show_match(app, tx, id, 0);
    }
}

fn go_to(app: &mut App, tx: &mut Tx, id: Id, page: usize) {
    if let Some(doc) = state::pdf(app, id) {
        let page = page.min(doc.sizes.len() - 1);
        let y = (doc.top(page, doc.scale()) - GAP) as f32;
        tx.scroll_to(scroller(id), doc.offset[0], y);
    }
}

/// Zooms and keeps the point of the page under `anchor`, in the viewport, where it is.
fn zoom_to(app: &mut App, tx: &mut Tx, id: Id, zoom: Option<f32>, anchor: [f32; 2]) {
    let Some(doc) = state::pdf_mut(app, id) else {
        return;
    };
    let old = doc.scale();
    let at = f64::from(doc.offset[1] + anchor[1]);
    let page = doc.page_at(at, old);
    let down = (at - doc.top(page, old)) / f64::from(old);
    let edge = |doc: &Document, scale: f32| (doc.width(scale) - doc.sizes[page][0] * scale) / 2.0;
    let across = (doc.offset[0] + anchor[0] - edge(doc, old)) / old;
    doc.zoom = zoom.map(|zoom| zoom.clamp(MIN_ZOOM, MAX_ZOOM));
    let new = doc.scale();
    let x = (edge(doc, new) + across * new - anchor[0]).max(0.0);
    let y = (doc.top(page, new) + down * f64::from(new)) as f32 - anchor[1];
    doc.offset = [x, y.max(0.0)];
    doc.version += 1;
    doc.fetch();
    tx.scroll_to_instant(scroller(id), x, y.max(0.0));
    tx.instant();
}

/// One step along the quarters, from wherever a pinch left it.
fn step(app: &mut App, tx: &mut Tx, id: Id, up: bool) {
    if let Some(doc) = state::pdf(app, id) {
        let steps = doc.scale() / STEP;
        let next = if up { (steps + 0.01).floor() + 1.0 } else { (steps - 0.01).ceil() - 1.0 };
        let middle = doc.viewport.map(|side| side / 2.0);
        zoom_to(app, tx, id, Some(next * STEP), middle);
    }
}

fn open_find(app: &mut App, tx: &mut Tx, id: Id) {
    if let Some(doc) = state::pdf_mut(app, id) {
        doc.find.open = true;
        tx.focus(view::find_key(id), false);
        tx.animated();
    }
}

fn close_find(app: &mut App, tx: &mut Tx, id: Id) {
    if let Some(doc) = state::pdf_mut(app, id) {
        let generation = doc.find.generation + 1;
        doc.find = Find { generation, ..Find::default() };
        doc.version += 1;
        doc.worker.search(generation, None);
        tx.focus(scroller(id), false);
        tx.animated();
    }
}

/// Searches a moment after the last keystroke.
fn search(app: &mut App, id: Id) {
    let Some(doc) = state::pdf_mut(app, id) else {
        return;
    };
    let generation = doc.find.generation + 1;
    doc.find.generation = generation;
    doc.find.hits.clear();
    doc.find.at = 0;
    doc.find.failed = None;
    doc.find.busy = !doc.find.query.text.trim().is_empty();
    doc.version += 1;
    if !doc.find.busy {
        return doc.worker.search(generation, None);
    }
    t3_ui::after(app, Duration::from_millis(250), move |app, tx| {
        tx.live_only();
        if let Some(doc) = state::pdf(app, id).filter(|doc| doc.find.generation == generation) {
            doc.worker.search(generation, Some(doc.find.query.text.clone()));
        }
    });
}

fn show_match(app: &mut App, tx: &mut Tx, id: Id, step: isize) {
    let Some(doc) = state::pdf_mut(app, id) else {
        return;
    };
    let count = doc.find.hits.len() as isize;
    if count == 0 {
        return;
    }
    doc.find.at = (doc.find.at as isize + step).rem_euclid(count) as usize;
    doc.version += 1;
    let hit = &doc.find.hits[doc.find.at];
    let page = hit.page;
    let scale = doc.scale();
    let y = doc.top(page, scale) as f32 + hit.down * scale - doc.viewport[1] / 3.0;
    tx.scroll_to(scroller(id), doc.offset[0], y.max(0.0));
}
