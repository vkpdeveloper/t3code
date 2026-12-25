//! The first line of the window: hide the sidebar, home, back and forward, the command palette.

use rune::{Cx, El, Icon as Glyph, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route, Slot};
use t3_prefs::client::{self, EnvironmentIdentification};
use t3_prefs::{server, t, ui_state};
use t3_ui::{Button, ButtonSize, Icon, font, keycaps};

use crate::{history, keys};

/// The thread header beside it is as tall, so their lines meet.
pub const HEIGHT: f32 = 52.0;
/// Edge of the window to the button that hides the sidebar, clear of the system's own buttons.
const LEFT: f32 = 10.0;
const CONTROL: f32 = 28.0;
const GAP: f32 = 12.0;
const OPEN: &str = "sidebar.open";

const WORDMARK: Glyph = Glyph::svg(
    "t3-wordmark",
    r#"<svg viewBox="15.5309 37 94.3941 56.96" fill="currentColor"><path d="M33.4509 93V47.56H15.5309V37H64.3309V47.56H46.4109V93H33.4509ZM86.7253 93.96C82.832 93.96 78.9653 93.4533 75.1253 92.44C71.2853 91.3733 68.032 89.88 65.3653 87.96L70.4053 78.04C72.5386 79.5867 75.0186 80.8133 77.8453 81.72C80.672 82.6267 83.5253 83.08 86.4053 83.08C89.6586 83.08 92.2186 82.44 94.0853 81.16C95.952 79.88 96.8853 78.12 96.8853 75.88C96.8853 73.7467 96.0586 72.0667 94.4053 70.84C92.752 69.6133 90.0853 69 86.4053 69H80.4853V60.44L96.0853 42.76L97.5253 47.4H68.1653V37H107.365V45.4L91.8453 63.08L85.2853 59.32H89.0453C95.9253 59.32 101.125 60.8667 104.645 63.96C108.165 67.0533 109.925 71.0267 109.925 75.88C109.925 79.0267 109.099 81.9867 107.445 84.76C105.792 87.48 103.259 89.6933 99.8453 91.4C96.432 93.1067 92.0586 93.96 86.7253 93.96Z"/></svg>"#,
);

struct Sidebar {
    open: bool,
}

pub fn register(app: &mut App) {
    let open = ui_state::get(app, OPEN).unwrap_or(true);
    app.insert(Sidebar { open });
    app.command("sidebar.toggle", toggle);
    app.fill(Slot::Overlay("sidebar-toggle"), toggle_button);
}

/// Whether the sidebar shows. `sidebar` animates its own width by this.
pub fn is_open(app: &App) -> bool {
    app.get::<Sidebar>().open
}

pub fn toggle(app: &mut App, tx: &mut Tx) {
    let sidebar = app.get_mut::<Sidebar>();
    sidebar.open = !sidebar.open;
    let open = sidebar.open;
    ui_state::set(app, OPEN, &open);
    tx.animated();
}

/// How far the content beside a hidden sidebar starts from the window's left edge, so it clears
/// the system's buttons and the one that brings the sidebar back.
pub fn content_inset(app: &App, cx: &Cx<App>) -> f32 {
    match app.window() {
        // Another window has no sidebar, and no button for one.
        Some(_) => cx.chrome_insets().leading,
        None if is_open(app) => 0.0,
        None => controls_end(cx),
    }
}

/// Pads a bar along the window's top so its ends stay clear of the window's own buttons and of
/// the one that brings the sidebar back. `pad` is what each end gets away from those.
pub fn fit_bar(app: &App, cx: &Cx<App>, key: &'static str, pad: [f32; 2], bar: El) -> El {
    let start = content_inset(app, cx);
    let end = match cx.chrome_insets().trailing {
        taken if taken > 0.0 => taken + 4.0,
        _ => 0.0,
    };
    let window = cx.window_width();
    let gaps = cx.window_layout_with(key, move |[x, _, width, _]| [x, window - x - width]);
    let [left, right] = gaps.unwrap_or_default();
    bar.key(key).pl(pad[0].max(start - left)).pr(pad[1].max(end - right)).window_drag()
}

fn controls_end(cx: &Cx<App>) -> f32 {
    cx.chrome_insets().leading + LEFT + CONTROL + GAP
}

/// Above the window rather than in the sidebar, so it stays put while the sidebar goes.
fn toggle_button(app: &App, cx: &mut Cx<App>) -> El {
    if matches!(app.route, Route::Page("welcome" | "pair")) {
        return el().absolute(0.0, 0.0).size(0.0, 0.0);
    }
    let button = command(
        app,
        Button::icon(Icon::PanelLeft, t(app, "Toggle main sidebar", &[])).expanded(is_open(app)),
        "sidebar.toggle",
    );
    button
        .on_press(toggle)
        .build(app)
        .absolute(cx.chrome_insets().leading + LEFT, (HEIGHT - CONTROL) / 2.0)
        .no_window_drag()
}

fn command(app: &App, button: Button, command: &str) -> Button {
    let button = button.key(command).size(ButtonSize::Sm);
    match keys(app, command) {
        Some(keys) => button.shortcut(keys),
        None => button,
    }
}

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    let c = &app.colors;
    let brand = row()
        .key("sidebar-home")
        .h(CONTROL)
        .gap(4.0)
        .center_y()
        .radius(6.0)
        .role("link")
        .label(t(app, "T3 Code home", &[]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .no_window_drag()
        .on_press(|app: &mut App, tx: &mut Tx| app.emit(tx, Navigate(Route::Home)))
        .child(rune::icon(&WORDMARK, 16.5).color(c.text))
        .child(text("Code").font(font::BODY_MEDIUM.tracking(-0.35)).color(c.text_muted));
    let step = |icon, label: &str, id, enabled: bool, go: t3_core::Command| {
        command(app, Button::icon(icon, t(app, label, &[])).disabled(!enabled), id)
            .size(ButtonSize::Compact)
            .on_press(go)
            .build(app)
            .no_window_drag()
    };
    let steps = row()
        .child(step(
            Icon::ArrowLeft,
            "Go back",
            "navigation.back",
            history::can_go_back(app),
            history::go_back,
        ))
        .child(step(
            Icon::ArrowRight,
            "Go forward",
            "navigation.forward",
            history::can_go_forward(app),
            history::go_forward,
        ));
    let palette = keys(app, "commandPalette.toggle").map(|keys| {
        row()
            .key("sidebar-palette")
            .radius(6.0)
            .role("button")
            .label(t(app, "Search and commands", &[]))
            .help(t(app, "Search and commands", &[]))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 1.0, c.focus)
            .no_window_drag()
            .on_press(|app: &mut App, tx: &mut Tx| {
                app.run_command("commandPalette.toggle", tx);
            })
            .child(keycaps(app, &keys))
    });
    row()
        .w_full()
        .h(HEIGHT)
        .pl(controls_end(cx))
        .pr(12.0)
        .gap(4.0)
        .center_y()
        .window_drag()
        .child(brand)
        .child(steps)
        .children(stage(app).map(|stage| t3_ui::badge(app, stage, t3_ui::Tone::Neutral)))
        .child(col().grow(1.0).w(0.0))
        .children(palette)
}

/// Marks builds that are not a release, for people who run several side by side.
fn stage(app: &App) -> Option<&'static str> {
    if client::settings(app).environment_identification_mode != EnvironmentIdentification::Pill {
        return None;
    }
    let primary = server::primary_environment(app)?;
    let version = server::config(app, &primary)?.get("environment")?["serverVersion"].as_str()?;
    if version.contains("nightly") {
        return Some("Nightly");
    }
    cfg!(debug_assertions).then_some("Dev")
}
