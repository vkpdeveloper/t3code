//! The sidebar as a pane: its width, hiding it, and looking at it from the window's edge while it
//! is hidden. Whether it is open belongs to `t3_sidebar_chrome`.

use std::cell::Cell;
use std::time::Duration;

use rune::{Anim, Cx, El, Tx, col, el};
use t3_core::{App, Route};
use t3_prefs::{t, ui_state};
use t3_sidebar_chrome::{TOP_BAR_HEIGHT, is_open, toggle};
use t3_ui::{Button, ButtonSize, Icon, SplitAxis, SplitHandle, after, motion};

use crate::drag;
use crate::state::Sidebar;

const WIDTH: &str = "sidebar.width";
const DEFAULT: f32 = 240.0;
const MIN: f32 = 208.0;
/// Dragged narrower than this, it hides.
const HIDE: f32 = 140.0;
/// What the thread beside it needs.
const CONTENT: f32 = 640.0;
/// The strip at the window's edge that brings a hidden sidebar into view.
const EDGE: f32 = 6.0;
const LINGER: Duration = Duration::from_millis(250);

pub struct Frame {
    width: f32,
    /// Floats over the content while the pointer is on it. Opening it for good ends that.
    peeking: Cell<bool>,
    hovered: bool,
    resizing: bool,
}

impl Frame {
    pub fn load(app: &App) -> Self {
        let width = ui_state::get(app, WIDTH).unwrap_or(DEFAULT);
        Self { width, peeking: Cell::new(false), hovered: false, resizing: false }
    }
}

/// Setup screens own the whole window.
pub fn is_shown(app: &App) -> bool {
    !matches!(app.route, Route::Page("welcome" | "pair"))
}

/// Puts `content` in the pane. `over` floats above everything, placed from the window's corner.
pub fn view(app: &App, cx: &Cx<App>, content: El, over: Option<El>) -> El {
    let c = &app.colors;
    let frame = &app.get::<Sidebar>().frame;
    let max = (cx.window_width() - CONTENT).max(MIN);
    let width = frame.width.clamp(MIN, max);
    let open = is_open(app);
    if open {
        frame.peeking.set(false);
    }
    let peeking = frame.peeking.get();
    let edge = SplitHandle::new("sidebar-edge", SplitAxis::Horizontal, width, 0.0..=max)
        .reset(DEFAULT)
        .on_resize(resize)
        .build(app);
    let mut panel = col()
        .key("sidebar-panel")
        .pin(Some(0.0), Some(0.0), None, Some(0.0))
        .w(width)
        .offset(if open || peeking { 0.0 } else { -width }, 0.0)
        .offset_motion(motion::LAYOUT)
        .fill(c.canvas)
        .on_hover_change(hover)
        .child(content)
        .child(edge.pin(None, Some(0.0), Some(0.0), Some(0.0)));
    if !open {
        panel = panel.raise();
    }
    if peeking {
        panel = panel.child(keep_open(app, cx)).shadow(0.0, 32.0, app.colors.shade());
    } else if !open && !frame.resizing {
        panel = panel.inert();
    }
    let strip = (!open && !peeking).then(|| {
        el().key("sidebar-peek")
            .absolute(0.0, 0.0)
            .w(EDGE)
            .h(cx.window_height())
            .raise()
            .on_hover_change(|app: &mut App, over, tx: &mut Tx| {
                if over {
                    app.get_mut::<Sidebar>().frame.peeking.set(true);
                    tx.animated();
                }
            })
    });
    el().key("sidebar")
        .h_full()
        // Move the panel, but give the chat its final width once so text only wraps once.
        .w(if open { width } else { 0.0 })
        .frame_motion(Anim::INSTANT)
        .child(panel)
        .children(strip)
        .children(over)
}

/// A raised panel covers the toggle `t3_sidebar_chrome` draws above the window, so it has its own
/// in the same place.
fn keep_open(app: &App, cx: &Cx<App>) -> El {
    Button::icon(Icon::PanelLeft, t(app, "Toggle main sidebar", &[]))
        .key("sidebar-keep-open")
        .size(ButtonSize::Sm)
        .on_press(toggle)
        .build(app)
        .absolute(cx.chrome_insets().leading + 10.0, (TOP_BAR_HEIGHT - 28.0) / 2.0)
        .no_window_drag()
}

fn hover(app: &mut App, over: bool, tx: &mut Tx) {
    app.get_mut::<Sidebar>().frame.hovered = over;
    tx.live_only();
    if !over && app.get::<Sidebar>().frame.peeking.get() {
        leave(app);
    }
}

/// Ends a peek once the pointer has been gone for a moment.
fn leave(app: &App) {
    after(app, LINGER, |app, tx| {
        let frame = &app.get::<Sidebar>().frame;
        if frame.hovered || !frame.peeking.get() {
            return tx.live_only();
        }
        if drag::active(app).is_some() {
            return leave(app);
        }
        frame.peeking.set(false);
        tx.animated();
    });
}

fn resize(app: &mut App, width: f32, done: bool, tx: &mut Tx) {
    let frame = &mut app.get_mut::<Sidebar>().frame;
    frame.resizing = !done;
    let open = width >= HIDE;
    if open {
        frame.width = width.max(MIN);
    }
    let saved = frame.width;
    if open != is_open(app) {
        toggle(app, tx);
        tx.animated();
    }
    if done {
        ui_state::set(app, WIDTH, &saved);
    }
}
