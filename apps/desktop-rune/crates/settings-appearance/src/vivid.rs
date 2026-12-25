//! A whole palette from a background and an accent, and the roles that follow when one is edited.
//! Port of `createVividThemeColors` and `updateThemeColorFamily`.

use crate::color::{BLACK, Oklch, Rgb, WHITE};
use crate::roles::{Palette, Role};
use crate::theme::{Appearance, fallback};

const MUTED_CONTRAST_LIGHT: f64 = 4.705;
const MUTED_CONTRAST_DARK: f64 = 5.082;
const READABLE: f64 = 4.6;

fn muted_on(surface: Rgb, text: Rgb) -> Rgb {
    let target = if surface.is_dark() { MUTED_CONTRAST_DARK } else { MUTED_CONTRAST_LIGHT };
    surface.faded_text(text, target)
}

fn rgb(hex: u32) -> Rgb {
    Rgb([hex >> 16, hex >> 8 & 255, hex & 255].map(f64::from))
}

pub fn generate(appearance: Appearance, background: Oklch, accent: Oklch) -> Palette {
    use Role::*;
    let (canvas_rgb, accent_rgb) = (background.rgb(), accent.rgb());
    let (canvas, accent) = (canvas_rgb.oklch(), accent_rgb.oklch());
    let dark = canvas_rgb.is_dark();
    let by = |on_dark: f64, on_light: f64| if dark { on_dark } else { on_light };
    let hue = if accent.c < 0.02 { canvas.h } else { accent.h };
    let tint = (accent.c * 0.22).clamp(0.008, 0.045);
    let step = by(1.0, -1.0);
    let at = |delta: f64, chroma: f64| {
        Oklch::new((canvas.l + step * delta).clamp(0.05, 0.98), chroma, hue)
    };
    // Chroma that follows the accent up to a ceiling.
    let of = |ceiling: f64, share: f64| ceiling.min(accent.c * share);

    let base_text = Oklch::new(by(0.95, 0.2), of(0.035, 0.25), hue);
    let text = base_text.solve(&[canvas_rgb], 7.0, dark).rgb();
    let text_muted = muted_on(canvas_rgb, text);
    let on = |surface: Rgb| base_text.solve(&[surface], READABLE, dark).in_gamut();

    let action = Oklch::new(
        (accent.l + by(0.06, -0.02)).clamp(0.35, 0.85),
        (accent.c * 0.9).max(0.06),
        (hue + 50.0) % 360.0,
    );
    let action_rgb = action.rgb();
    let hover = Oklch { l: action.l + by(0.06, -0.06), ..action };

    let raised = at(0.05, tint);
    let sidebar = at(0.045, tint * 1.4);
    let secondary = at(by(0.1, 0.06), of(0.09, 0.5));
    let muted = at(by(0.06, 0.04), of(0.06, 0.35));
    let accent_surface = at(by(0.13, 0.08), of(0.11, 0.55));
    let message = at(by(0.16, 0.1), of(0.13, 0.6));
    let update = at(by(0.14, 0.09), of(0.12, 0.55));
    let search = at(0.22, of(0.12, 1.0)).rgb();
    let search_active = at(0.4, of(0.18, 1.0)).rgb();

    let mut p = fallback(appearance).clone();
    status(&mut p, canvas_rgb);
    let exact = [
        (&[Canvas, Chrome, Toolbar, TerminalBackground][..], canvas_rgb),
        (
            &[
                Text,
                ToolbarForeground,
                ToolbarControlForeground,
                CodeForeground,
                TerminalForeground,
            ],
            text,
        ),
        (&[TextMuted, SecondaryLabel, IconMuted], text_muted),
        (&[Accent, Focus, Update, TerminalCursor], accent_rgb),
        (&[AccentForeground], accent_rgb.foreground()),
        (&[MutedForeground], muted.rgb().faded_text(text, READABLE)),
        (&[Placeholder], raised.rgb().faded_text(text, READABLE)),
        (&[MessageAction], action_rgb),
        (&[MessageActionForeground], action_rgb.foreground()),
        (&[SearchMatchBackground], search),
        (&[SearchMatchForeground], search.foreground()),
        (&[SearchMatchActiveBackground], search_active),
        (&[SearchMatchActiveForeground], search_active.foreground()),
        (&[SidebarMutedForeground], muted_on(sidebar.rgb(), text)),
    ];
    for (roles, color) in exact {
        p = p.set(roles, color.oklch());
    }
    let mapped = [
        (ToolbarBorder, at(by(0.14, 0.1), of(0.08, 0.4))),
        (ToolbarControl, at(by(0.09, 0.05), tint * 1.3)),
        (ToolbarControlHover, at(by(0.14, 0.09), tint * 1.6)),
        (Surface, at(0.015, tint)),
        (SurfaceRaised, raised),
        (SurfaceOverlay, at(0.075, tint)),
        (Border, at(by(0.16, 0.12), of(0.07, 0.35))),
        (Input, at(by(0.21, 0.16), of(0.08, 0.4))),
        (Secondary, secondary),
        (SecondaryForeground, on(secondary.rgb())),
        (Muted, muted),
        (UpdateForeground, on(update.rgb())),
        (UpdateSurface, update),
        (AccentSurface, accent_surface),
        (AccentSurfaceForeground, on(accent_surface.rgb())),
        (MessageSurface, message),
        (MessageForeground, on(message.rgb())),
        (MessageActionHover, hover),
        (CodeBackground, at(0.035, tint * 0.8)),
        (Sidebar, sidebar),
        (SidebarForeground, on(sidebar.rgb())),
        (SidebarControlSurface, at(by(0.1, 0.07), tint * 1.5)),
        (SidebarRowHover, at(by(0.08, 0.06), of(0.08, 0.45))),
        (SidebarRowActive, at(by(0.12, 0.09), of(0.1, 0.55))),
        (SidebarRowSelected, at(by(0.14, 0.1), of(0.11, 0.6))),
        (SidebarBorder, at(by(0.17, 0.12), of(0.08, 0.4))),
        (TerminalSelection, at(by(0.18, 0.12), of(0.12, 0.55))),
        (TerminalScrollbar, at(by(0.22, 0.16), tint)),
        (TerminalScrollbarHover, at(by(0.3, 0.22), tint)),
    ];
    for (role, color) in mapped {
        p[role] = color.in_gamut();
    }
    p
}

/// Red and amber that read on `canvas`.
fn status(p: &mut Palette, canvas: Rgb) {
    use Role::*;
    let dark = canvas.is_dark();
    let colors = if dark {
        [(0xfb414a, 0xff6467), (0xfe9a00, 0xffb900)]
    } else {
        [(0xfb2c36, 0xc10007), (0xfe9a00, 0xbb4d00)]
    };
    let roles =
        [[Error, ErrorForeground, ErrorSurface], [Warning, WarningForeground, WarningSurface]];
    for ([color, foreground, surface], (fill, text)) in roles.into_iter().zip(colors) {
        let behind = canvas.mix(rgb(fill), if dark { 0.16 } else { 0.08 });
        p[color] = rgb(fill).oklch();
        p[foreground] = rgb(text).oklch().solve(&[behind], READABLE, dark).in_gamut();
        p[surface] = behind.oklch();
    }
}

/// Sets one role in the advanced editor along with the roles that belong to it.
pub fn edit(p: &Palette, role: Role, color: Oklch) -> Palette {
    use Role::*;
    let canvas = p[Canvas].rgb();
    let accent = p[Accent].rgb();
    let selected = color.rgb();
    let shown = color.over(canvas);
    let dark = canvas.is_dark();
    let foreground = shown.foreground().oklch();
    let opaque = Oklch { alpha: 1.0, ..color };
    let tone_on = |surface: Rgb| opaque.solve(&[surface], READABLE, surface.is_dark()).in_gamut();
    let mut next = p.clone();
    next[role] = color;
    let status = |next: Palette, text: Role, surface: Role| {
        let behind = canvas.mix(shown, if dark { 0.16 } else { 0.08 });
        next.set(&[text], tone_on(behind)).set(&[surface], behind.oklch())
    };
    match role {
        Canvas => next.set(&[Chrome, Toolbar], color),
        Text => next.set(&[ToolbarForeground, ToolbarControlForeground], color),
        MutedForeground => next.set(
            &[TextMuted, Placeholder, SecondaryLabel, IconMuted, SidebarMutedForeground],
            color,
        ),
        Border => next.set(&[ToolbarBorder, SidebarBorder], color),
        Secondary => {
            next.set(&[Muted, ToolbarControl], color).set(&[SecondaryForeground], foreground)
        }
        AccentSurface => {
            next.set(&[ToolbarControlHover], color).set(&[AccentSurfaceForeground], foreground)
        }
        Accent => {
            let update = canvas.mix(shown, if dark { 0.32 } else { 0.16 });
            next.set(&[Focus, Update, TerminalCursor], color)
                .set(&[AccentForeground], foreground)
                .set(&[UpdateForeground], tone_on(update))
                .set(&[UpdateSurface], update.oklch())
        }
        MessageAction => {
            let text = shown.foreground();
            let toward = if text.is_light_foreground() { BLACK } else { WHITE };
            let hover = Oklch { alpha: color.alpha, ..selected.mix(toward, 0.12).oklch() };
            next.set(&[MessageActionForeground], text.oklch()).set(&[MessageActionHover], hover)
        }
        MessageSurface => next.set(&[MessageForeground], foreground),
        SearchMatchBackground => next
            .set(&[SearchMatchBackground], shown.oklch())
            .set(&[SearchMatchForeground], foreground),
        SearchMatchActiveBackground => next
            .set(&[SearchMatchActiveBackground], shown.oklch())
            .set(&[SearchMatchActiveForeground], foreground),
        CodeBackground => next.set(&[CodeForeground], foreground),
        Sidebar => next.set(&[SidebarForeground], foreground),
        SidebarRowSelected => {
            let sidebar = p[Sidebar].rgb();
            let row = color.over(sidebar);
            next.set(&[SidebarRowHover], sidebar.mix(row, 0.5).oklch())
                .set(&[SidebarRowActive], sidebar.mix(row, 0.8).oklch())
        }
        TerminalBackground => {
            let (text, dark) = (shown.foreground(), shown.is_dark());
            let by = |on_dark: f64, on_light: f64| if dark { on_dark } else { on_light };
            next.set(&[TerminalForeground], text.oklch())
                .set(&[TerminalSelection], shown.mix(accent, by(0.35, 0.18)).oklch())
                .set(&[TerminalScrollbar], shown.mix(text, by(0.42, 0.22)).oklch())
                .set(&[TerminalScrollbarHover], shown.mix(text, by(0.55, 0.32)).oklch())
        }
        Error => status(next, ErrorForeground, ErrorSurface),
        Warning => status(next, WarningForeground, WarningSurface),
        _ => next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn reference() -> Value {
        serde_json::from_str(include_str!("reference.json")).unwrap()
    }

    fn color(value: &Value) -> Oklch {
        Oklch::parse(value.as_str().unwrap()).unwrap()
    }

    #[track_caller]
    fn assert_same(ours: &Palette, web: &Value, case: &str) {
        for role in Role::ALL {
            let (a, b) = (ours[*role], color(&web[role.name()]));
            let far = a.rgb().0.iter().zip(b.rgb().0).any(|(x, y)| (x - y).abs() > 1.0);
            assert!(!far && (a.alpha - b.alpha).abs() < 0.001, "{case} {}: {a} {b}", role.name());
        }
    }

    #[test]
    fn colors_read_and_print_like_the_web_app() {
        for case in reference()["hex"].as_array().unwrap() {
            let parsed = color(&case[0]);
            assert_eq!(parsed.to_string(), case[1], "{}", case[0]);
            assert_eq!(parsed.hex(), case[2], "{}", case[0]);
        }
        for case in reference()["readable"].as_array().unwrap() {
            let readable =
                color(&case[0]).readable_on(color(&case[1]).rgb(), case[2].as_f64().unwrap());
            assert_eq!(readable.hex(), case[3], "{}", case[0]);
        }
    }

    #[test]
    fn palettes_match_the_web_generator() {
        for case in reference()["vivid"].as_array().unwrap() {
            let appearance = Appearance::parse(&case[0]).unwrap();
            let ours = generate(appearance, color(&case[1]), color(&case[2]));
            assert_same(&ours, &case[3], &format!("{} {}", case[1], case[2]));
        }
    }

    #[test]
    fn an_edit_moves_the_same_roles_as_the_web_editor() {
        for case in reference()["family"].as_array().unwrap() {
            let role = Role::from_name(case[0].as_str().unwrap()).unwrap();
            let ours = edit(fallback(Appearance::Dark), role, color(&case[1]));
            assert_same(&ours, &case[2], role.name());
        }
    }
}
