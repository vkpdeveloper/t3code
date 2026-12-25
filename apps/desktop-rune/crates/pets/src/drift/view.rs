//! Drift's two windows: a small pill near the top of the display the person is on, and a clear
//! one over all of it, which clicks go through, for what the agent shows there.

use std::time::Duration;

use rune::{
    Align, AppHandle, Color, Cursor, Cx, Display, DisplayTarget, El, OverlayHandle, OverlayInput,
    OverlayOptions, OverlayPlacement, OverlaySpec, OverlaySupport, Pixels, ScreenEdge, TextStyle,
    Tween, Tx, col, el, row, text,
};
use t3_core::App;
use t3_core::theme::Colors;
use t3_prefs::t;

use super::placement::{self, LINE_HEIGHT};
use super::{Point, Screen, turn_off};

const PILL: (f32, f32) = (420.0, 48.0);
const TOP: f32 = 12.0;
const RING: f32 = 64.0;
const FADE: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Starting(String),
    Listening(String),
    /// What the person says, as far as it is known.
    Hearing(String),
    Working(String),
    Failed(String),
}

#[derive(Default)]
pub struct Windows {
    pill: Option<OverlayHandle<Pill>>,
    look: Option<Look>,
    screen: Option<(String, OverlayHandle<Shown>)>,
}

impl Windows {
    pub fn show(&mut self, app: &App, look: Option<Look>, screen: Option<Screen>) {
        if self.look != look {
            self.look.clone_from(&look);
            match (look, &self.pill) {
                (Some(look), Some(pill)) => pill.update(move |pill, _| pill.look = look),
                (Some(look), None) => self.pill = open_pill(app, look),
                (None, _) => {
                    if let Some(pill) = self.pill.take() {
                        pill.close();
                    }
                }
            }
        }
        if self.screen.as_ref().map(|(id, _)| id) == screen.as_ref().map(|screen| &screen.id) {
            return;
        }
        if let Some((_, shown)) = self.screen.take() {
            shown.close();
        }
        self.screen = screen.and_then(|screen| {
            Some((screen.id.clone(), open_screen(app.handle.as_ref()?, app.colors, screen)))
        });
    }

    pub fn level(&self, level: f32) {
        if let Some(pill) = &self.pill {
            pill.update(move |pill, _| pill.level = level);
        }
    }
}

struct Pill {
    look: Look,
    level: f32,
    mark: Option<Pixels>,
    stop: String,
    colors: Colors,
    app: AppHandle<App>,
}

fn open_pill(app: &App, look: Look) -> Option<OverlayHandle<Pill>> {
    let handle = app.handle.clone()?;
    let (stop, colors) = (t(app, "Stop", &[]), app.colors);
    let updates = handle.clone();
    let window = handle.overlay(move || {
        // The production icon, as the web app's pill has it.
        let mark = rune::image::png_rgba8(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../assets/prod/t3-black-web-apple-touch-180.png"
        )));
        let mark = mark.ok().map(|it| Pixels::from_rgba(it.width(), it.height(), it.into_raw()));
        let under = rune::displays().into_iter().find(|display| display.primary);
        let bar = under.map_or(0.0, |display| {
            (display.work_area().0.1 - display.position.1) as f32 / display.scale as f32
        });
        // Windows measures from below its own bars already.
        let margin = if cfg!(windows) { TOP } else { TOP + bar };
        let options = OverlayOptions {
            placement: Some(OverlayPlacement::Edge {
                edge: ScreenEdge::Top,
                margin,
                align: Align::Center,
                inset: 0.0,
            }),
            display: DisplayTarget::UnderPointer,
            input: OverlayInput::Regions,
            ..OverlayOptions::default()
        };
        let spec = OverlaySpec::new("drift", PILL, pill_view).options(options);
        (spec, Pill { look, level: 0.0, mark, stop, colors, app: updates })
    });
    window.show();
    Some(window)
}

fn pill_view(pill: &Pill, _: &mut Cx<Pill>) -> El {
    let colors = &pill.colors;
    let regular = TextStyle::new(13.0, 400.0).lh(18.0);
    let (words, style, color) = match &pill.look {
        Look::Failed(why) => (why, regular, colors.text_muted),
        Look::Hearing(words) => (words, regular, colors.text),
        Look::Starting(words) | Look::Listening(words) | Look::Working(words) => {
            (words, TextStyle::new(13.0, 500.0).lh(18.0), colors.text)
        }
    };
    let failed = matches!(pill.look, Look::Failed(_));
    let stop = (!failed).then(|| {
        row()
            .key("stop")
            .size(24.0, 24.0)
            .radius(12.0)
            .items_center()
            .justify_center()
            .fill(colors.text.alpha(0.1))
            .hover_fill(colors.text.alpha(0.15))
            .cursor(Cursor::Default)
            .role("button")
            .label(pill.stop.clone())
            .child(el().size(8.0, 8.0).radius(2.0).fill(colors.text))
            .on_press(|pill: &mut Pill, _: &mut Tx| pill.app.update(turn_off))
    });
    let body = row()
        .key("pill")
        .hit()
        .role("status")
        .h(30.0)
        .max_w(404.0)
        .shrink()
        .items_center()
        .gap(8.0)
        .px(3.0)
        .radius(15.0)
        .fill(colors.overlay)
        .border(1.0, colors.overlay_border)
        .child(mark(pill))
        .child(text(words.clone()).font(style).color(color).truncate().shrink().pr(4.0))
        .children(stop);
    row().w_full().h_full().justify_center().items_start().pt(8.0).child(body)
}

/// The app's mark in a ring that grows with the person's voice, and closes while Drift works.
fn mark(pill: &Pill) -> El {
    let accent = pill.colors.accent;
    let working = matches!(pill.look, Look::Working(_));
    let voice = match pill.look {
        Look::Starting(_) | Look::Failed(_) => 0.0,
        _ => pill.level.clamp(0.0, 1.0),
    };
    let glow = el()
        .absolute(0.0, 0.0)
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(accent.alpha(0.5 * (0.15 + 0.85 * voice)))
        .scale(1.0 + 0.45 * voice);
    let ring = working
        .then(|| el().absolute(-1.0, -1.0).size(26.0, 26.0).radius(13.0).border(2.0, accent));
    let icon = el().absolute(2.0, 2.0).size(20.0, 20.0).radius(10.0);
    let icon = match &pill.mark {
        Some(mark) => icon.pixels(mark),
        None => icon.fill(accent),
    };
    el().size(24.0, 24.0).a11y_hidden().child(glow).children(ring).child(icon)
}

struct Shown {
    screen: Screen,
    accent: Color,
    fade: Tween<f32>,
    window: Option<OverlayHandle<Shown>>,
}

fn contains(display: &Display, point: Point) -> bool {
    let scale = display.scale as f32;
    let (left, top) = (display.position.0 as f32 / scale, display.position.1 as f32 / scale);
    let (width, height) = (display.size.0 as f32 / scale, display.size.1 as f32 / scale);
    (left..left + width).contains(&point.x) && (top..top + height).contains(&point.y)
}

fn open_screen(app: &AppHandle<App>, colors: Colors, mut screen: Screen) -> OverlayHandle<Shown> {
    let window = app.overlay(move || {
        // A spot is on one display; words go where the person is.
        let displays = rune::displays();
        let around = screen.point.and_then(|at| displays.iter().find(|it| contains(it, at)));
        if let (Some(display), Some(point)) = (around, &mut screen.point) {
            point.x -= display.position.0 as f32 / display.scale as f32;
            point.y -= display.position.1 as f32 / display.scale as f32;
        }
        let display = around.and_then(|display| display.id.clone());
        let options = OverlayOptions {
            placement: Some(OverlayPlacement::FullScreen),
            display: display.map_or(DisplayTarget::UnderPointer, DisplayTarget::Id),
            input: OverlayInput::None,
            ..OverlayOptions::default()
        };
        let spec = OverlaySpec::new("drift-screen", (1280.0, 800.0), screen_view)
            .options(options)
            .on_availability(|shown: &mut Shown, _, _| {
                // Where clicks cannot go through, it would cover everything.
                let Some(window) = &shown.window else { return };
                if window.capabilities().click_through == OverlaySupport::Unsupported {
                    window.hide();
                }
            });
        let fade = Tween::linear(0.0, 1.0, FADE);
        (spec, Shown { screen, accent: colors.accent, fade, window: None })
    });
    let own = window.clone();
    window.update(move |shown, _| shown.window = Some(own));
    window.show();
    window
}

/// White with a soft dark shadow and no box behind it, to read over anything.
fn words(value: &str, size: f32) -> El {
    text(value.to_owned())
        .font(TextStyle::new(size, 500.0).lh(size * LINE_HEIGHT))
        .color(Color::WHITE)
        .text_shadow(0.0, 1.0, 2.0, Color::BLACK.alpha(0.5))
        .text_shadow(0.0, 0.0, (size * 0.3).min(32.0), Color::BLACK.alpha(0.35))
        .wrap()
}

fn screen_view(shown: &Shown, cx: &mut Cx<Shown>) -> El {
    let (width, height) = cx.window_size();
    let screen = &shown.screen;
    let all = || el().key(screen.id.clone()).w_full().h_full().live_opacity(&shown.fade);
    if let Some(Point { x, y }) = screen.point {
        let ring = |out: f32, thick: f32, color| {
            let side = RING + 2.0 * out;
            el().absolute(x - side / 2.0, y - side / 2.0)
                .size(side, side)
                .radius(side / 2.0)
                .border(thick, color)
        };
        // Beside the ring, on the side with room.
        let label = screen.text.as_ref().map(|value| {
            let size = placement::label_size(screen.scale);
            let top = (y - size * LINE_HEIGHT / 2.0).max(8.0);
            let beside = RING / 2.0 + 12.0;
            let words = words(value, size).max_w(width * 0.4);
            match x < width * 0.6 {
                true => words.pin(Some(x + beside), Some(top), None, None),
                false => words.pin(None, Some(top), Some(width - x + beside), None),
            }
        });
        let white = ring(3.0, 3.0, Color::WHITE);
        return all().child(white).child(ring(0.0, 4.0, shown.accent)).children(label);
    }
    let Some(value) = &screen.text else { return el() };
    let margin = (width.min(height) * 0.04).round();
    let room = [width - 2.0 * margin, height - 2.0 * margin];
    let (size, line) = placement::size(value, screen.scale, screen.fill, room);
    let words = words(value, size).align(Align::Center).max_w(line);
    let place = screen.position.as_str();
    let across = row().w_full();
    let across = match place {
        _ if place.ends_with("left") => across.justify_start(),
        _ if place.ends_with("right") => across.justify_end(),
        _ => across.justify_center(),
    };
    let down = col().w_full().h_full().padding(margin);
    let down = match place {
        _ if place.starts_with("top") => down.justify_start(),
        _ if place.starts_with("bottom") => down.justify_end(),
        _ => down.justify_center(),
    };
    all().child(down.child(across.child(words.shrink())))
}
