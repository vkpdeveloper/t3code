//! How large Drift's words on the screen may be, and which side of a spot they go.

pub const LINE_HEIGHT: f32 = 1.2;
/// Small but readable; `scale` grows it from here.
const BASE: f32 = 28.0;
/// Lines wrap at this many font sizes wide, unless the text fills the screen.
const LINE_EMS: f32 = 24.0;
const LARGEST_LABEL: f32 = 96.0;

/// About how wide a character is, in font sizes, a little over so nothing that fits here is cut
/// off when it is drawn.
fn wide(char: char) -> f32 {
    match char {
        'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' => 0.32,
        ' ' | 'f' | 'r' | 't' | '(' | ')' | '-' => 0.4,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.95,
        'A'..='Z' => 0.76,
        '\0'..='\u{2e7f}' => 0.62,
        _ => 1.05,
    }
}

/// How many rows the text takes at `size` in `width`, or `None` when a word is wider.
fn rows(text: &str, size: f32, width: f32) -> Option<usize> {
    let long = |word: &str| word.chars().map(wide).sum::<f32>() * size;
    let space = wide(' ') * size;
    let mut rows = 0;
    for line in text.split('\n') {
        rows += 1;
        let mut used = 0.0;
        for word in line.split(' ') {
            let word = long(word);
            if word > width {
                return None;
            }
            if used > 0.0 && used + space + word > width {
                rows += 1;
                used = word;
            } else {
                used += if used > 0.0 { space + word } else { word };
            }
        }
    }
    Some(rows)
}

/// The largest whole font size at which the text wraps to fit.
fn fitted(text: &str, width: f32, height: f32) -> f32 {
    let fits = |size: &u32| {
        let size = *size as f32;
        rows(text, size, width).is_some_and(|rows| rows as f32 * size * LINE_HEIGHT <= height)
    };
    let largest = (height / LINE_HEIGHT).ceil() as u32;
    (8..=largest).rev().find(fits).unwrap_or(8) as f32
}

/// The font size and the longest line of text laid over a screen with this much room.
pub fn size(text: &str, scale: f32, fill: bool, [width, height]: [f32; 2]) -> (f32, f32) {
    let fitted = fitted(text, width, height);
    let size = fitted.min(if fill { fitted } else { BASE } * scale);
    (size, if fill { width } else { width.min(size * LINE_EMS) })
}

/// The font size of a label beside a spot.
pub fn label_size(scale: f32) -> f32 {
    (BASE * scale).min(LARGEST_LABEL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_grows_until_it_would_not_fit() {
        let room = [1_500.0, 900.0];
        assert_eq!(size("Lunch at noon", 1.0, false, room), (28.0, 672.0));
        assert_eq!(size("Lunch at noon", 2.0, false, room), (56.0, 1_344.0));
        let (short, line) = size("GO", 1.0, true, room);
        let (long, _) = size(&"every word of this ".repeat(20), 1.0, true, room);
        assert_eq!(line, 1_500.0);
        assert!(short > 500.0 && long < 150.0, "{short} {long}");
        // Asked for larger than the screen, it stays on it.
        assert_eq!(size("GO", 90.0, false, room).0, short);
    }
}
