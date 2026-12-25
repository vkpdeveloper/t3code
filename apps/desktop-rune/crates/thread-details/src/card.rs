//! The card itself: beside the conversation when there is room, in a popup when there is not.

use rune::{Color, Cx, El, ScrollFade, ScrollSpec, col, el};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_ui::{MenuItem, context_menu, motion};

use crate::state::{self, state};
use crate::{blocks, items, live};

const WIDTH: f32 = 280.0;
/// Between the card and the edges of the conversation's column.
const GAP: f32 = 12.0;
/// Between the card and the text beside it.
const CLEARANCE: f32 = 32.0;
const LANE_PADDING: f32 = 48.0;
const MIN_LANE: f32 = 640.0;
/// As wide as the conversation gets. Without help from it, the card waits until it fits beside.
const LANE: f32 = 768.0;
const MIN_HEIGHT: f32 = 160.0;
const HEADER: f32 = 52.0;
const MENU: &str = "thread-details-menu";

struct Place {
    x: f32,
    top: f32,
    height: f32,
    pinned: bool,
}

fn place(cx: &mut Cx<App>, gets_room: bool) -> Place {
    let window = cx.window_size();
    let [x, y, width, _] = cx.layout("thread").unwrap_or([0.0, 0.0, window.0, window.1]);
    let below = cx.layout("thread-header").map_or(y + HEADER, |[_, y, _, height]| y + height);
    let top = below + GAP;
    let height = window.1 - top - GAP;
    Place {
        x: x + width - GAP - WIDTH,
        top,
        height,
        pinned: height >= MIN_HEIGHT && has_room(width, gets_room),
    }
}

fn has_room(width: f32, gets_room: bool) -> bool {
    let beside = WIDTH + GAP + CLEARANCE;
    if gets_room { width - beside - LANE_PADDING >= MIN_LANE } else { width >= LANE + 2.0 * beside }
}

/// Fills the overlay slot. The card is a plain part of the window here, not a popup.
pub(crate) fn pinned(app: &App, cx: &mut Cx<App>) -> El {
    let layer = el().key("thread-details-layer").absolute(0.0, 0.0).w_full().h_full();
    let Route::Thread(thread) = &app.route else { return layer };
    let details = state(app);
    let place = place(cx, details.gets_room.replace(false));
    details.pinned.set(place.pinned);
    if !t3_ui::is_open(app, crate::POPUP) {
        details.floated.set(false);
    }
    if !place.pinned || !state::is_pinned_open(app, thread) {
        return layer;
    }
    let c = &app.colors;
    let panel = frame(app, cx, thread, place.height)
        .absolute(place.x, place.top)
        .radius(16.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shadow(6.0, 24.0, Color::BLACK.alpha(0.5))
        .transition(motion::panel());
    layer.child(panel)
}

pub(crate) fn floating(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let details = state(app);
    let place = place(cx, details.gets_room.get());
    details.pinned.set(place.pinned);
    if place.pinned {
        let thread = thread.clone();
        return el()
            .key("thread-details-settle")
            .size(1.0, 1.0)
            .on_layout_tx(move |app: &mut App, _, tx| state::settle(app, tx, &thread));
    }
    details.floated.set(true);
    frame(app, cx, thread, place.height)
}

pub(crate) fn inset(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> f32 {
    state(app).gets_room.set(true);
    let is_beside = place(cx, true).pinned && state::is_pinned_open(app, thread);
    if is_beside { WIDTH + GAP + CLEARANCE } else { 0.0 }
}

fn frame(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, height: f32) -> El {
    let followed = thread.clone();
    let content = col()
        .key(format!("thread-details-{}/{}", thread.environment, thread.thread))
        .w_full()
        .on_layout_tx(move |app: &mut App, _, _| {
            if live::followed(app) != Some(&followed) {
                live::follow(app, &followed);
            }
        })
        .child(blocks::blocks(app, cx, thread));
    let scroller = col()
        .key("thread-details-scroll")
        .w_full()
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec::default())
        .scroll_fade(ScrollFade::strength(20.0))
        .child(content);
    let panel = col()
        .key("thread-details-card")
        .w(WIDTH)
        .max_h(height)
        .role("complementary")
        .label(t(app, "Thread details", &[]))
        .child(scroller);
    context_menu(app, MENU, panel, |menu| choices(app, menu))
}

/// The parts of the card, to turn on and off.
pub(crate) fn choices(app: &App, menu: t3_ui::Menu) -> t3_ui::Menu {
    let rows = items::ITEMS.iter().map(|item| {
        let on = items::shows(app, item.id);
        MenuItem::new(t(app, item.label, &[]))
            .checked(on)
            .keep_open()
            .on_select(move |app, tx| items::set(app, tx, item, !on))
    });
    menu.label(t(app, "Show in thread details", &[])).items(rows).separator().item(
        MenuItem::new(t(app, "Reset to default", &[]))
            .disabled(!items::is_changed(app))
            .on_select(items::reset),
    )
}

#[cfg(test)]
mod tests {
    use super::has_room;

    #[test]
    fn the_card_pins_sooner_when_the_conversation_moves_aside() {
        assert!(has_room(1012.0, true) && !has_room(1011.0, true));
        assert!(has_room(1416.0, false) && !has_room(1415.0, false));
    }
}
