//! Tunes the kit so its controls match the app's sizes and colours, and draws what sits above the
//! whole window.

use rune::{Color, Cx, El, Shadow, col};
use rune_kit::{
    BadgeMetrics, CheckboxColors, FieldMetrics, FocusRingMetrics, KeybindMetrics,
    MenuCheckPlacement, MenuMetrics, PopoverMetrics, PopupRowMetrics, ProgressMetrics, RadioLook,
    SegmentedLook, SegmentedMetrics, SelectMetrics, SwitchLook, TextAreaMetrics,
};
use t3_core::App;
use t3_core::theme::Colors;

use crate::icons::Icon;
use crate::state::Ui;
use crate::{dialog, font, toast};

/// One quiet shadow. Depth otherwise comes from the border and the lighter fill.
pub(crate) fn popup_shadow(c: &Colors) -> Shadow {
    Shadow { y: 12.0, blur: 36.0, color: c.shade(), ..Shadow::default() }
}

pub(crate) fn apply(app: &mut App) {
    let c = app.colors;
    let kit = &mut app.kit;
    kit.popover_escape = true;
    kit.radius.xs = 4.0;
    kit.radius.sm = 4.0;
    kit.radius.md = 6.0;
    kit.radius.lg = 10.0;
    kit.radius.xl = 12.0;
    kit.ty.ui = font::BODY;
    kit.ty.ui_medium = font::BODY_MEDIUM;
    kit.ty.ui_compact = font::BODY;
    kit.ty.small = font::SMALL;
    kit.ty.small_medium = font::SMALL_MEDIUM;
    kit.ty.mono = font::MONO;
    // See-through, so it is as quiet on a black field as on a lighter popup.
    kit.c.hover = c.hover();
    kit.elevation.md = vec![popup_shadow(&c)];
    kit.elevation.overlay = vec![popup_shadow(&c)];
    // Menus and select lists take their edge from this ring, as a select's list has no border.
    let ring = Shadow { spread: 1.0, color: c.overlay_border, ..Shadow::default() };
    kit.elevation.floating = vec![ring, popup_shadow(&c)];
    kit.elevation.button_neutral = Vec::new();
    kit.elevation.elements = Vec::new();
    let edge = Shadow { spread: 1.0, color: c.overlay_border, inset: true, ..Shadow::default() };
    kit.elevation = kit.elevation.clone().with_input(vec![edge]);

    let glyph = &mut kit.glyph;
    glyph.check = Icon::Check.glyph();
    glyph.check_small = Icon::Check.glyph();
    glyph.chevron_down = Icon::ChevronDown.glyph();
    glyph.chevron_up = Icon::ChevronUp.glyph();
    glyph.caret_right = Icon::ChevronRight.glyph();
    glyph.close = Icon::X.glyph();
    glyph.clear = Icon::X.glyph();
    glyph.copy = Icon::Copy.glyph();
    glyph.search = Icon::Search.glyph();
    glyph.eye = Icon::Eye.glyph();
    glyph.eye_off = Icon::EyeOff.glyph();
    glyph.lock = Icon::Lock.glyph();
    glyph.circle_x = Icon::CircleX.glyph();

    let field = FieldMetrics {
        height: 32.0,
        large_height: 36.0,
        padding_x: 11.0,
        radius: 8.0,
        focus_width: 1.5,
        focus_offset: -1.5,
    };
    let checkbox = CheckboxColors {
        fill: c.accent,
        border: c.accent,
        mark: Color::WHITE,
        unchecked_fill: Some(c.raised),
        unchecked_border: Some(c.overlay_border),
        size: 16.0,
        radius: 4.0,
        border_width: 1.0,
    };
    let radio = RadioLook {
        size: 16.0,
        dot_size: 6.0,
        sheen: false,
        dot_depth: false,
        border_width: 1.0,
        unchecked_fill: Some(c.raised),
        unchecked_border: Some(c.text_faint),
        checked_fill: Some(c.accent),
        checked_border: Some(c.accent),
        dot_fill: Some(Color::WHITE),
    };
    let segmented = SegmentedLook {
        track_fill: c.raised,
        track_border_width: 0.0,
        track_border_color: Color::TRANSPARENT,
        indicator_fill: c.accent,
        indicator_border_width: 0.0,
        indicator_border_color: Color::TRANSPARENT,
        indicator_elevated: false,
        hover_fill: c.row_highlight,
        active_ink: Color::WHITE,
        inactive_ink: c.text_muted,
        flat: true,
    };
    // Off, the track is too close to a dark page to be seen by its fill alone.
    let switch = SwitchLook {
        track_border: 1.0,
        track_border_off: c.text.alpha(0.28),
        track_border_on: Color::TRANSPARENT,
        ..SwitchLook::flat(kit)
    };
    let menu = MenuMetrics {
        padding: 4.0,
        border_width: 0.0,
        fill: Some(c.overlay),
        check_placement: MenuCheckPlacement::Leading,
        check_color: Some(c.text),
        ..MenuMetrics::kit(kit)
    };
    let popover = PopoverMetrics {
        border_width: 1.0,
        border_color: Some(c.overlay_border),
        ..PopoverMetrics::kit(kit)
    };
    let metrics = &mut kit.metrics;
    metrics.field = Some(field);
    metrics.text_area = Some(TextAreaMetrics { style: font::BODY, padding: 8.0 });
    metrics.focus_ring = Some(FocusRingMetrics { width: 1.5, offset: -1.5 });
    metrics.checkbox = Some(checkbox);
    metrics.radio_look = Some(radio);
    metrics.segmented =
        Some(SegmentedMetrics { height: 28.0, padding_x: 10.0, radius: 8.0, inset: 2.0, gap: 2.0 });
    metrics.segmented_look = Some(segmented);
    metrics.switch_look = Some(switch);
    metrics.progress = Some(ProgressMetrics {
        height: 4.0,
        border_width: 0.0,
        track_radius: 2.0,
        fill_radius: 2.0,
    });
    metrics.keybind = Some(KeybindMetrics {
        height: 18.0,
        padding_x: 4.0,
        radius: 4.0,
        border_width: 1.0,
        border_color: c.text.alpha(0.1),
        label: font::TINY_MEDIUM,
        fill: None,
        text_color: Some(c.text_muted),
    });
    metrics.badge =
        Some(BadgeMetrics { height: 18.0, padding_x: 4.0, radius: 4.0, border_width: 0.0 });
    metrics.popup_row =
        Some(PopupRowMetrics { height: 28.0, radius: 6.0, selected_fill: Some(c.accent_soft()) });
    metrics.select = Some(SelectMetrics { chevron: 14.0, chevron_box: 14.0 });
    metrics.popover = Some(popover);
    metrics.menu = Some(menu);
}

fn help_look(app: &App) -> rune::HelpLook {
    let c = &app.colors;
    rune::HelpLook::system(true)
        .fill(c.overlay)
        .ink(c.text_strong)
        .ring(1.0, c.overlay_border)
        .radius(6.0)
        .padding(8.0, 4.0)
        .font(font::SMALL)
        .max_width(Some(320.0))
        .gap(6.0)
        .margin(8.0)
        .delay(0.4)
        .skip_delay(0.3)
        .on_focus(true)
        .fade(0.1, 0.08, 0.97)
        .keycaps(c.raised, c.text_muted, font::TINY_MEDIUM, false)
        .keycap_shape(16.0, 4.0, 4.0, 3.0, 8.0)
        .shadows([popup_shadow(c)])
}

/// Sets the tooltip look and draws toasts and the confirm question over every other popup.
pub(crate) fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    cx.help_look(help_look(app));
    let focused = cx.window_focused();
    if app.get::<Ui>().window_focused.replace(focused) != focused && focused {
        toast::window_returned(app);
    }
    dialog::draw_confirm(app);
    toast::draw(app, cx);
    col().absolute(0.0, 0.0).size(0.0, 0.0)
}
