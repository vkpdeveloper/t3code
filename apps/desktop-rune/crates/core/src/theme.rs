//! Midnight: true black, with depth carried by hairlines and small steps in surface lightness.

use rune::Color;
use rune_kit::{Kit, PaletteFocus, PaletteSeed, StateColors};

use crate::motion;

/// Colors the app needs beyond the kit's own roles.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub canvas: Color,
    pub surface: Color,
    pub raised: Color,
    pub overlay: Color,
    pub overlay_border: Color,
    pub row_highlight: Color,
    pub row_hover: Color,
    pub row_selected: Color,
    pub row_selected_border: Color,
    pub hairline: Color,
    pub border: Color,
    pub text: Color,
    pub text_strong: Color,
    pub text_prose: Color,
    pub text_muted: Color,
    pub text_faint: Color,
    pub accent: Color,
    pub focus: Color,
    pub link: Color,
    pub link_hover: Color,
    pub inline_code: Color,
    pub code_background: Color,
    pub code_border: Color,
    pub message: Color,
    pub composer: Color,
    pub composer_border: Color,
    /// A thread or composer that is waiting on the person.
    pub attention: Color,
    pub error: Color,
    pub success: Color,
    pub added: Color,
    pub removed: Color,
    pub selection: Color,
    pub terminal: Color,
    pub terminal_cursor: Color,
    pub terminal_selection: Color,
}

impl Colors {
    pub fn is_dark(&self) -> bool {
        self.canvas.luminance() < self.text.luminance()
    }

    /// The shadow of whatever floats. A light page needs far less of it.
    pub fn shade(&self) -> Color {
        Color::BLACK.alpha(if self.is_dark() { 0.5 } else { 0.14 })
    }

    /// Behind the chosen row, tab or option. Its words stay in `text`.
    pub fn accent_soft(&self) -> Color {
        self.accent.alpha(if self.is_dark() { 0.22 } else { 0.14 })
    }

    /// The same under the pointer, or for something chosen that is not in focus.
    pub fn accent_faint(&self) -> Color {
        self.accent.alpha(if self.is_dark() { 0.12 } else { 0.08 })
    }

    /// Behind a row under the pointer, on any surface.
    pub fn hover(&self) -> Color {
        self.text.alpha(if self.is_dark() { 0.07 } else { 0.05 })
    }
}

fn rgb(hex: u32) -> Color {
    Color::srgb_u8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub fn colors() -> Colors {
    Colors {
        canvas: rgb(0x000000),
        surface: rgb(0x0a0a0c),
        raised: rgb(0x111113),
        overlay: rgb(0x0c0c0e),
        overlay_border: rgb(0x2a2a30),
        row_highlight: rgb(0x1c1c21),
        row_hover: rgb(0x0d0d10),
        row_selected: rgb(0x131316),
        row_selected_border: rgb(0x26262b),
        hairline: rgb(0x18181c),
        border: rgb(0x26262a),
        text: rgb(0xf4f4f5),
        text_strong: rgb(0xececf0),
        text_prose: rgb(0xd8d8dc),
        text_muted: rgb(0xa1a1aa),
        text_faint: rgb(0x7a7a83),
        accent: rgb(0x4c6ef5),
        focus: rgb(0x8aa2ff),
        link: rgb(0x8aa2ff),
        link_hover: rgb(0xb4c3ff),
        inline_code: rgb(0xa9d1f5),
        code_background: rgb(0x0b0b0d),
        code_border: rgb(0x222227),
        message: rgb(0x131316),
        composer: rgb(0x0b0b0d),
        composer_border: rgb(0x18181c),
        attention: rgb(0xfbbf24),
        error: rgb(0xf87171),
        success: rgb(0x4ade80),
        added: rgb(0x2f8f57),
        removed: rgb(0xb5494a),
        selection: rgb(0x2a3f9e),
        terminal: rgb(0x050506),
        terminal_cursor: rgb(0x8aa2ff),
        terminal_selection: rgb(0x1c2440),
    }
}

pub fn midnight() -> Kit {
    let c = colors();
    let mut kit = Kit::from_palette_focus(
        PaletteSeed { bg: c.canvas, fg: c.text, accent: c.accent },
        PaletteFocus::Custom(c.focus),
    );
    let p = &mut kit.c;
    p.layer_01 = c.surface;
    p.layer_02 = c.raised;
    p.layer_03 = c.row_highlight;
    p.layer_04 = c.border;
    p.surface_raised = c.overlay;
    p.surface_raised_base = c.overlay;
    p.text_muted = c.text_muted;
    p.text_faint = c.text_faint;
    p.text_accent = c.link;
    p.border_muted = c.hairline;
    p.border_base = c.border;
    p.scrim = Color::BLACK.alpha(0.6);
    let state =
        |fg: Color, bg: u32| StateColors { bg: rgb(bg), fg, border: fg.alpha(0.34), icon: fg };
    p.danger = state(c.error, 0x1a0b0b);
    p.warning = state(c.attention, 0x1a1405);
    p.success = state(c.success, 0x07140c);
    p.info = state(c.link, 0x0b1024);
    kit.roles.link = Some(c.link);
    kit.roles.code = Some(c.inline_code);
    kit.roles.added = Some(c.added);
    kit.roles.removed = Some(c.removed);
    kit.roles.error = Some(c.error);
    kit.motion.control = motion::CONTROL;
    kit.motion.overlay = motion::OVERLAY.enter;
    kit.motion.disclosure = motion::LAYOUT;
    kit
}
