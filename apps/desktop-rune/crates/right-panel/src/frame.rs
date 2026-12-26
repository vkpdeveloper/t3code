//! Where the panel stands: beside the conversation, over it, or as a sheet in a narrow window.

use std::cell::{Cell, RefCell};

use rune::{Anim, Cx, El, Live, Spring, SpringPair, Transition, Tx, col, el, row};
use rune_kit::headless::Dialog;
use t3_core::{App, ThreadRef, motion};
use t3_prefs::{t, ui_state};
use t3_ui::{SplitAxis, SplitHandle};

use crate::state::{Surface, Tabs};
use crate::{
    RightPanel, Shown, WIDTH, add, current, linked, storage_key, subagents, tabs, thread_pane,
};

pub const DEFAULT_WIDTH: f32 = 540.0;
const MIN_WIDTH: f32 = 360.0;
/// What the conversation keeps, whatever the panel asks for.
const THREAD_WIDTH: f32 = 360.0;
/// Windows up to this wide have no room for both.
const SHEET_BELOW: f32 = 980.0;

struct Room {
    /// The conversation and the panel together.
    main: f32,
    window: f32,
}

impl Room {
    fn read(cx: &Cx<App>) -> Self {
        let window = cx.window_width();
        let main = cx.layout_size("main").map_or(window, |[width, _]| width);
        Self { main, window }
    }

    fn widest(&self) -> f32 {
        (self.window * 0.7).floor().min(self.main - THREAD_WIDTH).max(MIN_WIDTH)
    }

    fn is_sheet(&self, tabs: &Tabs) -> bool {
        self.window <= SHEET_BELOW && !tabs.maximized
    }

    fn sheet_width(&self) -> f32 {
        if self.window <= 760.0 {
            (self.window * 0.88).min(384.0)
        } else {
            (self.window * 0.42).clamp(320.0, 448.0)
        }
    }
}

pub fn is_sheet(cx: &Cx<App>, tabs: &Tabs) -> bool {
    Room::read(cx).is_sheet(tabs)
}

/// The widths on screen. `Live` rather than `El::animated_width`, which forgets where it was going
/// when a second commit follows before the next frame, as an `on_mount` in the panel makes happen.
pub struct Widths {
    panel: Live<f32>,
    maximized: Cell<bool>,
    /// Whose panel was on screen last.
    owner: RefCell<String>,
    /// The next panel to show slides in. One that was open already when its thread came does not,
    /// however many times it is built before it is on screen.
    slides: Cell<bool>,
}

impl Default for Widths {
    fn default() -> Self {
        Self {
            panel: Live::new(DEFAULT_WIDTH),
            maximized: Cell::new(false),
            owner: RefCell::default(),
            slides: Cell::new(false),
        }
    }
}

impl Widths {
    /// Whether another thread's panel, or none, was here before.
    fn changes_owner(&self, owner: &str) -> bool {
        self.owner.replace(owner.to_owned()) != owner
    }

    /// Maximising moves; following the pointer or the window does not, nor does the panel of a
    /// thread that was just `opened`.
    fn aim(&self, panel: f32, maximized: bool, opened: bool) {
        let toggled = self.maximized.replace(maximized) != maximized;
        if self.panel.get() == panel {
            return;
        }
        if toggled && !opened {
            self.panel.set(panel);
        } else {
            self.panel.snap(panel);
        }
    }
}

/// Fills `Slot::RightPanel`. What it returns only holds the panel's place in the row; the panel
/// itself hangs from its right edge, so it can cover the conversation without squeezing it.
pub fn docked(app: &App, cx: &mut Cx<App>) -> El {
    let widths = &app.get::<Shown>().widths;
    let Some(thread) = current(app) else {
        widths.changes_owner("");
        return el();
    };
    let owner = storage_key(&thread);
    let opened = widths.changes_owner(&owner);
    if opened {
        widths.slides.set(false);
    }
    let room = Room::read(cx);
    let widest = room.widest();
    let width = app.get::<RightPanel>().width.clamp(MIN_WIDTH, widest);
    let shown = tabs(app, &thread).filter(|tabs| tabs.open && !room.is_sheet(tabs));
    // One per thread, so going to another thread shows its panel as it was left. It takes its
    // whole width at once and only the panel slides: a width that moved would wrap the
    // conversation's text again on every frame.
    let place = el()
        .key(format!("right-panel-{owner}"))
        .h_full()
        .frame_motion(Anim::INSTANT)
        .transition(Transition::none());
    let Some(shown) = shown else {
        widths.slides.set(true);
        return place.w(0.0);
    };
    widths.aim(if shown.maximized { room.main } else { width }, shown.maximized, opened);
    let enter = if widths.slides.get() { motion::PANEL.enter } else { Spring::NONE };
    let slide = Transition::offset(width, 0.0).springs(SpringPair::new(enter, motion::PANEL.exit));
    let edge = (!shown.maximized).then(|| {
        SplitHandle::new("right-panel-edge", SplitAxis::Horizontal, width, MIN_WIDTH..=widest)
            .resizes_next()
            .reset(DEFAULT_WIDTH.min(widest))
            .on_resize(resize)
            .build(app)
    });
    let panel = row()
        .key("right-panel")
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .live_width(widths.panel.smooth(motion::LAYOUT))
        .fill(app.colors.canvas)
        .hit()
        .transition(slide)
        .children(edge)
        .child(contents(app, cx, &thread, shown));
    place.w(width).child(panel)
}

fn resize(app: &mut App, width: f32, done: bool, _: &mut Tx) {
    app.get_mut::<RightPanel>().width = width;
    if done {
        ui_state::set(app, WIDTH, &width);
    }
}

/// The overlay for narrow windows. Menus stay above it, as they are in the window's popup layer.
pub fn sheet(app: &App, cx: &mut Cx<App>) -> El {
    let layer = || el().absolute(0.0, 0.0).w_full().h_full().key("right-panel-sheet");
    let Some(thread) = current(app) else { return layer().inert() };
    let room = Room::read(cx);
    let Some(shown) = tabs(app, &thread).filter(|tabs| tabs.open && room.is_sheet(tabs)) else {
        return layer().inert();
    };
    let panel = row()
        .w(room.sheet_width())
        .h_full()
        .fill(app.colors.canvas)
        .child(el().w(1.0).h_full().fill(app.colors.hairline))
        .child(contents(app, cx, &thread, shown));
    let scrim = el().fill(app.kit.c.scrim).transition(Transition::opacity().springs(motion::PANEL));
    let mut layers = Vec::new();
    Dialog::new("right-panel-dialog")
        .open(true)
        .label(t(app, "Right panel", &[]))
        .click_outside(true)
        .scrim(scrim)
        .layer_box(row().justify_end().transition(motion::panel()))
        .content(panel)
        .on_close_tx(move |app: &mut App, tx: &mut Tx| {
            crate::update(app, tx, &thread, Tabs::hide);
        })
        .build(&mut layers);
    layer().children(layers)
}

fn contents(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, shown: &Tabs) -> El {
    let bar = crate::tabs::bar(app, cx, thread, shown);
    let body = match shown.active() {
        // Keyed by thread too: the same kind of tab in two threads is not the same tab.
        Some(surface) => col()
            .key(format!("panel-body-{}-{}", storage_key(thread), surface.id()))
            .child(body(app, cx, thread, surface)),
        None => col().key("panel-launcher").child(add::launcher(app, thread)),
    };
    col().key("panel-contents").grow(1.0).min_w(0.0).h_full().child(bar).child(
        el().w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(body.w_full().h_full().transition(Transition::none())),
    )
}

fn body(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, surface: &Surface) -> El {
    match surface {
        Surface::FromChat { surface: inner, .. } => {
            let source = surface.source().unwrap();
            let content = body(app, cx, &source, inner);
            if !matches!(**inner, Surface::Diff) {
                return content;
            }
            let closed = source.clone();
            col()
                .w_full()
                .h_full()
                .on_mount(move |app: &mut App, _: &mut Tx| t3_store::open_thread(app, &source))
                .on_unmount(move |app: &mut App, _: &mut Tx| t3_store::close_thread(app, &closed))
                .child(content)
        }
        Surface::Diff => t3_diff::panel(app, cx, thread),
        Surface::Files => t3_files::panel(app, cx, thread),
        Surface::File { path } => t3_file_preview::panel(app, cx, thread, path),
        Surface::Browser => t3_preview::panel(app, cx, thread),
        Surface::Device => t3_device::panel(app, cx, thread),
        Surface::Terminal => t3_terminal::panel(app, cx, thread),
        Surface::WorkflowRun { environment, run } => t3_workflows::panel(app, cx, environment, run),
        Surface::LinkedItems => linked::panel(app, thread),
        Surface::Subagents => subagents::panel(app, cx, thread),
        Surface::Thread { environment, thread: child } => {
            let child = ThreadRef {
                environment: environment.as_str().into(),
                thread: child.as_str().into(),
            };
            thread_pane::pane(app, cx, thread, &child)
        }
        Surface::PullRequest { environment, url } => {
            t3_pr_detail::panel(app, cx, &environment.as_str().into(), url)
        }
        Surface::Issue { environment, url } => {
            t3_issues::panel(app, cx, &environment.as_str().into(), url)
        }
    }
}
