//! The numbered steps at the top of a dialog that asks for things one after another.

use std::rc::Rc;

use rune::{Cursor, El, Tx, col, el, row, text};
use t3_core::App;
use t3_ui::{Icon, font, icon};

pub struct Step {
    pub label: String,
    /// What was chosen in it, shown once it is done.
    pub summary: Option<String>,
    pub disabled: bool,
}

pub fn steps(
    app: &App,
    key: &str,
    all: Vec<Step>,
    current: usize,
    go: impl Fn(&mut App, &mut Tx, usize) + 'static,
) -> El {
    let c = &app.colors;
    let go = Rc::new(go);
    let mut line = row().key(format!("{key}-steps")).w_full().gap(8.0);
    for (index, step) in all.into_iter().enumerate() {
        let (is_now, is_done) = (index == current, index < current);
        let (fill, ink) = if is_now { (c.accent, c.canvas) } else { (c.raised, c.text_muted) };
        let number = if is_done {
            icon(Icon::Check, 12.0).color(ink)
        } else {
            text((index + 1).to_string()).font(font::TINY_MEDIUM).color(ink)
        };
        let number = row().w(20.0).h(20.0).center().radius(10.0).fill(fill).child(number);
        let color = if is_now { c.text_strong } else { c.text_muted };
        let summary = step.summary.filter(|_| is_done);
        let words = col()
            .grow(1.0)
            .w(0.0)
            .child(text(step.label.as_str()).font(font::SMALL_MEDIUM).color(color).truncate())
            .children(
                summary
                    .map(|summary| text(summary).font(font::TINY).color(c.text_muted).truncate()),
            );
        let go = go.clone();
        let item = row()
            .key(format!("{key}-step-{index}"))
            .grow(1.0)
            .w(0.0)
            .h(40.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(8.0)
            .role("button")
            .label(step.label)
            .child(number)
            .child(words);
        let item = if step.disabled || is_now {
            item
        } else {
            item.hover_fill(c.row_hover)
                .focusable(true)
                .focus_ring(1.5, 0.0, c.focus)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .on_press(move |app: &mut App, tx: &mut Tx| go(app, tx, index))
        };
        line = line.child(item);
    }
    el().w_full().child(line)
}
