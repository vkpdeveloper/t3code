//! QR codes, for a link that another device should open.

use qrcodegen::{QrCode, QrCodeEcc};
use rune::{El, ImageFilter, Pixels, col, el};

use crate::rgb;

/// The picture of a link's QR code, one pixel per module with the quiet edge scanners need.
/// Keep it: drawing the same picture again is free, a new one is not.
pub fn qr(url: &str) -> Option<Pixels> {
    const EDGE: i32 = 2;
    let code = QrCode::encode_text(url, QrCodeEcc::Medium).ok()?;
    let side = code.size() + EDGE * 2;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let ink = if code.get_module(x - EDGE, y - EDGE) { 0 } else { 255 };
            rgba.extend([ink, ink, ink, 255]);
        }
    }
    Some(Pixels::from_rgba(side as u32, side as u32, rgba))
}

/// Always dark on white, whatever the theme: that is what cameras read.
pub fn qr_card(pixels: &Pixels, size: f32, label: String) -> El {
    let code = el().pixels(pixels).size(size, size).image_filter(ImageFilter::Nearest);
    col()
        .size(size + 16.0, size + 16.0)
        .padding(8.0)
        .radius(10.0)
        .fill(rgb(0xffffff))
        .child(code)
        .role("img")
        .label(label)
}
