//! The pet's right-click menu, drawn in its own window. A clear sheet under it closes it.

use rune::{Cursor, El, ScrollSpec, Tx, col, el, row, text};
use t3_ui::{Icon, font, icon};

use crate::layout::Area;
use crate::mind::{Menu, Mind, Submenu};
use crate::overlay::Pet;
use crate::presence::Care;
use crate::snapshot::Action;
use crate::view::open_this;

const ROW: f32 = 28.0;
const RULE: f32 = 9.0;
const PADDING: f32 = 5.0;
const WIDTH: f32 = 176.0;
const SIZES: [(&str, f32); 3] = [("Small", 0.75), ("Medium", 1.0), ("Large", 1.4)];

enum Item {
    Rule,
    Row { label: String, checked: Option<bool>, does: Does },
}

#[derive(Clone)]
enum Does {
    Opens(Submenu),
    Acts(Action),
    Cares(Care),
    OpensChat,
}

fn items(pet: &Pet, menu: Menu) -> Vec<Item> {
    let item = |label: &'static str, does| Item::Row {
        label: pet.words.t(label, &[]),
        checked: None,
        does,
    };
    if menu.call {
        let call = pet.mind.shown.call.as_ref();
        let stop = call.map(|call| Does::Acts(Action::DismissCall(call.id.clone())));
        return stop.map(|stop| item("Stop Waiting", stop)).into_iter().collect();
    }
    vec![
        item("Switch Pet", Does::Opens(Submenu::Switch)),
        item("Open Chat", Does::OpensChat),
        Item::Rule,
        item("Feed", Does::Cares(Care::Feed)),
        item("Pet", Does::Cares(Care::Stroke)),
        item("Size", Does::Opens(Submenu::Size)),
        Item::Rule,
        item("Hide Pet", Does::Acts(Action::Hide)),
        item("Quit T3 Code", Does::Acts(Action::Quit)),
    ]
}

fn submenu(pet: &Pet, open: Submenu) -> Vec<Item> {
    let shown = &pet.mind.shown;
    match open {
        Submenu::Switch => shown
            .bots
            .iter()
            .map(|(key, label)| Item::Row {
                label: label.clone(),
                checked: Some(*key == shown.key),
                does: Does::Acts(Action::Switch(key.clone())),
            })
            .collect(),
        Submenu::Size => SIZES
            .iter()
            .map(|&(label, scale)| Item::Row {
                label: pet.words.t(label, &[]),
                checked: Some((shown.scale - scale).abs() < 0.01),
                does: Does::Acts(Action::Scale(scale)),
            })
            .collect(),
    }
}

fn height(items: &[Item]) -> f32 {
    let each = items.iter().map(|item| if matches!(item, Item::Rule) { RULE } else { ROW });
    each.sum::<f32>() + 2.0 * PADDING
}

/// The top left of a list that opens at a point, turned over where it would leave the display.
fn fit(area: &Area, [x, y]: [f32; 2], height: f32) -> [f32; 2] {
    let left = if x + WIDTH > area.right { x - WIDTH } else { x };
    let top = if y + height > area.bottom { y - height } else { y };
    [left.max(area.left), top.max(area.top)]
}

pub fn view(pet: &Pet, menu: Menu) -> El {
    let area = &pet.mind.area;
    let own = items(pet, menu);
    let at = fit(area, menu.at, height(&own));
    let close = |pet: &mut Pet, tx: &mut Tx| pet.turn(tx, |mind, _| mind.menu = None);
    let sheet = el()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .hit()
        .on_press(close)
        .on_secondary_press(move |pet: &mut Pet, _, tx| close(pet, tx));
    let second = menu.open.map(|open| {
        let items = submenu(pet, open);
        let index = own.iter().position(
            |item| matches!(item, Item::Row { does: Does::Opens(it), .. } if *it == open),
        );
        let top = at[1] + height(&own[..index.unwrap_or(0)]) - 2.0 * PADDING;
        let right = at[0] + WIDTH + 2.0;
        let left = if right + WIDTH > area.right { at[0] - WIDTH - 2.0 } else { right };
        let tall = height(&items).min(area.bottom - area.top);
        let top = top.min(area.bottom - tall).max(area.top);
        let row = at[1] + height(&own[..index.unwrap_or(0)]) + ROW / 2.0 - PADDING;
        let from = [at[0] + WIDTH / 2.0, row];
        list(pet, items, None, [left, top], from)
            .max_h(tall)
            .scroll(ScrollSpec::default())
            .key(format!("submenu-{}", open as u8))
    });
    el().key("menu")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .child(sheet)
        .child(list(pet, own, menu.open, at, menu.at).key("own"))
        .children(second)
}

/// `from` is the point or row that opened it, which it grows out of.
fn list(
    pet: &Pet,
    items: Vec<Item>,
    open: Option<Submenu>,
    [left, top]: [f32; 2],
    from: [f32; 2],
) -> El {
    let tall = height(&items);
    let origin = [(from[0] - left) / WIDTH, (from[1] - top) / tall].map(|at| at.clamp(0.0, 1.0));
    let rows = items.into_iter().enumerate().map(|(index, item)| match item {
        Item::Rule => {
            let line = el().h(1.0).w_full().fill(pet.colors.overlay_border);
            col().key(index.to_string()).h(RULE).justify_center().child(line)
        }
        Item::Row { label, checked, does } => {
            entry(pet, label, checked, does, open).key(index.to_string())
        }
    });
    pet.raised(8.0)
        .role("menu")
        .absolute(left, top)
        .w(WIDTH)
        .child(col().w_full().padding(PADDING - 1.0).children(rows))
        .transition(t3_ui::motion::popup(origin[0], origin[1]))
}

fn entry(pet: &Pet, label: String, checked: Option<bool>, does: Does, open: Option<Submenu>) -> El {
    let colors = &pet.colors;
    let mark = checked.map(|on| {
        let check = on.then(|| icon(Icon::Check, 14.0).color(colors.text));
        el().w(14.0).children(check)
    });
    let opens = match does {
        Does::Opens(submenu) => Some(submenu),
        _ => None,
    };
    let arrow = opens.map(|_| icon(Icon::ChevronRight, 14.0).color(colors.text_muted));
    let words = text(label).font(font::ROW).color(colors.text).truncate().shrink();
    let row = row()
        .w_full()
        .h(ROW)
        .px(8.0)
        .gap(8.0)
        .radius(4.0)
        .items_center()
        .role("menuitem")
        .cursor(Cursor::Default)
        .hover_fill(colors.text.alpha(0.07))
        .children(mark)
        .child(words)
        .child(el().grow(1.0))
        .children(arrow);
    let row =
        if opens.is_some() && opens == open { row.fill(colors.text.alpha(0.07)) } else { row };
    // Only the first list opens others, so pointing at its other rows closes them.
    let row = match checked {
        Some(_) => row,
        None => row.on_hover_change(move |pet: &mut Pet, over, tx| {
            if over {
                pet.turn(tx, |mind, _| show_submenu(mind, opens));
            }
        }),
    };
    row.on_press(move |pet: &mut Pet, tx: &mut Tx| {
        let does = does.clone();
        pet.turn(tx, |mind, _| match does {
            Does::Opens(submenu) => show_submenu(mind, Some(submenu)),
            Does::Acts(action) => {
                mind.menu = None;
                mind.act(action);
            }
            Does::Cares(care) => {
                mind.menu = None;
                mind.care(care);
            }
            Does::OpensChat => {
                mind.menu = None;
                open_this(mind);
            }
        });
    })
}

fn show_submenu(mind: &mut Mind, open: Option<Submenu>) {
    if let Some(menu) = &mut mind.menu {
        menu.open = open;
    }
}
