//! The card itself. It floats over the conversation, which never moves for it.

use rune::{Cx, El, ScrollFade, ScrollSpec, col, el};
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_ui::{MenuItem, context_menu, motion, surface};

use crate::state::{self, state};
use crate::{blocks, items, live};

const WIDTH: f32 = 280.0;
/// Between the card and the edges of the conversation's column.
const GAP: f32 = 12.0;
/// As wide as the conversation gets.
const LANE: f32 = 768.0;
const HEADER: f32 = 52.0;
const MENU: &str = "thread-details-menu";

/// Whether the card can show without covering any of the conversation.
fn is_clear(width: f32) -> bool {
    width >= LANE + 2.0 * (WIDTH + 2.0 * GAP)
}

/// Fills the overlay slot.
pub(crate) fn overlay(app: &App, cx: &mut Cx<App>) -> El {
    let layer = el().key("thread-details-layer").absolute(0.0, 0.0).w_full().h_full();
    let Route::Thread(thread) = &app.route else { return layer };
    let window = cx.window_size();
    let [x, y, width, _] = cx.layout("thread").unwrap_or([0.0, 0.0, window.0, window.1]);
    state(app).clear.set(is_clear(width));
    if !state::is_open(app, thread) {
        return layer;
    }
    let below = cx.layout("thread-header").map_or(y + HEADER, |[_, y, _, height]| y + height);
    let top = below + GAP;
    let card = frame(app, cx, thread, (window.1 - top - GAP).max(0.0));
    let card =
        surface(app, card, 16.0).absolute(x + width - GAP - WIDTH, top).transition(motion::drop());
    layer.child(card)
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
    use super::is_clear;

    #[test]
    fn the_card_starts_open_only_where_it_covers_nothing() {
        assert!(is_clear(1376.0) && !is_clear(1375.0));
    }
}
