//! Pictures inside files, decoded once and never larger than a page needs.

use rune::Pixels;
use rune::image::{ImageLimits, SvgRasterOptions, raster_rgba_contain, svg_rgba_with_options};

const SIDE: u32 = 1600;
/// Decoded pixels one file may hold.
const TOTAL: usize = 128 << 20;

#[derive(Clone)]
pub struct Picture {
    pub pixels: Pixels,
    /// Pixels, after shrinking to [`SIDE`].
    pub size: [f32; 2],
}

/// How much more a file may decode.
pub struct Budget(usize);

impl Default for Budget {
    fn default() -> Self {
        Self(TOTAL)
    }
}

impl Budget {
    pub fn read(&mut self, bytes: &[u8]) -> Option<Picture> {
        if self.0 == 0 {
            return None;
        }
        let (width, height, rgba) = if is_svg(bytes) {
            svg_rgba_with_options(bytes, &SvgRasterOptions::new(SIDE)).ok()?
        } else {
            raster_rgba_contain(bytes, SIDE, SIDE, ImageLimits::new()).ok()?
        };
        self.0 = self.0.saturating_sub(rgba.len());
        let size = [width as f32, height as f32];
        Some(Picture { pixels: Pixels::from_rgba(width, height, rgba), size })
    }
}

fn is_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.trim_ascii_start().starts_with(b"<") && head.windows(4).any(|word| word == b"<svg")
}
