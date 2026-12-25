//! The dialog for custom model prices.

use rune::{Cx, El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, MenuItem, font, input, menu, separator,
};

use crate::look::muted;
use crate::price_table::{Draft, Target, alias_cell, field_labels, is_optional, rate_cell};
use crate::prices::{self, ALIAS, Attempt, KEY, MODEL, Outcome, Prices, RATES, Sheet};
use crate::state::{Selection, Usage};

/// Below this the table scrolls sideways.
const TABLE: f32 = 720.0;
const TABLE_KEY: &str = "usage-prices-table";
const MODEL_WIDTH: f32 = 0.22;
const ALIAS_WIDTH: f32 = 0.18;

pub fn dialog(app: &App, cx: &mut Cx<App>) {
    if !t3_ui::is_open(app, KEY) {
        return;
    }
    // What scrolls sideways is only as wide as it is told to be.
    let width = cx.layout_size(TABLE_KEY).map_or(TABLE, |size| size[0].max(TABLE));
    let prices = &app.get::<Usage>().prices;
    let sheet = prices::sheet(app);
    let selected = sheet.selected(&prices.selection);
    let pending = prices.attempt.as_ref().is_some_and(Attempt::is_pending);
    let failed = !pending && prices.attempt.as_ref().is_some_and(Attempt::has_failed);
    let about = t!(
        app,
        "Prices and mappings apply to all past and future usage on the environments you select."
    );
    let dialog = Dialog::new(KEY, t!(app, "Custom model prices")).description(about);
    dialog.width(896.0).locked(pending).build(app, |dialog| {
        let mut dialog = dialog.child(destination(app, &sheet, &prices.selection, pending));
        if selected.is_empty() {
            let nothing = if sheet.targets.is_empty() {
                t!(app, "Connect an environment to set model prices.")
            } else {
                t!(app, "Select an environment to see and change its model prices.")
            };
            let nothing = text(nothing).font(font::BODY).color(app.colors.text_muted);
            dialog = dialog.child(nothing.wrap());
        } else {
            let mut note = t!(
                app,
                "Blank cache rates use the input price. Enter 0 for free tokens. A mapped model’s usage counts as the model it maps to."
            );
            if selected.len() > 1 {
                note.push(' ');
                note.push_str(&t!(
                    app,
                    "Mixed cells keep each environment’s rate until you edit them."
                ));
            }
            dialog = dialog
                .child(table(app, &sheet, &selected, prices, pending || failed, width))
                .child(muted(app, note).wrap());
        }
        if let Some(attempt) = &prices.attempt {
            dialog = dialog.child(outcomes(app, attempt));
        }
        if sheet.has_changes {
            let place = destination_label(app, &selected);
            let place = t!(app, "Changes apply to {destination}", destination = place);
            let label = match failed {
                true => t!(app, "Discard pending changes"),
                false => t!(app, "Discard changes"),
            };
            dialog = dialog.footer_lead(muted(app, place)).action(
                Button::new(label)
                    .key("usage-prices-discard")
                    .ghost()
                    .disabled(pending)
                    .on_press(prices::discard),
            );
        }
        let blocked = !sheet.has_changes
            || !sheet.errors.is_empty()
            || !sheet.unpriced.is_empty()
            || selected.is_empty();
        let label = match () {
            () if pending => t!(app, "Saving…"),
            () if failed => t!(app, "Retry failed saves"),
            () => t!(app, "Save changes"),
        };
        dialog.action(
            Button::new(label)
                .key("usage-prices-save")
                .primary()
                .disabled(pending || (!failed && blocked))
                .on_press(prices::save),
        )
    });
}

fn destination_label(app: &App, selected: &[&Target]) -> String {
    match selected {
        [only] => only.label.clone(),
        several => t!(
            app,
            "{count, plural, one {{count} environments} other {{count} environments}}",
            count = several.len() as i64
        ),
    }
}

fn destination(app: &App, sheet: &Sheet, selection: &Selection, pending: bool) -> El {
    let c = &app.colors;
    let label = match selection {
        None => t!(app, "All environments"),
        Some(_) => destination_label(app, &sheet.selected(selection)),
    };
    let trigger = Button::new(label)
        .key("usage-prices-apply")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .chevron()
        .disabled(pending || sheet.destination_locked)
        .build(app);
    let choice = menu(app, "usage-prices-environments", trigger, |menu| {
        let all = MenuItem::new(t!(app, "All environments")).key("all");
        let each = sheet.targets.iter().map(|target| {
            let environment = target.environment.clone();
            let on = selection.as_ref().is_none_or(|chosen| chosen.contains(&environment));
            let mut item = MenuItem::new(target.label.clone()).key(target.environment.to_string());
            if let Some(why) = &target.unavailable {
                item = item.detail(why.clone());
            }
            item.checked(on)
                .keep_open()
                .on_select(move |app, tx| prices::choose(app, tx, Some(&environment)))
        });
        menu.item(
            all.checked(selection.is_none())
                .keep_open()
                .on_select(|app, tx| prices::choose(app, tx, None)),
        )
        .separator()
        .items(each)
    });
    row()
        .w_full()
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(
            row()
                .items_center()
                .gap(8.0)
                .child(text(t!(app, "Apply to")).font(font::BODY_MEDIUM).color(c.text))
                .child(choice),
        )
        .child(muted(app, t!(app, "USD / million tokens")))
}

fn outcomes(app: &App, attempt: &Attempt) -> El {
    let c = &app.colors;
    let lines = attempt.destinations.iter().map(|(environment, label, outcome)| {
        let (said, color) = match outcome {
            Outcome::Saving => (t!(app, "Saving…"), c.text_muted),
            Outcome::Saved => (t!(app, "Saved"), c.text_muted),
            Outcome::Failed(why) => (t!(app, "Not saved · {error}", error = why.clone()), c.error),
        };
        row()
            .key(environment.to_string())
            .w_full()
            .gap(12.0)
            .justify_between()
            .child(muted(app, label.clone()).truncate().shrink())
            .child(text(said).font(font::SMALL).color(color).wrap().shrink())
    });
    col().key("outcomes").w_full().gap(4.0).role("status").children(lines)
}

/// One line of the table: its columns are the same width in every row.
fn line(model: El, alias: El, rest: Vec<El>, button: El) -> El {
    let cell = |content: El| content.min_w(0.0);
    row()
        .w_full()
        .px(8.0)
        .gap(8.0)
        .child(cell(model).w_frac(MODEL_WIDTH))
        .child(cell(alias).w_frac(ALIAS_WIDTH))
        .children(rest.into_iter().map(|rate| cell(rate).grow(1.0).flex_basis(0.0)))
        .child(row().w(24.0).justify_end().child(button))
}

fn table(
    app: &App,
    sheet: &Sheet,
    selected: &[&Target],
    prices: &Prices,
    locked: bool,
    width: f32,
) -> El {
    let c = &app.colors;
    let title = |label: String| {
        let label = text(label).font(font::SMALL_MEDIUM).color(c.text_muted);
        row().h(36.0).items_center().child(label)
    };
    let add = Button::icon(Icon::Plus, t!(app, "Add model price"))
        .key("usage-prices-add")
        .ghost()
        .size(ButtonSize::Tiny)
        .disabled(locked)
        .on_press(prices::add_row)
        .build(app);
    let header = line(
        title(t!(app, "Model ID")),
        title(t!(app, "Map to")),
        field_labels(&tr(app)).map(title).into(),
        row().h(36.0).items_center().child(add),
    );
    let mut table = col().w(width).child(header);
    if sheet.rows.is_empty() {
        let nothing = if selected.iter().any(|target| target.prices.is_none()) {
            t!(app, "Some environment prices are unavailable.")
        } else {
            t!(app, "No custom prices or mappings. Add a row to set one.")
        };
        let nothing = text(nothing).font(font::BODY).color(c.text_muted);
        table = table
            .child(separator(app))
            .child(row().w_full().py(32.0).justify_center().child(nothing));
    }
    for row in &sheet.rows {
        let id = row.id.clone();
        let line = editable(app, sheet, selected, prices, row, locked);
        table = table.child(
            col()
                .key(row.id.clone())
                .w_full()
                .child(separator(app))
                .child(line)
                .on_focus_within_change(move |app: &mut App, inside, tx: &mut Tx| {
                    let editing = &mut app.get_mut::<Usage>().prices.editing;
                    if inside {
                        *editing = Some(id.clone());
                    } else if editing.as_ref() == Some(&id) {
                        *editing = None;
                    }
                    tx.animated();
                }),
        );
    }
    let table = el().key(TABLE_KEY).w_full().scroll_x().child(table);
    col().w_full().radius(8.0).border(1.0, c.border).clip_rounded(8.0).child(table)
}

fn editable(
    app: &App,
    sheet: &Sheet,
    selected: &[&Target],
    prices: &Prices,
    draft: &Draft,
    locked: bool,
) -> El {
    let c = &app.colors;
    let translator = tr(app);
    let error = sheet.errors.get(&draft.id).filter(|error| {
        let editing = prices.editing.as_ref() == Some(&draft.id);
        !sheet.unpriced.contains(&draft.id) && !(error.incomplete && editing)
    });
    let model = match draft.model.as_str() {
        "" => t!(app, "new model"),
        model => model.to_owned(),
    };
    let field = |place: usize, label: String, placeholder: String| {
        let (key, changed) = ((draft.id.clone(), place), draft.id.clone());
        let blank = rune::TextEdit::default();
        let edit = prices.fields.get(&key).unwrap_or(&blank);
        input(edit, label, FieldSize::Compact)
            .placeholder(placeholder)
            .disabled(locked)
            .on_edit_opt(move |app: &mut App| app.get_mut::<Usage>().prices.fields.get_mut(&key))
            .on_change(move |app: &mut App, tx: &mut Tx| {
                prices::typed(app, tx, &changed, place);
            })
    };
    let muted_line = |content: String| {
        text(content).font(font::SMALL).color(c.text_muted).wrap_anywhere().py(6.0)
    };
    let name = if draft.is_new {
        field(MODEL, t!(app, "New model ID"), t!(app, "Model ID"))
            .invalid(error.is_some())
            .build(&app.kit)
    } else {
        let color = if draft.removed { c.text_muted } else { c.text };
        let name = text(draft.model.clone()).font(font::SMALL).color(color).wrap_anywhere();
        let name = if draft.removed { name.strike(0, draft.model.len(), None) } else { name };
        name.py(6.0)
    };
    let error = error.map(|error| {
        let error = text(error.message.clone()).font(font::SMALL).color(c.error);
        error.key("error").role("alert").wrap()
    });
    let name = col().gap(4.0).child(name).children(error);

    let mapping = alias_cell(&translator, selected, &draft.model);
    let mapped = draft.alias.as_ref().unwrap_or(&mapping.value).trim().to_owned();
    let (alias, rates) = if draft.removed {
        (muted_line(t!(app, "Automatic pricing after saving")), vec![el()])
    } else {
        let hint = if draft.is_new { t!(app, "Optional") } else { mapping.placeholder };
        let label = t!(app, "Map {model} to model", model = model.clone());
        let alias = field(ALIAS, label, hint).build(&app.kit);
        let rates = if mapped.is_empty() {
            let labels = field_labels(&translator).into_iter().enumerate();
            let rate = |(at, label): (usize, String)| {
                let hint = match draft.is_new {
                    false => rate_cell(&translator, selected, &draft.model, at).placeholder,
                    true if is_optional(at) => t!(app, "Input rate"),
                    true => "0.00".to_owned(),
                };
                let label =
                    t!(app, "{field} price for {model}", field = label, model = model.clone());
                field(RATES + at, label, hint).text_style(font::MONO).build(&app.kit)
            };
            labels.map(rate).collect()
        } else {
            vec![muted_line(t!(app, "Counted as {alias}", alias = mapped))]
        };
        (alias, rates)
    };

    let (glyph, label, help) = match () {
        () if draft.is_new => (Icon::X, t!(app, "Remove new model"), t!(app, "Remove row")),
        () if draft.removed => (
            Icon::RotateCcw,
            t!(app, "Undo reset for {model}", model = model),
            t!(app, "Undo reset"),
        ),
        () => (
            Icon::RotateCcw,
            t!(app, "Reset price for {model} to automatic", model = model),
            t!(app, "Reset to automatic"),
        ),
    };
    let target = draft.clone();
    let reset = Button::icon(glyph, label)
        .key(format!("price-{}-reset", draft.id))
        .ghost()
        .size(ButtonSize::Tiny)
        .tooltip(help)
        .disabled(locked)
        .on_press(move |app, tx| prices::reset_row(app, tx, target.clone()))
        .build(app);
    line(name, alias, rates, row().h(28.0).items_center().child(reset)).py(8.0).items_start()
}
