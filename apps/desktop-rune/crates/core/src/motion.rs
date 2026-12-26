//! The app's motion vocabulary. Every movement answers something that happened; nothing loops, so
//! an idle window draws no frames. Rune swaps travel for a fade under Reduce Motion.

use rune::{Spring, SpringPair, Transition, Vec2};

/// Buttons, switches and selection indicators.
pub const CONTROL: Spring = Spring::new(0.24, 0.12);
/// The sidebar's rows and the highlight that follows the open one. Quick, because they move while
/// the person is reading or about to press them.
pub const ROWS: Spring = Spring::new(0.18, 0.0);
/// Rows and panes making room for each other.
pub const LAYOUT: Spring = Spring::new(0.34, 0.06);
/// Menus, popovers, dialogs and toasts: a little life going in, none going out.
pub const OVERLAY: SpringPair = SpringPair::new(Spring::new(0.28, 0.22), Spring::new(0.16, 0.0));
/// Side panels, drawers and pages.
pub const PANEL: SpringPair = SpringPair::new(Spring::new(0.32, 0.08), Spring::new(0.22, 0.0));
/// Delay between neighbours when a short list arrives together.
pub const STAGGER: f32 = 0.018;
/// Later rows share the last delay, so a long list never feels slow.
pub const STAGGER_LIMIT: usize = 8;

pub fn stagger(index: usize) -> f32 {
    index.min(STAGGER_LIMIT) as f32 * STAGGER
}

/// Grows out of the control that opened it. `anchor` is the origin, from 0 to 1 on each axis.
pub fn popup(anchor_x: f32, anchor_y: f32) -> Transition {
    Transition::opacity()
        .combined(Transition::scale_anchor(0.92, Vec2::new(anchor_x, anchor_y)))
        .springs(OVERLAY)
}

/// A new message, tool row or card settling into the timeline.
pub fn rise() -> Transition {
    Transition::asymmetric(
        Transition::opacity().combined(Transition::offset(0.0, 10.0)),
        Transition::opacity(),
    )
    .springs(PANEL)
}

/// A panel sliding in from the right edge.
pub fn panel() -> Transition {
    Transition::opacity().combined(Transition::offset(24.0, 0.0)).springs(PANEL)
}

/// A card floating over the page: it drops in from above and leaves downwards.
pub fn drop() -> Transition {
    Transition::asymmetric(
        Transition::opacity().combined(Transition::offset(0.0, -16.0)),
        Transition::opacity().combined(Transition::offset(0.0, 16.0)),
    )
    .springs(PANEL)
}

/// One label or icon replacing another in place.
pub fn swap() -> Transition {
    Transition::opacity()
        .combined(Transition::scale(0.8))
        .springs(SpringPair::new(CONTROL, CONTROL))
}
