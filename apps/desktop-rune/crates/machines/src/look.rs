//! Colours and shapes shared by the page and the details.

use rune::{Color, El, col, el};
use t3_core::App;
use t3_ui::{Icon, icon, motion};

use crate::health::{Level, Severity};

pub fn severity_color(app: &App, severity: Severity) -> Color {
    match severity {
        Severity::Critical => app.colors.error,
        Severity::Warning => app.colors.attention,
    }
}

/// The colour of a problem's words; `calm` where nothing is wrong.
pub fn level_color(app: &App, level: Level, calm: Color) -> Color {
    match level {
        Level::Critical => app.colors.error,
        Level::Warning => app.colors.attention,
        _ => calm,
    }
}

/// A different shape per level, so none of them depends on its colour.
pub fn level_icon(app: &App, level: Level, size: f32) -> El {
    let c = &app.colors;
    let (glyph, color) = match level {
        Level::Critical => (Icon::CircleAlert, c.error),
        Level::Warning => (Icon::TriangleAlert, c.attention),
        Level::Good => (Icon::CircleCheck, c.success),
        Level::Offline => (Icon::WifiOff, c.text_muted),
        Level::Connecting => (Icon::Clock, c.text_muted),
        Level::Unknown => (Icon::Minus, c.text_muted),
    };
    icon(glyph, size).color(color)
}

/// A thin bar filled to `percent`. It moves to a new reading.
pub fn bar(app: &App, percent: f32, severity: Option<Severity>) -> El {
    let c = &app.colors;
    let color = severity.map_or(c.text_muted, |severity| severity_color(app, severity));
    let fill = el()
        .key("fill")
        .absolute(0.0, 0.0)
        .h(3.0)
        .radius(1.5)
        .fill(color)
        .w_frac(percent.clamp(0.0, 100.0) / 100.0)
        .animate_layout();
    col().w_full().h(3.0).radius(1.5).fill(c.text_muted.alpha(0.2)).a11y_hidden().child(fill)
}

pub use motion::list_item;
