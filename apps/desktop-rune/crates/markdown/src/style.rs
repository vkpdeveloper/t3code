//! The renderer's look, from the app's colours and the web app's `chat-markdown` rules.

use rune::{Color, TextStyle};
use rune_kit::MarkdownStyle;
use t3_core::App;
use t3_core::theme::Colors;
use t3_settings_appearance::library::syntax_theme;

pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).lh(23.0);
pub const NOTE: TextStyle = TextStyle::new(12.0, 400.0).lh(19.0);
/// The widest a line of prose gets.
const PROSE: f32 = 840.0;
pub const GAP: f32 = 12.0;
pub const HEADING_ROOM: f32 = 24.0;
pub const CODE_FONT: TextStyle = TextStyle::new(12.0, 400.0).lh(19.0).mono();
/// Beside the code on both sides.
pub const CODE_PAD: f32 = 14.0;
pub const RADIUS: f32 = 12.0;

/// Behind code. A theme's own code colour is often its canvas over again, and a block without a
/// frame needs a small step from it.
pub fn code_fill(c: &Colors) -> Color {
    let (ground, ink) = (c.code_background.premul_srgb(1.0), c.text.premul_srgb(1.0));
    let [r, g, b] =
        [0, 1, 2].map(|at| ((ground[at] + (ink[at] - ground[at]) * 0.04) * 255.0).round() as u8);
    Color::srgb_u8(r, g, b)
}

pub fn style(app: &App, body: TextStyle, ink: Color) -> MarkdownStyle {
    let c = &app.colors;
    let clear = Color::TRANSPARENT;
    let heading = |size: f32| TextStyle::new(size, 600.0).lh((size * 1.3).round());
    let mut style = MarkdownStyle::from_kit(&app.kit)
        .text(ink)
        .muted(c.text_muted)
        .link(c.link)
        .link_hover(c.link_hover)
        .link_underline(clear)
        .body_font(body)
        .prose_width(PROSE)
        .paragraph_margin(0.0, GAP)
        .image_margin(0.0, GAP)
        .strong_weight(700.0)
        .strong_color(c.text_strong)
        .heading_color(c.text_strong)
        .heading_level_color(6, c.text_muted)
        .inline_code_bg(clear)
        .inline_code_text(c.inline_code)
        .inline_code_font(0.92, 400.0)
        .inline_code_pad(0.0)
        .shortcut_keycaps(false)
        // The frame paints it already; the renderer picks readable ink from it.
        .code_block(code_fill(c), clear)
        .code_block_radius(0.0)
        .code_block_padding(CODE_PAD, 6.0)
        .code_block_font(CODE_FONT)
        .code_margin(0.0, GAP)
        .syntax_theme(syntax_theme(app))
        .quote(c.text.alpha(0.35), 2.0, 13.0, ink)
        .quote_margin(0.0, GAP)
        .rule(c.hairline)
        .rule_margin(16.0, 16.0)
        .list(22.0, 6.0)
        .list_margin(0.0, GAP)
        .table(c.border.alpha(0.6), clear)
        .table_outline(None)
        .table_rules(c.border.alpha(0.6))
        .table_column_rules(None)
        .table_header_rule(c.border.alpha(0.6))
        .table_header_text(c.text_strong)
        .table_header_weight(600.0)
        .table_font(TextStyle::new(13.0, 400.0).lh(20.0))
        .table_cell_padding(12.0, 7.0)
        .table_header_pad(12.0, 8.0)
        .table_flush_left(true)
        .table_full_width(true)
        .table_radius(0.0)
        .table_margin(0.0, GAP)
        .table_fade(24.0)
        .diff(c.added.alpha(0.2), c.removed.alpha(0.2))
        .selection(c.selection)
        .diagram_min_scale(0.45)
        .diagram_surface(clear, clear, c.raised)
        .diagram(c.raised, c.border, c.text_muted);
    for (level, size) in (1..).zip([20.0, 17.0, 15.0, 14.0, 14.0, 14.0]) {
        style = style.heading_font(level, heading(size)).heading_margin(level, HEADING_ROOM, 8.0);
    }
    style
}
