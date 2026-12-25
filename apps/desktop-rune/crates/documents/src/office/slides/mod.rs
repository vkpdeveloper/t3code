//! Slides, drawn from their shapes.

use rune::{Align, Color, El, FillRule, LineCap, Path, Shape as Ink, col, el};
use t3_core::App;

use super::chart::Chart;
use super::{Document, paged};
use crate::chrome;
use crate::flow::{Block, Paper, draw as draw_block, open_web};
use crate::picture::Picture;
use crate::state::{Entry, Id};

mod forms;
mod read;
pub mod theme;
mod words;

pub use forms::Form;
pub use read::open;

pub struct Deck {
    pub slides: Vec<Slide>,
    pub size: [f32; 2],
    pub fit: paged::Fit,
    pub notice: Option<&'static str>,
}

#[derive(Default)]
pub struct Slide {
    pub ground: Fill,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Default)]
pub enum Fill {
    #[default]
    None,
    Solid(Color),
    /// An angle as CSS counts them, and stops.
    Gradient(f32, Vec<(f32, Color)>),
    /// A picture, and how much of each side is cut away: left, top, right, bottom.
    Picture(Picture, [f32; 4]),
}

#[derive(Default)]
pub struct Shape {
    /// Left, top, width, height.
    pub place: [f32; 4],
    /// Clockwise, in radians.
    pub turn: f32,
    /// Mirrored left to right, and top to bottom.
    pub flip: [bool; 2],
    pub form: Form,
    pub fill: Fill,
    pub line: Option<(f32, Color)>,
    pub words: Option<Words>,
    pub chart: Option<Box<Chart>>,
}

pub struct Words {
    pub blocks: Vec<Block>,
    /// Left, top, right, bottom.
    pub inset: [f32; 4],
    pub anchor: Align,
}

pub fn view(app: &App, id: Id, entry: &Entry, deck: &Deck, page: El) -> El {
    let count = deck.slides.len();
    let pages = paged::Pages { count, size, fixed: true, draw };
    page.child(paged::bar(app, entry, ["{count} slide", "{count} slides"], count))
        .children(deck.notice.map(|notice| chrome::notice(app, notice)))
        .child(paged::view(app, id, &deck.fit, pages))
}

fn size(doc: &Document, _: usize) -> [f32; 2] {
    match doc {
        Document::Slides(deck) => deck.size,
        _ => [1.0; 2],
    }
}

fn draw(_: &App, doc: &Document, index: usize, scale: f32) -> El {
    let Document::Slides(deck) = doc else {
        return el();
    };
    let Some(slide) = deck.slides.get(index) else {
        return el();
    };
    let [width, height] = deck.size.map(|side| side * scale);
    let ground =
        filled(el().absolute(0.0, 0.0).size(width, height), &slide.ground, [width, height]);
    let shapes: Vec<_> = slide.shapes.iter().map(|shape| draw_shape(shape, scale)).collect();
    el().size(width, height).child(ground).children(shapes)
}

fn filled(place: El, fill: &Fill, [width, height]: [f32; 2]) -> El {
    match fill {
        Fill::None => place,
        Fill::Solid(color) => place.fill(*color),
        Fill::Gradient(angle, stops) => place.linear_gradient(*angle, stops),
        Fill::Picture(picture, [left, top, right, bottom]) => {
            let across = width / (1.0 - left - right).max(0.01);
            let down = height / (1.0 - top - bottom).max(0.01);
            let whole = el().absolute(-left * across, -top * down).size(across, down);
            place.clip_rounded(0.0).child(whole.pixels(&picture.pixels))
        }
    }
}

fn draw_shape(shape: &Shape, scale: f32) -> El {
    let [x, y, width, height] = shape.place.map(|side| side * scale);
    let place = el().absolute(x, y).size(width, height);
    let line = shape.line.map(|(size, color)| ((size * scale).max(0.75), color));
    let body = el().absolute(0.0, 0.0).size(width, height);
    let body = match &shape.form {
        Form::Rect | Form::Round(_) | Form::Ellipse => {
            let small = width.min(height);
            let radius = match shape.form {
                Form::Round(share) => small * share,
                _ => 0.0,
            };
            let mut body = filled(body, &shape.fill, [width, height]);
            if matches!(shape.form, Form::Ellipse) && (width - height).abs() > 1.0 {
                body = el().absolute(0.0, 0.0).size(width, height);
                let path = forms::ellipse([width, height]);
                body = body.shape(painted(&path, &shape.fill, line));
            } else {
                let radius = if matches!(shape.form, Form::Ellipse) { small / 2.0 } else { radius };
                body = body.radius(radius);
                if let Some((size, color)) = line {
                    body = body.border(size, color);
                }
            }
            body
        }
        Form::Path(path) => {
            let [across, down] = shape.flip;
            let points = |[x, y]: [f32; 2]| {
                let x = if across { 1.0 - x } else { x };
                let y = if down { 1.0 - y } else { y };
                [x * width, y * height]
            };
            body.shape(painted(&path.set(points), &shape.fill, line))
        }
    };
    let place = place.child(body);
    let chart = shape.chart.as_ref().map(|chart| chart.draw([width, height], scale));
    let place = place.children(chart);
    let place = match &shape.words {
        Some(words) => place.child(draw_words(words, [width, height], scale)),
        None => place,
    };
    if shape.turn == 0.0 { place } else { place.rotate(shape.turn) }
}

fn painted(path: &Path, fill: &Fill, line: Option<(f32, Color)>) -> Ink {
    let mut ink = Ink::new();
    let color = match fill {
        Fill::Solid(color) => Some(*color),
        Fill::Gradient(_, stops) => stops.first().map(|(_, color)| *color),
        Fill::None | Fill::Picture(..) => None,
    };
    if let Some(color) = color {
        ink = ink.fill_path_with(path, FillRule::NonZero, color);
    }
    if let Some((size, color)) = line {
        ink = ink.stroke_path(path, size, LineCap::Butt, color);
    }
    ink
}

fn draw_words(words: &Words, [width, height]: [f32; 2], scale: f32) -> El {
    let [left, top, right, bottom] = words.inset.map(|side| side * scale);
    let paper = Paper::white(scale);
    let follow = open_web();
    let inner = (width - left - right).max(8.0);
    let blocks: Vec<_> = words
        .blocks
        .iter()
        .map(|block| draw_block(block, &paper, inner / scale, &follow))
        .collect();
    let place = col()
        .absolute(0.0, 0.0)
        .size(width, height)
        .pl(left)
        .pr(right)
        .pt(top)
        .pb(bottom)
        .child(col().w_full().children(blocks));
    match words.anchor {
        Align::Start => place,
        Align::Center => place.justify_center(),
        Align::End => place.justify_end(),
    }
}
