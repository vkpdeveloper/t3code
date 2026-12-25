//! H.264 to pixels.

use openh264::decoder::{Decoder, DecoderConfig};
use openh264::formats::YUVSource;

pub struct FrameDecoder(Decoder);

impl FrameDecoder {
    pub fn new() -> Result<Self, String> {
        Decoder::with_api_config(crate::codec::load()?, DecoderConfig::new())
            .map(Self)
            .map_err(|error| error.to_string())
    }

    /// Decodes one Annex-B access unit. With `rgba`, also writes the picture there and returns its
    /// size; without it the frame only keeps the decoder in step.
    pub fn decode(
        &mut self,
        unit: &[u8],
        rgba: Option<&mut Vec<u8>>,
    ) -> Result<Option<(u32, u32)>, String> {
        let Some(frame) = self.0.decode(unit).map_err(|error| error.to_string())? else {
            return Ok(None);
        };
        let (width, height) = frame.dimensions();
        if let Some(rgba) = rgba {
            rgba.resize(width * height * 4, 255);
            to_rgba(&frame, width, height, rgba);
        }
        Ok(Some((width as u32, height as u32)))
    }
}

/// Limited range YUV 4:2:0 to RGBA. The decoder does not report the stream's colour matrix, so this
/// guesses as browsers do for an untagged one: BT.709 from 720 lines up, BT.601 below.
fn to_rgba(frame: &impl YUVSource, width: usize, height: usize, rgba: &mut [u8]) {
    // 16.16 fixed point: red from V, green from U and V, blue from U.
    let [rv, gu, gv, bu]: [i32; 4] = if height >= 720 {
        [117_489, -13_975, -34_925, 138_438]
    } else {
        [104_597, -25_675, -53_279, 132_201]
    };
    let (y_stride, u_stride, v_stride) = frame.strides();
    let (luma, u, v) = (frame.y(), frame.u(), frame.v());
    let half = width.div_ceil(2);
    for (row, out) in rgba.chunks_exact_mut(width * 4).take(height).enumerate() {
        let luma = &luma[row * y_stride..][..width];
        let u = &u[row / 2 * u_stride..][..half];
        let v = &v[row / 2 * v_stride..][..half];
        for ((out, luma), (u, v)) in out.chunks_mut(8).zip(luma.chunks(2)).zip(u.iter().zip(v)) {
            let (u, v) = (i32::from(*u) - 128, i32::from(*v) - 128);
            let (red, green, blue) = (rv * v, gu * u + gv * v, bu * u);
            for (out, luma) in out.as_chunks_mut::<4>().0.iter_mut().zip(luma) {
                let light = (i32::from(*luma) - 16) * 76_309 + (1 << 15);
                out[0] = ((light + red) >> 16).clamp(0, 255) as u8;
                out[1] = ((light + green) >> 16).clamp(0, 255) as u8;
                out[2] = ((light + blue) >> 16).clamp(0, 255) as u8;
                out[3] = 255;
            }
        }
    }
}
