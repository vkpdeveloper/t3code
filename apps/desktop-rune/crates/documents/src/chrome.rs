//! What every viewer has around its page: the bar above it, notices, and the states before a
//! file can be shown.

use rune::{Align, El, TextEdit, Tx, col, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, font, icon};

use crate::state::{self, Id};

fn centered(app: &App) -> El {
    col().w_full().grow(1.0).min_h(0.0).center().padding(24.0).fill(app.colors.canvas)
}

pub fn loading(app: &App) -> El {
    centered(app).key("loading").child(t3_ui::busy_mark(app, 16.0).label(t(
        app,
        "Loading file",
        &[],
    )))
}

pub fn failure(app: &App, message: &str) -> El {
    let line = text(t(app, message, &[]))
        .font(font::ROW)
        .color(app.colors.text)
        .wrap()
        .align(Align::Center)
        .role("alert");
    centered(app).key("failure").child(
        col()
            .max_w(420.0)
            .gap(8.0)
            .items_center()
            .child(icon(Icon::TriangleAlert, 20.0).color(app.colors.attention))
            .child(line),
    )
}

pub fn empty(app: &App, message: &str) -> El {
    let line = text(t(app, message, &[])).font(font::SMALL).color(app.colors.text_muted);
    centered(app).key("empty").child(line)
}

pub fn password(app: &App, id: Id, edit: &TextEdit, wrong: bool, busy: bool) -> El {
    let label = t(app, "File password", &[]);
    let ask =
        if wrong { "Incorrect password. Try again." } else { "This file requires a password." };
    let ink = if wrong { app.colors.error } else { app.colors.text_muted };
    let field = t3_ui::input(edit, label.clone(), FieldSize::Sm)
        .placeholder(label)
        .secure()
        .autofocus()
        .on_edit(move |app: &mut App| state::password_mut(app, id))
        .on_submit(move |app: &mut App, _: &mut Tx| state::unlock(app, id))
        .build(&app.kit);
    let unlock = Button::new(t(app, "Unlock", &[]))
        .key("unlock")
        .size(ButtonSize::Sm)
        .busy(busy)
        .disabled(edit.text.is_empty())
        .on_press(move |app, _| state::unlock(app, id));
    let form = col()
        .w(280.0)
        .gap(12.0)
        .child(text(t(app, ask, &[])).font(font::SMALL).color(ink).wrap())
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(row().grow(1.0).shrink().child(field))
                .child(unlock.build(app)),
        );
    centered(app).key("password").child(form)
}

/// The bar above a page: 40 high with a hairline under it.
pub fn bar(app: &App) -> El {
    row()
        .key("bar")
        .w_full()
        .min_h(40.0)
        .px(12.0)
        .gap(4.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], app.colors.hairline)
}

/// Counts and sizes, in figures that do not shift as they change.
pub fn status(app: &App, line: impl Into<String>) -> El {
    text(line.into())
        .font(font::SMALL.features("'tnum' 1"))
        .color(app.colors.text_muted)
        .truncate()
        .shrink()
        .role("status")
}

pub fn notice(app: &App, line: &str) -> El {
    row()
        .key("notice")
        .w_full()
        .px(12.0)
        .py(6.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], app.colors.hairline)
        .child(icon(Icon::TriangleAlert, 14.0).color(app.colors.attention))
        .child(
            text(t(app, line, &[])).font(font::SMALL).color(app.colors.text_muted).wrap().shrink(),
        )
}

pub fn tool(
    app: &App,
    icon: Icon,
    label: &str,
    enabled: bool,
    press: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let label = t(app, label, &[]);
    Button::icon(icon, label.clone())
        .key(label.clone())
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .tooltip(label)
        .disabled(!enabled)
        .on_press(press)
        .build(app)
}

pub fn size(app: &App, bytes: usize) -> String {
    match bytes {
        0 => t(app, "0 bytes", &[]),
        _ => t3_prefs::tr(app).bytes(bytes as u64),
    }
}

/// `1 row` or `1,204 rows`, from the two forms the translations know.
pub fn count(app: &App, one: &str, many: &str, count: usize) -> String {
    let number = t3_prefs::tr(app).count(count as i64);
    t(app, if count == 1 { one } else { many }, &[("count", number.as_str().into())])
}
