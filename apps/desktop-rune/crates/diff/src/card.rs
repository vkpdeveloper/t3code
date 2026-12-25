//! The card a comment sits in under its line, wherever a diff shows one.

use rune::{El, col};
use t3_core::App;

/// Wide enough for about 100 characters.
const WIDTH: f32 = 760.0;

pub fn card(app: &App) -> El {
    let c = &app.colors;
    col().w_full().max_w(WIDTH).radius(12.0).fill(c.raised).border(1.0, c.hairline)
}

/// Gives a card its room between two lines of code.
pub fn under_line(card: El) -> El {
    col().w_full().px(12.0).py(8.0).child(card)
}
