//! Asking before themes are removed.

use std::sync::Arc;

use rune::{Cursor, El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, Confirm, Dialog, Toggle, close, confirm, font, open};

use crate::page::Page;
use crate::theme::{Appearance, Theme};
use crate::{library, preview};

const DIALOG: &str = "remove-themes";

/// The variants of a collection to choose from, and the ids chosen.
#[derive(Default)]
pub(crate) struct Removal {
    themes: Vec<Arc<Theme>>,
    chosen: Vec<String>,
}

pub(crate) fn ask(app: &mut App, tx: &mut Tx, themes: Vec<Arc<Theme>>) {
    if let [theme] = &themes[..] {
        let id = theme.id.clone();
        let label = [("label", theme.label.as_str().into())];
        let question = Confirm::new(t(app, "Remove “{label}”?", &label))
            .body(t(app, "You can bring it back anytime by importing its JSON file.", &[]))
            .action(t(app, "Remove theme", &[]))
            .cancel_label(t(app, "Cancel", &[]))
            .danger()
            .on_confirm(move |app, tx| library::remove(app, tx, std::slice::from_ref(&id)));
        confirm(app, tx, question);
        return;
    }
    app.get_mut::<Page>().removal = Removal { themes, chosen: Vec::new() };
    open(app, tx, DIALOG);
}

pub(crate) fn dialog(app: &App) {
    let Removal { themes, chosen } = &app.get::<Page>().removal;
    let Some(collection) = themes.first().and_then(|theme| theme.collection.as_ref()) else {
        return;
    };
    let title = [("collection", collection.label.as_str().into())];
    let title = t(app, "Remove themes from “{collection}”?", &title);
    let about = "Select the variants you want to remove. You can restore them by importing the extension again.";
    Dialog::new(DIALOG, title).alert().description(t(app, about, &[])).build(app, |dialog| {
        let tiles = el().w_full().equal_columns(2).gap(8.0);
        let tiles = tiles.children(themes.iter().map(|theme| tile(app, theme, chosen)));
        let count = chosen.len();
        let action = match count {
            0 => t(app, "Remove selected", &[]),
            _ => t(app, "Remove selected ({count})", &[("count", count.into())]),
        };
        let remove = Button::new(action).key("remove-themes-confirm").danger().disabled(count == 0);
        dialog.child(tiles).cancel(t(app, "Cancel", &[])).action(remove.on_press(|app, tx| {
            let chosen = std::mem::take(&mut app.get_mut::<Page>().removal.chosen);
            library::remove(app, tx, &chosen);
            close(app, tx, DIALOG);
        }))
    });
}

fn tile(app: &App, theme: &Arc<Theme>, chosen: &[String]) -> El {
    let c = &app.colors;
    let on = chosen.contains(&theme.id);
    let id = theme.id.clone();
    let toggle = move |app: &mut App, tx: &mut Tx| {
        let chosen = &mut app.get_mut::<Page>().removal.chosen;
        match chosen.iter().position(|chosen| *chosen == id) {
            Some(at) => drop(chosen.remove(at)),
            None => chosen.push(id.clone()),
        }
        tx.animated();
    };
    let circles = Appearance::BOTH.into_iter().filter_map(|appearance| {
        Some(preview::circle(theme.colors_for(appearance)?, appearance, 42.0))
    });
    let check = Toggle::new(format!("remove-check-{}", theme.id), theme.label.clone(), on);
    let check = check.hide_label().checkbox(app).focusable(false).a11y_hidden().inert();
    col()
        .key(format!("remove-{}", theme.id))
        .min_w(0.0)
        .h(112.0)
        .padding(12.0)
        .gap(8.0)
        .center()
        .radius(8.0)
        .fill(if on { c.accent.alpha(0.12) } else { c.raised.alpha(0.5) })
        .border(1.0, if on { c.focus } else { c.hairline })
        .hover(c.row_hover)
        .cursor(Cursor::Pointer)
        .role("checkbox")
        .label(theme.label.clone())
        .checked(on)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(toggle)
        .child(row().gap(6.0).children(circles))
        .child(
            text(theme.label.clone()).font(font::ROW_MEDIUM).color(c.text).truncate().max_w_full(),
        )
        .child(el().pin(None, Some(8.0), Some(8.0), None).child(check))
}
