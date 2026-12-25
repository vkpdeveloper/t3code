//! Ready-made movements on top of [`t3_core::motion`], which is re-exported here. All of them
//! answer a change in the view, can be interrupted, and leave an idle window still.

use rune::{Color, El, TextStyle, Transition, Vec2, col, el, text};
use t3_core::App;
pub use t3_core::motion::*;

/// Opens and closes `content` by its own height. Keep calling it with `open` false: the content
/// stays mounted, clipped to nothing and out of reach.
pub fn expand(key: impl Into<String>, open: bool, content: El) -> El {
    col()
        .key(key.into())
        .w_full()
        .animated_height_auto(open, LAYOUT)
        .child(content.disabled(!open).opacity(if open { 1.0 } else { 0.0 }))
}

/// The fill behind the selected item of a list or tab row. Draw it as the first child of the
/// selected item, which must be a positioned box; it slides from the item that had it before.
/// `group` names the list.
pub fn selection(app: &App, group: &str, radius: f32) -> El {
    el().absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .radius(radius)
        .fill(sheer(app.colors.row_highlight, app.colors.canvas))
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

/// Where a popup at `placement` grows from.
pub(crate) fn from_trigger(placement: rune_kit::Placement) -> Transition {
    let (side, align) = placement.split();
    let along = match align {
        rune::Align::Start => 0.0,
        rune::Align::Center => 0.5,
        rune::Align::End => 1.0,
    };
    match side {
        rune::Side::Bottom => popup(along, 0.0),
        rune::Side::Top => popup(along, 1.0),
        rune::Side::Left => popup(1.0, along),
        rune::Side::Right => popup(0.0, along),
    }
}
