//! Turns a theme into what the app draws with: [`Colors`] and the kit. Text that a theme makes too
//! faint is moved along its own hue until it can be read, so every theme works on every surface.

use rune::{Color, Shadow};
use rune_kit::{Kit, PaletteFocus, PaletteSeed, StateColors};
use t3_core::motion;
use t3_core::theme::Colors;

use crate::color::{Oklch, Rgb, WHITE};
use crate::roles::{Palette, Role};
use crate::theme::{Appearance, MIDNIGHT, Theme};

const READABLE: f64 = 4.5;
/// Placeholders and timestamps, on the least favourable surface.
const FAINT: f64 = 4.0;

/// Interface settings that change colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tuning {
    /// Percent, from 50 to 200.
    pub contrast: u32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self { contrast: 100 }
    }
}

/// Fills behind error, warning, success and information text.
#[derive(Clone, Copy, Debug)]
pub struct States {
    pub error: Color,
    pub warning: Color,
    pub success: Color,
    pub update: Color,
}

pub struct Paint {
    pub appearance: Appearance,
    pub colors: Colors,
    pub states: States,
}

/// The theme's colours for `appearance`, or `None` when the theme has none for it.
pub fn paint(theme: &Theme, appearance: Appearance, tuning: Tuning) -> Option<Paint> {
    let palette = theme.colors_for(appearance)?;
    let mut paint = Paint {
        appearance,
        colors: if theme.id == MIDNIGHT {
            t3_core::theme::colors()
        } else {
            colors(palette, appearance)
        },
        states: states(palette, appearance),
    };
    adjust_contrast(&mut paint, tuning.contrast);
    Some(paint)
}

fn states(p: &Palette, appearance: Appearance) -> States {
    let canvas = p[Role::Canvas].rgb();
    let over = |role: Role| solid(p[role].over(canvas));
    let success = match appearance {
        Appearance::Dark => Rgb([74.0, 222.0, 128.0]),
        Appearance::Light => Rgb([0.0, 122.0, 85.0]),
    };
    States {
        error: over(Role::ErrorSurface),
        warning: over(Role::WarningSurface),
        success: solid(canvas.mix(success, 0.08)),
        update: over(Role::UpdateSurface),
    }
}

fn solid(color: Rgb) -> Color {
    let [r, g, b] = color.rounded().0.map(|channel| channel as u8);
    Color::srgb_u8(r, g, b)
}

fn colors(p: &Palette, appearance: Appearance) -> Colors {
    let canvas = p[Role::Canvas].rgb();
    let on_canvas = |role: Role| p[role].over(canvas);
    let surface = on_canvas(Role::Surface);
    let raised = on_canvas(Role::SurfaceRaised);
    // Cards here have no outline, so one the colour of the page takes a little ink.
    let shown = |card: Rgb, ink: f64| {
        let gap = card.0.iter().zip(canvas.0).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        if gap < 6.0 { canvas.mix(p[Role::Text].rgb(), ink) } else { card }
    };
    let (panel, raised) = (shown(surface, 0.03), shown(raised, 0.05));
    let overlay = on_canvas(Role::SurfaceOverlay);
    let highlight = p[Role::AccentSurface].over(overlay);
    let row_hover = p[Role::SidebarRowHover].over(p[Role::Sidebar].over(canvas));
    let row_selected = p[Role::SidebarRowSelected].over(p[Role::Sidebar].over(canvas));
    let message = on_canvas(Role::MessageSurface);
    let code = on_canvas(Role::CodeBackground);
    let everywhere = [
        canvas,
        surface,
        panel,
        raised,
        overlay,
        highlight,
        row_hover,
        row_selected,
        message,
        code,
    ];
    let lighter = appearance.is_dark();
    let legible = |color: Oklch, minimum: f64, on: &[Rgb]| {
        solid(Oklch { alpha: 1.0, ..color }.solve(on, minimum, lighter).rgb())
    };
    let text = |role: Role| legible(p[role], READABLE, &everywhere);
    let cards = [canvas, surface, panel, raised, overlay, row_selected];
    let signal = |role: Role| legible(p[role], READABLE, &cards);
    let status = |light: [f64; 3], dark: [f64; 3]| {
        let hue = Rgb(if appearance.is_dark() { dark } else { light }).oklch();
        legible(hue, READABLE, &cards)
    };

    // Everything drawn on the accent is white, so the accent makes room for it.
    let accent = p[Role::MessageAction].solve(&[WHITE], READABLE, false);
    let link_target = Oklch { alpha: 1.0, ..p[Role::MessageAction] };
    let link = link_target.solve(&[canvas, surface, message, overlay], READABLE, lighter).rgb();
    let ink = p[Role::Text].rgb();
    let ground = p[Role::TerminalBackground].over(canvas);
    Colors {
        canvas: solid(canvas),
        surface: solid(panel),
        raised: solid(raised),
        overlay: solid(overlay),
        overlay_border: solid(p[Role::Border].over(overlay)),
        row_highlight: solid(highlight),
        row_hover: solid(row_hover),
        row_selected: solid(row_selected),
        row_selected_border: solid(p[Role::SidebarBorder].over(row_selected)),
        hairline: solid(on_canvas(Role::Border)),
        border: solid(on_canvas(Role::Input)),
        text: text(Role::Text),
        text_strong: text(Role::Text),
        text_prose: text(Role::Text),
        text_muted: text(Role::MutedForeground),
        text_faint: legible(p[Role::Placeholder], FAINT, &everywhere),
        accent: solid(accent.rgb()),
        focus: legible(p[Role::Focus], 3.0, &[canvas, surface, overlay]),
        link: solid(link),
        link_hover: solid(link.mix(ink, 0.35)),
        inline_code: legible(p[Role::CodeForeground], READABLE, &[code, canvas, message]),
        code_background: solid(code),
        code_border: solid(p[Role::Border].over(code)),
        message: solid(message),
        composer: solid(surface),
        composer_border: solid(p[Role::Input].over(surface)),
        attention: signal(Role::Warning),
        error: signal(Role::Error),
        success: status([0.0, 122.0, 85.0], [0.0, 212.0, 146.0]),
        added: status([0.0, 153.0, 102.0], [0.0, 188.0, 125.0]),
        removed: status([231.0, 0.0, 11.0], [251.0, 44.0, 54.0]),
        selection: solid(selection(canvas, link, ink)),
        terminal: solid(ground),
        terminal_cursor: solid(p[Role::TerminalCursor].over(ground)),
        terminal_selection: solid(p[Role::TerminalSelection].over(ground)),
    }
}

/// The accent behind selected text, as strong as the text on it allows.
fn selection(canvas: Rgb, accent: Rgb, text: Rgb) -> Rgb {
    let strengths = [0.45, 0.35, 0.25, 0.18];
    let fits = |amount: &f64| canvas.mix(accent, *amount).contrast(text) >= READABLE;
    canvas.mix(accent, strengths.into_iter().find(fits).unwrap_or(0.12))
}

fn mix(from: Color, to: Color, amount: f32) -> Color {
    let (a, b) = (from.to_oklab(), to.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * amount))
}

/// Below 100% ink fades into the background; above it, ink moves to black or white and edges follow
/// a quarter as far.
fn adjust_contrast(paint: &mut Paint, percent: u32) {
    if percent == 100 {
        return;
    }
    let base = percent.min(100) as f32 / 100.0;
    let boost = percent.saturating_sub(100) as f32 / 100.0;
    let extreme = if paint.appearance.is_dark() { Color::WHITE } else { Color::BLACK };
    let c = &mut paint.colors;
    let (canvas, foreground) = (c.canvas, c.text);
    let ink = |color: Color| mix(mix(canvas, color, base), extreme, boost);
    let edge = |color: Color| mix(mix(canvas, color, base), foreground, boost / 4.0);
    for text in [
        &mut c.text,
        &mut c.text_strong,
        &mut c.text_prose,
        &mut c.text_muted,
        &mut c.text_faint,
        &mut c.link,
        &mut c.link_hover,
        &mut c.inline_code,
        &mut c.attention,
        &mut c.error,
        &mut c.success,
        &mut c.added,
        &mut c.removed,
    ] {
        *text = ink(*text);
    }
    for line in [
        &mut c.hairline,
        &mut c.border,
        &mut c.overlay_border,
        &mut c.row_selected_border,
        &mut c.code_border,
        &mut c.composer_border,
        &mut c.row_highlight,
        &mut c.row_hover,
        &mut c.row_selected,
        &mut c.focus,
    ] {
        *line = edge(*line);
    }
}

/// `tuned` recoloured. Sizes, type, icons and motion are the ones already set on it.
pub fn kit(tuned: &Kit, paint: &Paint) -> Kit {
    let (c, states) = (&paint.colors, &paint.states);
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
    // See-through, so it is as quiet on the canvas as on a popup.
    p.hover = c.text.alpha(0.07);
    p.scrim = Color::BLACK.alpha(if paint.appearance.is_dark() { 0.6 } else { 0.32 });
    if !paint.appearance.is_dark() {
        p.knob = Color::WHITE;
        p.knob_on = Color::WHITE;
    }
    let state = |fg: Color, bg: Color| StateColors { bg, fg, border: fg.alpha(0.34), icon: fg };
    p.danger = state(c.error, states.error);
    p.warning = state(c.attention, states.warning);
    p.success = state(c.success, states.success);
    p.info = state(c.link, states.update);
    kit.roles = tuned.roles.clone();
    kit.roles.link = Some(c.link);
    kit.roles.code = Some(c.inline_code);
    kit.roles.added = Some(c.added);
    kit.roles.removed = Some(c.removed);
    kit.roles.error = Some(c.error);

    kit.ty = tuned.ty;
    kit.radius = tuned.radius;
    kit.glyph = tuned.glyph.clone();
    kit.popover_escape = tuned.popover_escape;
    kit.metrics = tuned.metrics.clone();
    kit.motion = tuned.motion.clone();
    kit.motion.control = motion::CONTROL;
    kit.motion.overlay = motion::OVERLAY.enter;
    kit.motion.disclosure = motion::LAYOUT;

    let shadow = Shadow { y: 8.0, blur: 24.0, color: c.shade(), ..Shadow::default() };
    let ring = Shadow { spread: 1.0, color: c.overlay_border, ..Shadow::default() };
    kit.elevation.md = vec![shadow];
    kit.elevation.overlay = vec![shadow];
    kit.elevation.floating = vec![ring, shadow];
    kit.elevation.button_neutral = Vec::new();
    kit.elevation.elements = Vec::new();
    kit.elevation = kit.elevation.clone().with_input(vec![Shadow { inset: true, ..ring }]);

    let m = &mut kit.metrics;
    if let Some(checkbox) = &mut m.checkbox {
        checkbox.fill = c.accent;
        checkbox.border = c.accent;
        checkbox.unchecked_fill = Some(c.raised);
        checkbox.unchecked_border = Some(c.overlay_border);
    }
    if let Some(radio) = &mut m.radio_look {
        radio.unchecked_fill = Some(c.raised);
        radio.unchecked_border = Some(c.text_faint);
        radio.checked_fill = Some(c.accent);
        radio.checked_border = Some(c.accent);
    }
    if let Some(segmented) = &mut m.segmented_look {
        segmented.track_fill = c.raised;
        segmented.indicator_fill = c.accent;
        segmented.hover_fill = c.row_highlight;
        segmented.active_ink = Color::WHITE;
        segmented.inactive_ink = c.text_muted;
    }
    if let Some(keybind) = &mut m.keybind {
        keybind.border_color = c.text.alpha(0.1);
        keybind.text_color = Some(c.text_muted);
    }
    if let Some(popover) = &mut m.popover {
        popover.border_color = Some(c.overlay_border);
    }
    if let Some(menu) = &mut m.menu {
        menu.fill = Some(c.overlay);
        menu.check_color = Some(c.text);
    }
    kit
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{built_in, stock_theme};

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_every_shipped_theme() {
        let mut faults = Vec::new();
        for theme in built_in().iter().chain([stock_theme()]) {
            for appearance in Appearance::BOTH {
                let Some(paint) = paint(theme, appearance, Tuning::default()) else {
                    continue;
                };
                let c = paint.colors;
                let mut check = |what: &str, ink: Color, on: Color, minimum: f32| {
                    let ratio = contrast(ink, on);
                    if ratio < minimum - 0.05 {
                        faults.push(format!("{} {appearance:?} {what} {ratio:.2}", theme.id));
                    }
                };
                for (name, on) in [
                    ("canvas", c.canvas),
                    ("surface", c.surface),
                    ("raised", c.raised),
                    ("overlay", c.overlay),
                    ("highlight", c.row_highlight),
                    ("hover", c.row_hover),
                    ("selected", c.row_selected),
                    ("message", c.message),
                    ("composer", c.composer),
                    ("code", c.code_background),
                ] {
                    check(&format!("text on {name}"), c.text, on, 6.4);
                    check(&format!("prose on {name}"), c.text_prose, on, 6.4);
                    check(&format!("muted on {name}"), c.text_muted, on, 4.5);
                    check(&format!("faint on {name}"), c.text_faint, on, 3.9);
                }
                check("text on selection", c.text, c.selection, 4.5);
                // Midnight's own accent, #4c6ef5, sits just under 4.5.
                check("white on accent", Color::WHITE, c.accent, 4.35);
                check("link", c.link, c.canvas, 4.5);
                check("link on message", c.link, c.message, 4.5);
                check("code", c.inline_code, c.code_background, 4.5);
                check("focus", c.focus, c.canvas, 3.0);
                for (name, ink) in
                    [("error", c.error), ("attention", c.attention), ("success", c.success)]
                {
                    check(name, ink, c.canvas, 4.5);
                    check(name, ink, c.surface, 4.5);
                }
                check("error state", c.error, paint.states.error, 4.0);
                check("warning state", c.attention, paint.states.warning, 4.0);
                check("success state", c.success, paint.states.success, 4.0);
                check("update state", c.link, paint.states.update, 4.0);
            }
        }
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    #[test]
    fn midnight_is_the_core_theme() {
        let midnight = &built_in()[0];
        let paint = paint(midnight, Appearance::Dark, Tuning::default()).unwrap();
        let ours = kit(&Kit::neutral(true), &paint).c;
        let core = t3_core::theme::midnight().c;
        let states = |p: &rune_kit::Palette| [p.danger.bg, p.warning.bg, p.success.bg, p.info.bg];
        assert_eq!(ours.layer_02, core.layer_02);
        assert_eq!(ours.scrim, core.scrim);
        for (ours, core) in states(&ours).into_iter().zip(states(&core)) {
            assert!(contrast(ours, core) < 1.03, "{ours:?} is not {core:?}");
        }
    }
}
