//! Theme colours as the web stores them: OKLCH text such as `oklch(0.62 0.2 280)`. The maths and
//! its rounding follow `packages/shared/src/themeColors.ts`, so a theme file reads the same in
//! both apps.

use std::fmt;

use color::{ColorSpaceTag, DynamicColor, parse_color};
use serde::{Serialize, Serializer};

/// Black and white text have equal contrast on a surface of this luminance.
pub const DARK_BELOW: f64 = 0.179;

/// sRGB channels from 0 to 255.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub [f64; 3]);

pub const WHITE: Rgb = Rgb([255.0; 3]);
pub const BLACK: Rgb = Rgb([0.0; 3]);
const LIGHT_FOREGROUND: Rgb = Rgb([255.0, 250.0, 255.0]);
const DARK_FOREGROUND: Rgb = Rgb([36.0, 21.0, 35.0]);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
    pub alpha: f64,
}

fn to_linear(channel: f64) -> f64 {
    let c = channel / 255.0;
    if c.abs() <= 0.04045 { c / 12.92 } else { ((c.abs() + 0.055) / 1.055).powf(2.4).copysign(c) }
}

fn from_linear(channel: f64) -> f64 {
    let c = if channel <= 0.0031308 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    };
    c.clamp(0.0, 1.0) * 255.0
}

impl Rgb {
    pub fn oklch(self) -> Oklch {
        let [r, g, b] = self.0.map(to_linear);
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        let a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
        let bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
        Oklch {
            l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
            c: a.hypot(bb),
            h: bb.atan2(a).to_degrees(),
            alpha: 1.0,
        }
    }

    pub fn mix(self, over: Rgb, amount: f64) -> Rgb {
        Rgb(std::array::from_fn(|i| self.0[i] + (over.0[i] - self.0[i]) * amount))
    }

    pub fn luminance(self) -> f64 {
        let [r, g, b] = self.0.map(|channel| {
            let c = channel / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    pub fn is_dark(self) -> bool {
        self.luminance() < DARK_BELOW
    }

    pub fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    pub fn rounded(self) -> Rgb {
        Rgb(self.0.map(|channel| channel.clamp(0.0, 255.0).round()))
    }

    pub fn hex(self) -> String {
        let [r, g, b] = self.rounded().0.map(|channel| channel as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }

    /// White or near-black text for this background, whichever reads better.
    pub fn foreground(self) -> Rgb {
        let (light, dark) = (self.contrast(LIGHT_FOREGROUND), self.contrast(DARK_FOREGROUND));
        if light.max(dark) >= 4.5 {
            return if light >= dark { LIGHT_FOREGROUND } else { DARK_FOREGROUND };
        }
        if self.contrast(WHITE) >= self.contrast(BLACK) { WHITE } else { BLACK }
    }

    pub fn is_light_foreground(self) -> bool {
        self == LIGHT_FOREGROUND || self == WHITE
    }

    /// `text` faded into this background as far as `minimum` contrast allows.
    pub fn faded_text(self, text: Rgb, minimum: f64) -> Rgb {
        let (mut readable, mut low, mut high) = (text, 0.0, 1.0);
        for _ in 0..12 {
            let amount = (low + high) / 2.0;
            let candidate = text.mix(self, amount);
            if candidate.contrast(self) >= minimum {
                (readable, low) = (candidate, amount);
            } else {
                high = amount;
            }
        }
        readable
    }
}

impl Oklch {
    pub const fn new(l: f64, c: f64, h: f64) -> Self {
        Self { l, c, h, alpha: 1.0 }
    }

    /// Any literal CSS colour.
    pub fn parse(text: &str) -> Option<Self> {
        let parsed = parse_color(text.trim()).ok()?;
        let [x, y, z, alpha] = parsed.components.map(f64::from);
        let color = match parsed.cs {
            ColorSpaceTag::Oklch => Self::new(x, y, z),
            _ => {
                let [r, g, b, _] = srgb(parsed);
                Rgb([r, g, b].map(|channel| f64::from(channel) * 255.0)).oklch()
            }
        };
        let finite = [color.l, color.c, color.h, alpha].iter().all(|part| part.is_finite());
        // Rounded as it prints, so a colour equals itself read back from a file.
        let round = |value: f64, places: f64| (value * places).round() / places;
        let c = round(color.c.max(0.0), 1e6);
        finite.then(|| Self {
            l: round(color.l.clamp(0.0, 1.0), 1e6),
            c,
            h: if c == 0.0 { 0.0 } else { round(color.h.rem_euclid(360.0), 1e3) },
            alpha: round(alpha.clamp(0.0, 1.0), 1e4),
        })
    }

    fn linear(self) -> [f64; 3] {
        let (sin, cos) = self.h.to_radians().sin_cos();
        let (a, b) = (self.c * cos, self.c * sin);
        let l = (self.l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
        let m = (self.l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
        let s = (self.l - 0.0894841775 * a - 1.291485548 * b).powi(3);
        [
            4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
            -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
            -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
        ]
    }

    /// The nearest colour a screen shows: the same lightness and hue with less chroma.
    pub fn in_gamut(self) -> Self {
        let fits = |c: f64| {
            let color = Self { c, ..self };
            color.linear().iter().all(|channel| (-0.0001..=1.0001).contains(channel))
        };
        if fits(self.c) {
            return self;
        }
        let resolution = 0.000001_f64;
        let steps = (self.c.max(resolution).log2() - resolution.log2()).ceil().max(1.0) as u32;
        let (mut low, mut high) = (0.0, self.c);
        for _ in 0..steps {
            let mid = (low + high) / 2.0;
            if fits(mid) { low = mid } else { high = mid }
        }
        Self { c: low, ..self }
    }

    /// The 8-bit colour, without its transparency.
    pub fn rgb(self) -> Rgb {
        Rgb(self.in_gamut().linear().map(from_linear)).rounded()
    }

    /// [`rgb`](Self::rgb) with its transparency resolved over `background`.
    pub fn over(self, background: Rgb) -> Rgb {
        background.mix(self.rgb(), self.alpha)
    }

    pub fn hex(self) -> String {
        let opaque = self.rgb().hex();
        if self.alpha >= 1.0 {
            return opaque;
        }
        format!("{opaque}{:02x}", (self.alpha * 255.0).round() as u8)
    }

    pub fn paint(self) -> rune::Color {
        let [r, g, b] = self.rgb().0.map(|channel| channel as u8);
        rune::Color::srgb_u8(r, g, b).alpha(self.alpha as f32)
    }

    /// Moves only the lightness, until this has `minimum` contrast with every surface.
    pub fn solve(self, against: &[Rgb], minimum: f64, lighter: bool) -> Self {
        let passes = |l: f64| {
            let color = Self { l, ..self }.rgb();
            against.iter().all(|surface| color.contrast(*surface) >= minimum)
        };
        if passes(self.l) {
            return self;
        }
        let (mut low, mut high) = if lighter { (self.l, 1.0) } else { (0.0, self.l) };
        for _ in 0..18 {
            let mid = (low + high) / 2.0;
            if passes(mid) == lighter { high = mid } else { low = mid }
        }
        Self { l: if lighter { high } else { low }, ..self }
    }

    /// This colour, lightened or darkened along its hue only when it is too dim on `surface`.
    pub fn readable_on(self, surface: Rgb, minimum: f64) -> Self {
        if self.rgb().contrast(surface) >= minimum {
            return self;
        }
        // The 8-bit colour is what was measured; the exact one can round to just under the target.
        self.solve(&[surface], minimum, surface.is_dark()).rgb().oklch()
    }
}

fn srgb(color: DynamicColor) -> [f32; 4] {
    color.to_alpha_color::<color::Srgb>().components
}

fn number(value: f64, precision: usize) -> String {
    let small = value.abs() < 10f64.powi(-(precision as i32)) / 2.0;
    let text = format!("{:.precision$}", if small { 0.0 } else { value });
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl fmt::Display for Oklch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let hue = if self.c < 0.0000005 { 0.0 } else { self.h.rem_euclid(360.0) };
        write!(f, "oklch({} {} {}", number(self.l, 6), number(self.c, 6), number(hue, 3))?;
        if self.alpha < 1.0 {
            write!(f, " / {}", number(self.alpha, 4))?;
        }
        f.write_str(")")
    }
}

impl Serialize for Oklch {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}
