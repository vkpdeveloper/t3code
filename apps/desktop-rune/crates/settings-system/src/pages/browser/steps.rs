//! What the two setup dialogs share: a machine to set up, and steps that are done or to do.

use rune::{El, Tx, col, icon, row, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, Select, font};

/// A machine and its name.
pub type Machine = (EnvironmentId, String);

/// Shown only with more than one machine; each has its own permissions.
pub fn machines(
    app: &App,
    key: &str,
    machines: &[Machine],
    chosen: &EnvironmentId,
    choose: impl Fn(&mut App, &str, &mut Tx) + 'static,
) -> Option<El> {
    if machines.len() < 2 {
        return None;
    }
    let mut select = Select::new(key, t(app, "Machine", &[]))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .current(&**chosen);
    for (id, name) in machines {
        select = select.option(&**id, name);
    }
    Some(select.on_change(choose).build(app))
}

/// One step: done, or what the person does next.
pub fn step(
    app: &App,
    title: String,
    detail: Option<String>,
    done: Option<String>,
    buttons: Vec<Button>,
) -> El {
    let c = &app.colors;
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(title).font(font::BODY_MEDIUM).color(c.text).wrap())
        .children(detail.map(|it| {
            text(it).font(font::SMALL).color(c.text_muted).wrap().selectable(true).w_full()
        }));
    let side = match done {
        Some(done) => row()
            .gap(6.0)
            .items_center()
            .role("status")
            .child(icon(Icon::CircleCheck.glyph(), 16.0).color(c.success))
            .child(text(done).font(font::SMALL).color(c.text_muted)),
        None => row()
            .gap(6.0)
            .items_center()
            .children(buttons.into_iter().map(|button| button.size(ButtonSize::Xs).build(app))),
    };
    row().w_full().min_h(52.0).px(12.0).py(10.0).gap(16.0).items_center().child(words).child(side)
}

/// The steps in one card with lines between them.
pub fn list(app: &App, steps: Vec<El>) -> El {
    crate::pages::untitled(app, steps)
}

pub fn warning(app: &App, words: String) -> El {
    let c = &app.colors;
    row()
        .w_full()
        .gap(8.0)
        .items_start()
        .role("status")
        .child(icon(Icon::TriangleAlert.glyph(), 16.0).color(c.attention))
        .child(text(words).font(font::SMALL).color(c.text).wrap().grow(1.0).w(0.0))
}
