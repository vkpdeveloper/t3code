//! Each open PDF has a thread that draws what is on screen, then looks for what was asked for.
//!
//! The view replaces the list of wanted pages as it scrolls, so pages passed on the way are never
//! drawn. The thread ends with its document.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::page::Page;
use hayro::hayro_syntax::{DecryptionError, LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::peniko::ImageAlphaType;
use hayro::{PixmapSettings, RenderCache, RenderSettings};
use rune::{AppHandle, Pixels, PositionedText, Tx};
use t3_core::App;

use super::find::{Folded, fold};
use super::links::{Link, Places};
use super::text::{self, PageText};
use super::{Document, Drawn, Hit};
use crate::state::{self, Body, Failure, Id};

const PAGES: usize = 2000;
const SEARCHED_BYTES: usize = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Order {
    pub page: usize,
    /// Pixels to a page point.
    pub scale: f32,
}

#[derive(Default)]
struct Orders {
    pages: Vec<Order>,
    drawing: Option<Order>,
    search: Option<(u64, String)>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    orders: Mutex<Orders>,
    bell: Condvar,
}

impl Shared {
    fn orders(&self) -> MutexGuard<'_, Orders> {
        self.orders.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The document's end of the thread. Dropping it ends the thread.
pub struct Worker(Arc<Shared>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.orders().closed = true;
        self.0.bell.notify_one();
    }
}

impl Worker {
    /// Draws these pages, first one first, instead of any asked for before.
    pub fn draw(&self, mut pages: Vec<Order>) {
        let mut orders = self.0.orders();
        pages.retain(|order| Some(*order) != orders.drawing);
        orders.pages = pages;
        self.0.bell.notify_one();
    }

    pub fn search(&self, generation: u64, query: Option<String>) {
        self.0.orders().search = query.map(|query| (generation, query));
        self.0.bell.notify_one();
    }
}

enum Job {
    Draw(Order),
    Search,
}

struct Search {
    generation: u64,
    needle: Folded,
    page: usize,
}

/// A page's words, and where its lines start.
struct Searchable {
    words: Folded,
    lines: Vec<(usize, f32)>,
}

impl Searchable {
    fn of(page: &PageText) -> Self {
        let mut lines: Vec<(usize, f32)> = Vec::new();
        for ((at, _), area) in page.text.char_indices().zip(&page.boxes) {
            if lines.last().is_none_or(|(_, top)| (top - area[1]).abs() > 2.0) {
                lines.push((at, area[1]));
            }
        }
        Self { words: fold(&page.text), lines }
    }

    fn down(&self, at: usize) -> f32 {
        let after = self.lines.partition_point(|(start, _)| *start <= at);
        self.lines.get(after.saturating_sub(1)).map_or(0.0, |(_, top)| *top)
    }
}

/// Opens the file, answers through `done`, then works until the document is dropped.
pub fn serve<D>(
    id: Id,
    bytes: &Arc<[u8]>,
    password: &str,
    app: &AppHandle<App>,
    done: &mut Option<D>,
) where
    D: FnOnce(Result<Body, Failure>),
{
    let answer = |done: &mut Option<D>, result| {
        if let Some(done) = done.take() {
            done(result);
        }
    };
    let pdf = match Pdf::new_with_password(Arc::new(bytes.clone()), password) {
        Ok(pdf) if !pdf.pages().is_empty() => pdf,
        Err(LoadPdfError::Decryption(DecryptionError::PasswordProtected)) => {
            return answer(done, Err(Failure::Password { wrong: !password.is_empty() }));
        }
        _ => return answer(done, Err("Unable to open PDF.".into())),
    };
    let pages = pdf.pages();
    let count = pages.len().min(PAGES);
    let sizes = pages[..count]
        .iter()
        .map(|page| {
            let (width, height) = page.render_dimensions();
            [width, height]
                .map(|side| if side.is_finite() { side.clamp(1.0, 20_000.0) } else { 1.0 })
        })
        .collect();
    let shared = Arc::new(Shared::default());
    let document = Document::new(sizes, pages.len() > PAGES, Worker(shared.clone()));
    answer(done, Ok(Body::Pdf(Box::new(document))));

    let settings = InterpreterSettings::default();
    let cache = RenderCache::new();
    let places = catch_unwind(AssertUnwindSafe(|| Places::of(&pdf))).ok();
    let mut texts: Vec<Option<Searchable>> = (0..count).map(|_| None).collect();
    let mut searched = 0;
    let mut search: Option<Search> = None;
    let read = |page: &Page<'_>| -> PageText {
        catch_unwind(AssertUnwindSafe(|| text::read(page, &settings))).unwrap_or_default()
    };

    while let Some(job) = next(&shared, &mut search) {
        match (job, &mut search) {
            (Job::Draw(order), _) => {
                let page = &pages[order.page];
                let pixels =
                    catch_unwind(AssertUnwindSafe(|| draw(page, &cache, &settings, order)));
                let drawn = Drawn {
                    scale: order.scale,
                    pixels: pixels.ok(),
                    text: positioned(read(page), page),
                    links: links(places.as_ref(), page),
                };
                app.update(move |app: &mut App, tx: &mut Tx| {
                    super::drawn(app, tx, id, order.page, drawn);
                });
                shared.orders().drawing = None;
            }
            (Job::Search, Some(job)) => {
                let index = job.page;
                job.page += 1;
                let generation = job.generation;
                if let Some(page) = pages[..count].get(index) {
                    let text = texts[index].get_or_insert_with(|| {
                        let page = read(page);
                        searched += page.text.len();
                        Searchable::of(&page)
                    });
                    let ranges = text.words.matches(&job.needle);
                    if let Some(first) = ranges.first() {
                        let down = text.down(first.start);
                        let hit = Hit { page: index, ranges, down };
                        app.update(move |app: &mut App, tx: &mut Tx| {
                            super::found(app, tx, id, generation, hit);
                        });
                    }
                }
                let outcome = if searched > SEARCHED_BYTES {
                    Some(Err(
                        "This PDF has too much text to search. Save it to search in another app.",
                    ))
                } else {
                    (index + 1 >= count).then_some(Ok(()))
                };
                if let Some(outcome) = outcome {
                    search = None;
                    app.update(move |app: &mut App, _: &mut Tx| {
                        if let Some(doc) = state::pdf_mut(app, id) {
                            doc.find.finish(generation, outcome);
                        }
                    });
                }
            }
            (Job::Search, None) => {}
        }
    }
}

/// Waits for something to do. A new search replaces the one under way.
fn next(shared: &Shared, search: &mut Option<Search>) -> Option<Job> {
    let mut orders = shared.orders();
    loop {
        if orders.closed {
            return None;
        }
        if let Some((generation, query)) = orders.search.take() {
            *search = Some(Search { generation, needle: fold(&query), page: 0 });
        }
        if !orders.pages.is_empty() {
            let order = orders.pages.remove(0);
            orders.drawing = Some(order);
            return Some(Job::Draw(order));
        }
        if search.is_some() {
            return Some(Job::Search);
        }
        orders = shared.bell.wait(orders).unwrap_or_else(PoisonError::into_inner);
    }
}

fn draw<'a>(
    page: &'a Page<'a>,
    cache: &RenderCache<'a>,
    settings: &InterpreterSettings,
    order: Order,
) -> Pixels {
    let size = PixmapSettings { x_scale: order.scale, y_scale: order.scale, bg_color: WHITE };
    let image = hayro::render(page, cache, settings, &RenderSettings::default(), &size);
    let (width, height) = (u32::from(image.width()), u32::from(image.height()));
    Pixels::from_rgba(width, height, image.take_rgba8(ImageAlphaType::Alpha))
}

fn positioned(page_text: PageText, page: &Page<'_>) -> Option<PositionedText> {
    let (width, height) = page.render_dimensions();
    (!page_text.text.is_empty())
        .then(|| PositionedText::new(page_text.text, page_text.boxes).view_box(width, height))
}

fn links(places: Option<&Places>, page: &Page<'_>) -> Vec<Link> {
    let read = || places.map(|places| places.links(page)).unwrap_or_default();
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_default()
}
