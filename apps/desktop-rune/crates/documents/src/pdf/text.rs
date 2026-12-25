//! The words of a page and where each letter sits, for selecting, copying and finding.

use hayro::hayro_interpret::TransformExt;
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::{
    BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image, ImageDrawProps,
    InterpreterCache, InterpreterSettings, SoftMask, interpret_page,
};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, BezPath, Point, Rect};

/// More than anyone selects from one page, and enough to bound a hostile one.
const LETTERS: usize = 200_000;

#[derive(Default)]
pub struct PageText {
    pub text: String,
    /// `x, y, width, height` of every `char` of `text`, in page points from the top left.
    pub boxes: Vec<[f32; 4]>,
}

pub fn read(page: &Page<'_>, settings: &InterpreterSettings) -> PageText {
    let cache = InterpreterCache::new();
    let (width, height) = page.render_dimensions();
    let bounds = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    let upright = page.initial_transform(true).to_kurbo();
    let mut context = Context::new(upright, bounds, &cache, page.xref(), settings.clone());
    let mut reader = Reader { bounds, ..Reader::default() };
    interpret_page(page, &mut context, &mut reader);
    reader.page
}

#[derive(Default)]
struct Reader {
    page: PageText,
    bounds: Rect,
    /// Where the last letter ended, its direction, and its size.
    last: Option<(Point, f64, f64)>,
}

impl Reader {
    fn put(&mut self, letters: &str, letter: Affine, advance: f64) {
        let start = letter * Point::ZERO;
        let end = letter * Point::new(advance, 0.0);
        let top = letter * Point::new(0.0, 1000.0);
        let size = (top - start).hypot();
        if !size.is_finite() || size < 0.1 || !self.bounds.inflate(4.0, 4.0).contains(start) {
            return;
        }
        let along = end - start;
        let turn = if along.hypot() > 0.0 { along.atan2() } else { 0.0 };
        if let Some((from, last_turn, last_size)) = self.last {
            let gap = start - from;
            let (sin, cos) = last_turn.sin_cos();
            let ahead = gap.x * cos + gap.y * sin;
            let aside = (gap.y * cos - gap.x * sin).abs();
            let em = last_size.max(size);
            let same_line = aside < em * 0.4 && (turn - last_turn).abs() < 0.1;
            if !same_line || ahead < -em {
                self.space('\n', from, last_size);
            } else if ahead > em * 0.15 {
                self.space(' ', from, last_size);
            }
        }
        // Ascent and descent of an ordinary face, so neighbouring lines do not overlap.
        let corners = [(0.0, 880.0), (0.0, -220.0), (advance, 880.0), (advance, -220.0)]
            .map(|(x, y)| letter * Point::new(x, y));
        let around = Rect::from_points(corners[0], corners[3])
            .union(Rect::from_points(corners[1], corners[2]));
        let count = letters.chars().count().max(1) as f64;
        let step = around.width() / count;
        for (index, c) in letters.chars().enumerate() {
            let x = around.x0 + step * index as f64;
            self.page.text.push(c);
            self.page.boxes.push([x, around.y0, step, around.height()].map(|value| value as f32));
        }
        self.last = Some((end, turn, size));
    }

    fn space(&mut self, c: char, at: Point, size: f64) {
        if !self.page.text.ends_with(char::is_whitespace) && !self.page.text.is_empty() {
            self.page.text.push(c);
            self.page
                .boxes
                .push([at.x, at.y - size * 0.88, 0.0, size * 1.1].map(|value| value as f32));
        }
    }
}

impl Device<'_> for Reader {
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, '_>, props: DrawProps<'_>, _: &DrawMode) {
        for glyph in run.glyphs() {
            if self.page.boxes.len() >= LETTERS {
                return;
            }
            let advance = match &**glyph {
                Glyph::Outline(outline) => outline.advance_width(),
                _ => None,
            };
            let letter = props.transform * glyph.transform();
            let advance = f64::from(advance.unwrap_or(500.0));
            match glyph.as_unicode() {
                Some(BfString::Char(c)) if c.is_whitespace() => {
                    self.put(" ", letter, advance);
                }
                Some(BfString::Char(c)) if !c.is_control() => {
                    self.put(c.encode_utf8(&mut [0; 4]), letter, advance);
                }
                Some(BfString::String(letters)) => self.put(&letters, letter, advance),
                _ => {}
            }
        }
    }

    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'_>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'_>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_image(&mut self, _: Image<'_, '_>, _: ImageDrawProps<'_>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}
