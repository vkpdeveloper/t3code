//! The page itself: its picture, and the pointer and keys on their way back to it.

use rune::{
    Drag, El, GesturePhase, Phase, PointerButton, PointerEvent, SurfaceFit, Tx, WheelEvent, col, el,
};
use serde_json::json;
use t3_core::{App, motion};
use t3_prefs::client::BrowserViewport;
use t3_ui::{Icon, icon};

use crate::live::{self, Live};
use crate::sessions::Session;
use crate::state::{browser, browser_mut};
use crate::stream::{PointerPhase, Size};
use crate::{annotate, keyboard, overlays, toolbar};

pub const PAGE: &str = "browser-page";

/// What the page thinks is held down.
#[derive(Default)]
pub struct Held {
    pub keys: Vec<keyboard::HeldKey>,
    buttons: u32,
}

/// Where the page is drawn inside its room, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Placed {
    /// Centres the page. A chosen device size shrinks to fit but never grows past itself.
    pub fn new(room: [f32; 2], viewport: &BrowserViewport, page: Size) -> Self {
        let device = toolbar::size(viewport).map(|size| size.map(|side| side as f32));
        let [width, height] = device.unwrap_or([page.width.max(1.0), page.height.max(1.0)]);
        let fit = (room[0] / width).min(room[1] / height);
        let scale = if device.is_some() { fit.min(1.0) } else { fit };
        let (width, height) = (width * scale, height * scale);
        let (x, y) = ((room[0] - width) / 2.0, (room[1] - height) / 2.0);
        Self { x: x.round(), y: y.round(), width, height }
    }

    /// Points on screen per page point.
    pub fn scale(&self, page: Size) -> [f32; 2] {
        [self.width / page.width.max(1.0), self.height / page.height.max(1.0)]
    }

    pub fn to_page(self, page: Size, x: f32, y: f32) -> [f32; 2] {
        let scale = self.scale(page).map(|scale| scale.max(0.001));
        [(x - self.x) / scale[0], (y - self.y) / scale[1]]
    }

    pub fn to_room(self, page: Size, x: f32, y: f32) -> [f32; 2] {
        let scale = self.scale(page);
        [self.x + x * scale[0], self.y + y * scale[1]]
    }

    fn holds(&self, x: f32, y: f32) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

fn button(button: PointerButton) -> Option<(&'static str, u32)> {
    match button {
        PointerButton::Primary => Some(("left", 1)),
        PointerButton::Secondary => Some(("right", 2)),
        PointerButton::Middle => Some(("middle", 4)),
        _ => None,
    }
}

fn drag(app: &mut App, tx: &mut Tx, placed: Placed, page: Size, drag: &Drag) {
    tx.live_only();
    let pressed = tx.button();
    let Some((name, bit)) = button(pressed) else {
        if drag.phase == Phase::Down {
            let delta = if pressed == PointerButton::Back { -1 } else { 1 };
            live::send(app, json!({ "type": "history", "delta": delta }));
        }
        return;
    };
    if drag.phase == Phase::Down && !placed.holds(drag.x, drag.y) {
        return;
    }
    let Some(live) = &mut browser_mut(app).live else {
        return;
    };
    let action = match drag.phase {
        Phase::Down => {
            live.held.buttons |= bit;
            live.menu = None;
            "down"
        }
        Phase::Move if live.held.buttons & bit != 0 => "move",
        Phase::Up if live.held.buttons & bit != 0 => {
            live.held.buttons &= !bit;
            "up"
        }
        _ => return,
    };
    let buttons = live.held.buttons;
    let [x, y] = placed.to_page(page, drag.x, drag.y);
    live::send(
        app,
        json!({
            "type": "mouse", "action": action, "x": x, "y": y, "button": name, "buttons": buttons,
            "clickCount": drag.clicks.max(1), "modifiers": keyboard::modifiers(tx.mods()),
        }),
    );
}

fn hover(app: &mut App, tx: &mut Tx, placed: Placed, page: Size, at: PointerEvent) {
    tx.live_only();
    if at.pressing || !placed.holds(at.x, at.y) {
        return;
    }
    let [x, y] = placed.to_page(page, at.x, at.y);
    live::send(
        app,
        json!({
            "type": "mouse", "action": "move", "x": x, "y": y, "button": "none", "buttons": 0,
            "clickCount": 0, "modifiers": keyboard::modifiers(tx.mods()),
        }),
    );
}

fn wheel(app: &mut App, tx: &mut Tx, placed: Placed, page: Size, event: WheelEvent) -> bool {
    tx.live_only();
    if (event.dx == 0.0 && event.dy == 0.0) || event.phase == GesturePhase::Ended {
        return true;
    }
    let [x, y] = placed.to_page(page, event.x, event.y);
    let scale = placed.scale(page).map(|scale| scale.max(0.001));
    live::send(
        app,
        json!({
            "type": "wheel", "x": x, "y": y, "deltaX": -event.dx / scale[0],
            "deltaY": -event.dy / scale[1], "modifiers": keyboard::modifiers(event.mods),
        }),
    );
    true
}

pub fn view(app: &App, live: &Live, tab: &Session) -> El {
    let c = &app.colors;
    let room = browser(app).room;
    let page = live.viewport.unwrap_or(Size { width: room[0], height: room[1] });
    let placed = Placed::new(room, &tab.viewport, page);
    let mut area = el()
        .key(PAGE)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .clip_rounded(0.0)
        .fill(c.canvas)
        .role("document")
        .label(tab.title().or(tab.url()).unwrap_or("Browser").to_owned())
        .focusable(true)
        .on_layout_tx(|app: &mut App, [_, _, width, height], tx| {
            let browser = browser_mut(app);
            (browser.room, browser.scale) = ([width, height], tx.scale());
            live::fit(app, tx);
        });
    if let Some(painter) = live.painter.as_ref().filter(|_| live.drawn) {
        area = area.child(
            el().key("frame")
                .absolute(placed.x, placed.y)
                .size(placed.width, placed.height)
                .pixels_fit(&painter.pixels, SurfaceFit::Fit),
        );
    }
    let annotation = browser(app).annotation.as_ref();
    if live.control.is_yours() && annotation.is_none() {
        area = area
            .on_physical_input(|app: &mut App, input, tx| keyboard::press(app, input, tx))
            .on_focus_change(|app: &mut App, focused, _| {
                if !focused {
                    keyboard::release(app);
                }
            })
            .pointer_buttons([
                PointerButton::Secondary,
                PointerButton::Middle,
                PointerButton::Back,
                PointerButton::Forward,
            ])
            .on_drag(move |app: &mut App, event: &mut Drag, tx| drag(app, tx, placed, page, event))
            .on_pointer_move_local(move |app: &mut App, at, tx| hover(app, tx, placed, page, at))
            .on_wheel(move |app: &mut App, event, tx| wheel(app, tx, placed, page, event));
    }
    area = area.children(agent_pointer(app, live, placed, page));
    if let Some(annotation) = annotation {
        area = area.child(annotate::overlay(app, annotation, placed, page));
    }
    let above = overlays::view(app, live, placed, page);
    col().w_full().grow(1.0).min_h(0.0).shrink().child(area.children(above))
}

/// Where an agent, or someone else, last pointed.
fn agent_pointer(app: &App, live: &Live, placed: Placed, page: Size) -> Option<El> {
    let pointer = live.pointer.as_ref().filter(|_| !live.control.is_yours())?;
    let [x, y] = placed.to_room(page, pointer.x, pointer.y);
    let c = &app.colors;
    let ring = (pointer.phase == PointerPhase::Click && !live.pointer_rests).then(|| {
        el().key(format!("ring-{}", pointer.sequence))
            .absolute(-8.0, -8.0)
            .size(20.0, 20.0)
            .radius(10.0)
            .border(2.0, c.accent)
            .transition(motion::popup(0.5, 0.5))
    });
    Some(
        el().key("agent-pointer")
            .absolute(0.0, 0.0)
            .offset(x, y)
            .offset_motion(motion::CONTROL)
            .opacity(if live.pointer_rests { 0.35 } else { 1.0 })
            .a11y_hidden()
            .child(icon(Icon::MousePointer2, 20.0).color(c.accent))
            .children(ring),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_go_to_the_page_and_back() {
        let page = Size { width: 400.0, height: 800.0 };
        let device = BrowserViewport::Freeform { width: 400.0, height: 800.0 };
        let placed = Placed::new([600.0, 400.0], &device, page);
        assert_eq!(placed, Placed { x: 200.0, y: 0.0, width: 200.0, height: 400.0 });
        assert_eq!(placed.to_page(page, 300.0, 200.0), [200.0, 400.0]);
        assert_eq!(placed.to_room(page, 200.0, 400.0), [300.0, 200.0]);
        let roomy = Placed::new([1000.0, 1000.0], &device, page);
        assert_eq!((roomy.width, roomy.height), (400.0, 800.0));
    }
}
