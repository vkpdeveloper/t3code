//! Ready-made movements on top of [`t3_core::motion`], which is re-exported here. All of them
//! answer a change in the view, can be interrupted, and leave an idle window still.

use rune::{Align, Color, Cx, El, Live, Side, TextStyle, Transition, Vec2, col, el, memo, text};
use t3_core::App;
pub use t3_core::motion::*;

use crate::state::Ui;

/// Opens and closes `content` by its own height. Keep calling it with `open` false: the content
/// stays mounted, clipped to nothing and out of reach.
pub fn expand(key: impl Into<String>, open: bool, content: El) -> El {
    col()
        .key(key.into())
        .w_full()
        .animated_height_auto(open, LAYOUT)
        .child(content.disabled(!open).opacity(if open { 1.0 } else { 0.0 }))
}

/// Like [`expand`], for a part that comes and goes together with others around it: `content` may
/// be gone once it is closed. Opening, it stands on its lower edge, so it uncovers upwards.
/// `key` names one place of the whole window.
///
/// `El::animated_height_auto` would stay open there. It forgets to close when a second commit
/// lands before the next frame, which measuring something new next to it causes.
pub fn opening(
    app: &App,
    cx: &Cx<App>,
    key: impl Into<String>,
    open: bool,
    content: impl IntoIterator<Item = El>,
) -> El {
    let key = key.into();
    let inner = format!("{key}-content");
    let measured = cx.layout_size(&inner).map(|[_, height]| height);
    let content = col().key(inner).w_full().shrink_by(0.0).children(content);
    let part = col().key(key.clone()).w_full().child(content).on_unmount({
        let key = key.clone();
        move |app: &mut App, tx: &mut rune::Tx| {
            app.get_mut::<Ui>().openings.get_mut().remove(&key);
            tx.live_only();
        }
    });
    // Closing, the lower edge would take along what fades out.
    let part = if open { part.justify_end() } else { part };
    let mut heights = app.get::<Ui>().openings.borrow_mut();
    if measured.is_none() {
        // Not on screen before, so it starts out as it is.
        heights.remove(&key);
    }
    let Some(height) = (if open { measured } else { Some(0.0) }) else { return part };
    let live = heights.entry(key).or_insert_with(|| Live::new(height));
    live.set(height);
    part.live_height(live.smooth(LAYOUT)).clip_y()
}

/// The fill behind the selected item of a list or tab row. Draw it as the first child of the
/// selected item, which must be a positioned box; it slides from the item that had it before.
/// `group` names the list.
pub fn selection(app: &App, group: &str, radius: f32) -> El {
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(radius)
        .fill(app.colors.accent_soft())
        .matched(format!("{group}-selection"))
        .matched_motion(CONTROL)
        .matched_in_place()
        .a11y_hidden()
}

/// The most see-through colour that looks like `wanted` over `ground`. Colours are blended as the
/// screen's own values, not as light, so they are worked out that way too.
pub fn sheer(wanted: Color, ground: Color) -> Color {
    let (wanted, ground) = (wanted.premul_srgb(1.0), ground.premul_srgb(1.0));
    let channels = [0, 1, 2].map(|at| (wanted[at], ground[at]));
    let need = |(wanted, ground): (f32, f32)| {
        let room = if wanted > ground { 1.0 - ground } else { ground };
        if wanted == ground { 0.0 } else { (wanted - ground).abs() / room }
    };
    let alpha = channels.map(need).into_iter().fold(0.0, f32::max);
    let unmix = |(wanted, ground): (f32, f32)| {
        let ink = if alpha == 0.0 { wanted } else { ground + (wanted - ground) / alpha };
        (ink * 255.0).round() as u8
    };
    let [r, g, b] = channels.map(unmix);
    Color::srgb_u8(r, g, b).alpha(alpha)
}

/// A row that rises in when added and fades when removed, while its neighbours make room. `index`
/// staggers rows that arrive together; pass 0 for one on its own. Rows need stable keys.
pub fn list_item(content: El, index: usize) -> El {
    content.transition(rise()).enter_delay(stagger(index)).animate_layout()
}

/// Text that crossfades in place when it changes: "Copy" to "Copied".
pub fn label(value: impl Into<String>, style: TextStyle, color: Color) -> El {
    let value = value.into();
    el().child(text(value.clone()).key(value).font(style).color(color).transition(swap()))
}

/// A number whose digits roll to the next value. `key` stays the same while the value changes.
pub fn number(
    app: &App,
    key: impl Into<String>,
    value: impl std::fmt::Display,
    style: TextStyle,
    color: Color,
) -> El {
    let style = style.features("'tnum' 1");
    rune_kit::RollingText::new(key, value.to_string()).font(style).color(color).build(&app.kit)
}

/// Hidden until the pointer is over the enclosing `.hover_group()` or the keyboard is inside it.
pub fn reveal_on_hover(content: El, group_key: impl Into<std::rc::Rc<str>>) -> El {
    content.group_opacity(0.0, 1.0).group_focus_within(group_key)
}

/// A mark popping in from its centre: a check in a box, a badge on an icon.
pub fn pop() -> Transition {
    Transition::opacity()
        .combined(Transition::scale_anchor(0.6, Vec2::new(0.5, 0.5)))
        .springs(OVERLAY)
}

/// Lets a placed popup grow out of what opened it: the button, row or point it is anchored to.
/// Its placement does not say where that is, because a popup moves over to stay in the window.
pub fn grow_from_anchor(popup_panel: El) -> El {
    let anchor = popup_panel.cold.rare_get().and_then(|rare| rare.above.as_ref());
    let Some(anchor) = anchor.filter(|anchor| !anchor.backdrop) else {
        return popup_panel.transition(popup(0.5, 0.5));
    };
    let [x, y] = popup_panel
        .key
        .as_deref()
        .and_then(|key| origin(key, &anchor.key))
        .unwrap_or_else(|| toward(anchor.side, anchor.align));
    popup_panel.transition(popup(x, y))
}

/// The point of the popup `panel` nearest to the middle of `anchor`, from 0 to 1 on each axis, once
/// both are laid out. Rune builds the view again with it before the popup is first drawn.
pub fn origin(panel: &str, anchor: &str) -> Option<[f32; 2]> {
    let [x, y, w, h] = memo::window_layout(panel)?;
    let [left, top, width, height] = memo::window_layout(anchor)?;
    let along = |from: f32, length: f32, middle: f32| {
        if length > 0.0 { ((middle - from) / length).clamp(0.0, 1.0) } else { 0.5 }
    };
    Some([along(x, w, left + width / 2.0), along(y, h, top + height / 2.0)])
}

fn toward(side: Side, align: Align) -> [f32; 2] {
    let along = match align {
        Align::Start => 0.0,
        Align::Center => 0.5,
        Align::End => 1.0,
    };
    match side {
        Side::Bottom => [along, 0.0],
        Side::Top => [along, 1.0],
        Side::Left => [1.0, along],
        Side::Right => [0.0, along],
    }
}
