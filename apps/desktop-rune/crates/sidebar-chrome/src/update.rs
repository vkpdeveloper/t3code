//! The button for updating the app itself. `desktop` knows about updates and puts an
//! [`AppUpdate`] in the app; without one there is no button.

use rune::El;
use t3_core::{App, Command};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UpdateStage {
    /// Up to date. A press looks for one.
    Idle,
    Checking,
    Available,
    /// From 0 to 1.
    Downloading(f32),
    /// Downloaded. A press installs it.
    Ready,
}

/// `app.insert(AppUpdate { .. })` once in `register`, then change it with `get_mut`.
pub struct AppUpdate {
    pub stage: UpdateStage,
    /// What a press does, or how far it is: "Download version 1.4".
    pub tooltip: String,
    pub press: Command,
    /// A title and text shown above the footer until fixed, such as an Intel build on an Apple
    /// chip.
    pub warning: Option<(String, String)>,
}

pub fn button(app: &App) -> Option<El> {
    let update = app.try_get::<AppUpdate>()?;
    let (icon, kind) = match update.stage {
        UpdateStage::Idle | UpdateStage::Checking => (Icon::RefreshCw, ButtonKind::GhostMuted),
        UpdateStage::Available => (Icon::CircleArrowUp, ButtonKind::Ghost),
        UpdateStage::Downloading(_) => (Icon::Download, ButtonKind::GhostMuted),
        UpdateStage::Ready => (Icon::CircleArrowUp, ButtonKind::Primary),
    };
    let waits = matches!(update.stage, UpdateStage::Checking | UpdateStage::Downloading(_));
    let press = update.press;
    let button = Button::icon(icon, update.tooltip.clone())
        .key("sidebar-app-update")
        .kind(kind)
        .size(ButtonSize::Sm)
        .pill()
        .tooltip_side(rune::Side::Top)
        .disabled(waits)
        .on_press(press)
        .build(app);
    Some(match update.stage {
        UpdateStage::Downloading(done) => {
            let c = &app.colors;
            let bar = rune::el().h(2.0).w_frac(done.clamp(0.0, 1.0)).fill(c.accent);
            rune::col().child(button).child(rune::row().w(28.0).child(bar))
        }
        _ => button,
    })
}
