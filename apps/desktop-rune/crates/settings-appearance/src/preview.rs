//! Small pictures of a theme: the window in the colour scheme tiles and the circles on its card.

use rune::{Color, El, el, row};

use crate::color::{BLACK, Rgb, WHITE};
use crate::roles::{Palette, Role};
use crate::theme::Appearance;

/// A drawing of the app's window in a theme's colours.
pub(crate) fn window(colors: &Palette) -> El {
    let c = |role: Role| colors[role].paint();
    let line = Color::srgb_u8(127, 127, 127).alpha(0.25);
    let at = |x: f32, y: f32, w: f32, h: f32, radius: f32| {
        el().absolute_frac(x, y).w_frac(w).h_frac(h).radius(radius)
    };
    let menu_row = |place: usize| {
        let dot = match place {
            0 => Color::srgb_u8(0x34, 0xd3, 0x99),
            1 => c(Role::MessageAction),
            _ => Color::srgb_u8(0xfb, 0xbf, 0x24),
        };
        row()
            .absolute_frac(0.11, 0.1 + place as f32 * 0.3)
            .w_frac(0.78)
            .h_frac(0.2)
            .gap(4.0)
            .items_center()
            .child(el().size(4.0, 4.0).radius(2.0).fill(dot.alpha(0.55)))
            .child(el().w_frac(0.52).h_frac(0.3).radius(2.0).fill(line))
    };
    let composer = row()
        .absolute_frac(0.26, 0.77)
        .w_frac(0.68)
        .h_frac(0.15)
        .px(4.0)
        .items_center()
        .justify_between()
        .radius(6.0)
        .fill(c(Role::Surface))
        .border(1.0, line)
        .child(el().w_frac(0.34).h_frac(0.26).radius(3.0).fill(line.alpha(0.7)))
        .child(el().size(12.0, 12.0).radius(6.0).fill(c(Role::MessageAction)));
    let menu = at(0.75, 0.08, 0.2, 0.46, 8.0)
        .fill(c(Role::Surface))
        .border(1.0, line)
        .shadow(2.0, 5.0, Color::BLACK.alpha(0.14))
        .children((0..3).map(menu_row));
    el().w_full()
        .h_full()
        .fill(c(Role::Canvas))
        .child(
            at(0.0, 0.0, 0.22, 1.0, 0.0)
                .fill(c(Role::Sidebar))
                .border_sides([0.0, 1.0, 0.0, 0.0], line),
        )
        .child(at(0.03, 0.08, 0.16, 0.08, 6.0).fill(c(Role::Surface)).border(1.0, line))
        .child(at(0.03, 0.22, 0.16, 0.07, 6.0).fill(c(Role::AccentSurface)))
        .child(at(0.03, 0.32, 0.16, 0.07, 6.0).fill(c(Role::MessageSurface).alpha(0.7)))
        .child(at(0.03, 0.42, 0.16, 0.07, 6.0).fill(c(Role::MessageSurface).alpha(0.5)))
        .child(at(0.48, 0.11, 0.24, 0.09, 8.0).fill(c(Role::MessageSurface)))
        .child(at(0.27, 0.28, 0.34, 0.05, 2.0).fill(line))
        .child(at(0.27, 0.38, 0.26, 0.05, 2.0).fill(line))
        .child(composer)
        .child(menu)
}

/// The light window on the left half and the dark one on the right.
pub(crate) fn split_window(light: &Palette, dark: &Palette) -> El {
    let half = |colors: &Palette, right: bool| {
        let (left, edge) = if right { (None, Some(0.0)) } else { (Some(0.0), None) };
        let window = el().pin(left, Some(0.0), edge, Some(0.0)).w_frac(2.0).child(window(colors));
        el().grow(1.0).w(0.0).h_full().clip_rounded(0.0).child(window)
    };
    row().w_full().h_full().gap(2.0).child(half(light, false)).child(half(dark, true))
}

/// A theme's colours in one circle: its canvas, lit by its accent and its action colour.
pub(crate) fn circle(colors: &Palette, appearance: Appearance, size: f32) -> El {
    let dark = appearance.is_dark();
    let toward = if dark { Rgb([9.0, 9.0, 11.0]) } else { WHITE };
    let base = colors[Role::Canvas].paint().mix(toward.oklch().paint(), 0.2);
    let (accent, action) = (colors[Role::Accent].paint(), colors[Role::MessageAction].paint());
    let (accent_at, action_at, middle) =
        if dark { ([0.28, 0.78], [0.82, 0.18], 0.62) } else { ([0.72, 0.22], [0.18, 0.82], 0.72) };
    let edge =
        if dark { WHITE.oklch().paint().alpha(0.14) } else { BLACK.oklch().paint().alpha(0.1) };
    let light = [(0.0, accent), (0.48, accent.alpha(middle)), (1.0, accent.alpha(0.0))];
    let glow = [(0.0, action.alpha(0.45)), (1.0, action.alpha(0.0))];
    let layer = || el().absolute(0.0, 0.0).size(size, size).radius(size / 2.0);
    el().size(size, size)
        .radius(size / 2.0)
        .fill(base)
        .child(layer().radial_gradient(action_at, size * 0.75, glow))
        .child(layer().radial_gradient(accent_at, size * 0.78, light))
        .child(layer().border(1.0, edge))
        .a11y_hidden()
}
