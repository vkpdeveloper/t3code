//! Making an image ready to send. Everything here blocks, so it runs off the UI thread.

use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use rune::{
    ImageLimits, Pixels, RasterFormat, decode_rgba_scaled, downsample_rgba, encode_jpeg_rgb8,
    encode_png_rgba8, encode_webp_lossless, probe_raster_with_format,
};

use crate::kind::{MAX_IMAGE, Refusal};

/// Models look at images no larger than this, so a longer side only costs time.
const MAX_SIDE: u32 = 2000;
/// The largest square the JPEG encoder takes.
const MAX_ENCODED_SIDE: u32 = 4600;
/// Twice the strip's thumbnail on a sharp screen, with room to crop a wide picture.
const THUMB_SIDE: u32 = 256;
/// Largest picture kept in memory to look at and draw on.
const VIEW_SIDE: u32 = 4096;
const JPEG_QUALITIES: [u8; 4] = [92, 85, 78, 68];
const JPEG_SCALES: [f32; 2] = [0.75, 0.55];

pub const JPEG: &str = "image/jpeg";
pub const PNG: &str = "image/png";
pub const WEBP: &str = "image/webp";

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn pixels(self) -> Pixels {
        Pixels::from_rgba(self.width, self.height, self.rgba)
    }

    pub fn shrunk(&self, side: u32) -> Option<Picture> {
        let share = (side as f32 / self.width.max(self.height) as f32).min(1.0);
        let fit = |edge: u32| ((edge as f32 * share).round() as u32).clamp(1, edge);
        let (width, height) = (fit(self.width), fit(self.height));
        let rgba = downsample_rgba(self.width, self.height, &self.rgba, width, height).ok()?;
        Some(Picture { width, height, rgba })
    }
}

pub struct Ready {
    pub bytes: Arc<[u8]>,
    pub mime: &'static str,
    pub thumb: Option<Picture>,
}

/// Checks an image and makes it smaller where that helps. The original bytes go unchanged when
/// they already fit.
pub fn prepare(bytes: Vec<u8>, resize: bool) -> Result<Ready, Refusal> {
    let bytes: Arc<[u8]> = bytes.into();
    let (info, format) =
        probe_raster_with_format(&bytes, limits()).map_err(|_| Refusal::NotAnImage)?;
    let mime = match format {
        RasterFormat::Png => PNG,
        RasterFormat::Jpeg | RasterFormat::Heif => JPEG,
        RasterFormat::Gif => "image/gif",
        RasterFormat::Webp => WEBP,
        _ => return Err(Refusal::UnsupportedImage),
    };
    let [width, height] = info.encoded_size;
    let fits = bytes.len() as u64 <= MAX_IMAGE;
    let shrinks = matches!(format, RasterFormat::Png | RasterFormat::Jpeg);
    let oversized = resize && shrinks && width.max(height) > MAX_SIDE;
    if fits && !oversized && format != RasterFormat::Heif {
        let thumb = decode(bytes.clone(), THUMB_SIDE)?;
        return Ok(Ready { bytes, mime, thumb: Some(thumb) });
    }
    if !shrinks && format != RasterFormat::Heif {
        return Err(Refusal::ImageTooLarge);
    }
    let side = if resize { MAX_SIDE } else { MAX_ENCODED_SIDE };
    let picture = decode(bytes, side)?;
    let (bytes, mime) = encode(&picture, mime).ok_or(Refusal::ImageTooLarge)?;
    Ok(Ready { bytes: bytes.into(), mime, thumb: picture.shrunk(THUMB_SIDE) })
}

/// The upright picture, its longer side at most `side`.
pub fn decode(bytes: Arc<[u8]>, side: u32) -> Result<Picture, Refusal> {
    let decoded = block_on(decode_rgba_scaled(bytes, side, limits()));
    let (width, height, rgba) = decoded.map_err(|_| Refusal::NotAnImage)?;
    Ok(Picture { width, height, rgba })
}

pub fn decode_to_view(bytes: Arc<[u8]>) -> Result<Picture, Refusal> {
    decode(bytes, VIEW_SIDE)
}

pub fn thumb(bytes: Arc<[u8]>) -> Option<Picture> {
    decode(bytes, THUMB_SIDE).ok()
}

/// Writes `picture` as `mime`, or as JPEG when that would be too large to send.
pub fn encode(picture: &Picture, mime: &'static str) -> Option<(Vec<u8>, &'static str)> {
    let Picture { width, height, rgba } = picture;
    let lossless = match mime {
        PNG => encode_png_rgba8(*width, *height, rgba).ok(),
        WEBP => encode_webp_lossless(*width, *height, rgba).ok(),
        _ => None,
    };
    if let Some(bytes) = lossless.filter(|bytes| bytes.len() as u64 <= MAX_IMAGE) {
        return Some((bytes, mime));
    }
    let rgb = on_white(rgba);
    for quality in JPEG_QUALITIES {
        // An image too large for the encoder is still worth trying at a smaller scale.
        let Ok(bytes) = encode_jpeg_rgb8(*width, *height, &rgb, quality) else { break };
        if bytes.len() as u64 <= MAX_IMAGE {
            return Some((bytes, JPEG));
        }
    }
    JPEG_SCALES.iter().find_map(|scale| {
        let side = (*width).max(*height) as f32 * scale;
        let small = picture.shrunk(side as u32)?;
        let quality = JPEG_QUALITIES[JPEG_QUALITIES.len() - 1];
        let rgb = on_white(&small.rgba);
        let bytes = encode_jpeg_rgb8(small.width, small.height, &rgb, quality).ok()?;
        (bytes.len() as u64 <= MAX_IMAGE).then_some((bytes, JPEG))
    })
}

/// JPEG has no transparency.
fn on_white(rgba: &[u8]) -> Vec<u8> {
    let mix = |channel: u8, alpha: u8| {
        let (channel, alpha) = (u32::from(channel), u32::from(alpha));
        ((channel * alpha + 255 * (255 - alpha) + 127) / 255) as u8
    };
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| [mix(r, a), mix(g, a), mix(b, a)])
        .collect()
}

/// Lays `over` on `under`. They may differ by a rounding pixel at the far edges.
pub fn compose(under: &mut Picture, over: &Picture) {
    let (columns, rows) = (over.width.min(under.width), over.height.min(under.height));
    for y in 0..rows as usize {
        let from = y * over.width as usize * 4;
        let to = y * under.width as usize * 4;
        let length = columns as usize * 4;
        let source = over.rgba[from..from + length].as_chunks::<4>().0;
        let target = under.rgba[to..to + length].as_chunks_mut::<4>().0;
        for (below, above) in target.iter_mut().zip(source) {
            *below = blend(*below, *above);
        }
    }
}

fn blend(below: [u8; 4], above: [u8; 4]) -> [u8; 4] {
    match above[3] {
        0 => below,
        255 => above,
        _ => {
            let (a, b) = (f32::from(above[3]) / 255.0, f32::from(below[3]) / 255.0);
            let alpha = a + b * (1.0 - a);
            let mix = |i: usize| {
                let mixed = f32::from(above[i]) * a + f32::from(below[i]) * b * (1.0 - a);
                (mixed / alpha).round() as u8
            };
            [mix(0), mix(1), mix(2), (alpha * 255.0).round() as u8]
        }
    }
}

/// `photo.heic` as JPEG is `photo.jpg`.
pub fn rename(name: &str, mime: &str) -> String {
    let own: &[&str] = match mime {
        JPEG => &["jpg", "jpeg", "jfif"],
        PNG => &["png"],
        WEBP => &["webp"],
        "image/gif" => &["gif"],
        _ => return name.to_owned(),
    };
    let extension = crate::kind::extension(name);
    if own.contains(&extension.as_str()) {
        return name.to_owned();
    }
    let stem = &name[..name.len() - extension.len()];
    format!("{}.{}", stem.trim_end_matches('.'), own[0])
}

const fn limits() -> ImageLimits {
    ImageLimits::new()
        .with_max_source_side(30_000)
        .with_max_source_pixels(200_000_000)
        .with_first_frame_only(true)
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn block_on<T>(future: impl Future<Output = T>) -> T {
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Picture {
        let rgba = (0..width * height).flat_map(|i| [i as u8, (i >> 8) as u8, 90, 255]).collect();
        Picture { width, height, rgba }
    }

    #[test]
    fn only_large_images_are_shrunk() {
        let small = encode(&picture(300, 40), PNG).unwrap().0;
        let kept = prepare(small.clone(), true).unwrap();
        assert_eq!((&*kept.bytes, kept.mime), (small.as_slice(), PNG));
        assert_eq!(kept.thumb.unwrap().width, 256);

        let wide = encode(&picture(2400, 60), PNG).unwrap().0;
        let shrunk = prepare(wide.clone(), true).unwrap();
        let back = decode(shrunk.bytes, 9000).unwrap();
        assert_eq!((back.width, back.height, shrunk.mime), (2000, 50, PNG));
        assert_eq!(*prepare(wide.clone(), false).unwrap().bytes, *wide);
    }

    #[test]
    fn text_is_not_an_image() {
        assert_eq!(prepare(b"hello".to_vec(), true).err(), Some(Refusal::NotAnImage));
    }

    #[test]
    fn a_new_format_gets_its_own_extension() {
        assert_eq!(rename("trip.v2.heic", JPEG), "trip.v2.jpg");
        assert_eq!(rename("a.JPEG", JPEG), "a.JPEG");
        assert_eq!(rename("noext", PNG), "noext.png");
    }

    #[test]
    fn marks_cover_what_is_under_them() {
        let mut under = Picture { width: 2, height: 1, rgba: vec![0, 0, 0, 255, 10, 20, 30, 0] };
        let over = Picture { width: 3, height: 1, rgba: [[255, 0, 0, 128]; 3].concat() };
        compose(&mut under, &over);
        assert_eq!(under.rgba, [128, 0, 0, 255, 255, 0, 0, 128]);
    }
}
