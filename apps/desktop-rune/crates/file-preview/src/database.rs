//! The tables in a SQLite file.

use rune::{El, ScrollSpec, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_ui::{FieldSize, Icon, Select, font};

use crate::asset;
use crate::header::tool;
use crate::sqlite::{self, Cell, PAGE};
use crate::state::{Database, FileKey, Files};
use crate::states;

const NARROWEST: f32 = 128.0;
const WIDEST: f32 = 320.0;

fn turn(app: &mut App, key: &FileKey, table: usize, page: u64) {
    let Some(view) = app.get_mut::<Files>().database_mut(key) else { return };
    let Some(name) = view.tables.get(table).map(|table| table.name.clone()) else { return };
    (view.table, view.page) = (table, page);
    (view.busy, view.error) = (true, None);
    let (bytes, key) = (view.bytes.clone(), key.clone());
    let work = move || sqlite::rows(&bytes, &name, page);
    asset::run(app, work, move |app, _, rows| {
        let missing = t(app, "This table is unavailable.", &[]);
        let Some(view) = app.get_mut::<Files>().database_mut(&key) else { return };
        if (view.table, view.page) != (table, page) {
            return;
        }
        view.busy = false;
        match rows {
            Ok(rows) => view.rows = Some(rows),
            Err(_) => (view.rows, view.error) = (None, Some(missing)),
        }
    });
}

pub fn view(app: &App, key: &FileKey, view: &Database) -> El {
    let page = col().w_full().grow(1.0).min_h(0.0);
    let Some(table) = view.tables.get(view.table) else {
        return page.child(said(app, "This database has no readable tables."));
    };
    let c = &app.colors;
    let line = || el().w_full().h(1.0).fill(c.hairline);
    let quiet = |label: String| text(label).font(font::SMALL).color(c.text_muted);
    let format = tr(app);
    let rows_label = |count: u64| {
        let (count, formatted) = (count as i64, format.count(count as i64));
        let label = "{count, plural, one {{formatted} row} other {{formatted} rows}}";
        t!(app, label, count = count, formatted = formatted)
    };
    let columns = match &view.rows {
        Some(rows) => {
            let count = rows.columns.len() as i64;
            let label = "{count, plural, one {{formatted} column} other {{formatted} columns}}";
            t!(app, label, count = count, formatted = format.count(count))
        }
        None => t(app, "… columns", &[]),
    };
    let size = format.bytes(view.bytes.len() as u64);
    let summary = format!("{} · {columns} · {size}", rows_label(table.count));
    let limits =
        "Read-only. Up to 50 columns and 1,024 characters per cell. Blob contents are omitted.";
    let strip = |content: El| el().w_full().px(12.0).py(8.0).child(content);
    let page = page
        .child(bar(app, key, view, rows_label))
        .child(line())
        .child(strip(quiet(summary)))
        .child(line())
        .child(strip(quiet(t(app, limits, &[])).wrap()))
        .child(line());
    if let Some(error) = &view.error {
        return page.child(states::failure(app, key, error.clone(), false));
    }
    let Some(rows) = &view.rows else { return page.child(states::loading(app)) };
    if rows.rows.is_empty() {
        return page.child(said(app, "This table is empty."));
    }
    page.child(grid(app, key, view, rows))
}

fn said(app: &App, message: &str) -> El {
    let message = text(t(app, message, &[])).font(font::SMALL).color(app.colors.text_muted);
    el().w_full().padding(24.0).child(message.wrap())
}

fn bar(app: &App, key: &FileKey, view: &Database, rows_label: impl Fn(u64) -> String) -> El {
    let table = &view.tables[view.table];
    let format = tr(app);
    let shown = if table.count == 0 {
        t(app, "0 rows", &[])
    } else {
        let start = view.page * PAGE + 1;
        let end = table.count.min((view.page + 1) * PAGE);
        t!(
            app,
            "{start}–{end} of {total}",
            start = format.count(start as i64),
            end = format.count(end as i64),
            total = format.count(table.count as i64)
        )
    };
    let of = key.clone();
    let mut select = Select::new(
        format!("{}:table", key.id()),
        t_in(app, "noun, database table picker", "Table", &[]),
    )
    .size(FieldSize::Sm)
    .fill_width()
    .current(view.table.to_string())
    .on_change(move |app, id, _| {
        if let Ok(table) = id.parse() {
            turn(app, &of, table, 0);
        }
    });
    for (at, table) in view.tables.iter().enumerate() {
        let label = format!("{} ({})", table.name, rows_label(table.count));
        select = select.option(at.to_string(), label);
    }
    let step = |id, mark, label, page: Option<u64>| {
        let (of, table) = (key.clone(), view.table);
        tool(id, mark, t(app, label, &[]))
            .disabled(page.is_none() || view.busy)
            .on_press(move |app, _| {
                if let Some(page) = page {
                    turn(app, &of, table, page);
                }
            })
            .build(app)
    };
    let next = ((view.page + 1) * PAGE < table.count).then_some(view.page + 1);
    row()
        .w_full()
        .h(39.0)
        .gap(8.0)
        .px(12.0)
        .items_center()
        .child(el().grow(1.0).shrink().child(select.build(app)))
        .child(step("before", Icon::ChevronLeft, "Previous rows", view.page.checked_sub(1)))
        .child(text(shown).font(font::SMALL).color(app.colors.text).font_features([(*b"tnum", 1)]))
        .child(step("after", Icon::ChevronRight, "Next rows", next))
}

fn shown(app: &App, cell: &Cell) -> String {
    match cell {
        Cell::Text(text) => text.clone(),
        Cell::Blob(size) => {
            let label = "{count, plural, one {[blob: {count} byte]} other {[blob: {count} bytes]}}";
            t!(app, label, count = *size as i64)
        }
    }
}

/// As wide as the longest text in the column asks for, within limits.
fn width(rows: &sqlite::Rows, column: usize) -> f32 {
    let cells = rows.rows.iter().filter_map(|row| row.get(column)).map(|cell| match cell {
        Cell::Text(text) => text.chars().count(),
        Cell::Blob(_) => 18,
    });
    let longest = cells.chain([rows.columns[column].chars().count()]).max().unwrap_or(0);
    (longest as f32 * 7.0 + 25.0).clamp(NARROWEST, WIDEST)
}

fn grid(app: &App, key: &FileKey, view: &Database, rows: &sqlite::Rows) -> El {
    let c = &app.colors;
    let widths: Vec<f32> = (0..rows.columns.len()).map(|column| width(rows, column)).collect();
    let line = |cells: Vec<El>| {
        let mut line = row().items_stretch();
        for (cell, width) in cells.into_iter().zip(&widths) {
            let cell = el().w(*width - 1.0).px(12.0).py(7.0).child(cell);
            line = line.child(cell).child(el().w(1.0).h_full().fill(c.hairline));
        }
        col().child(line).child(el().w_full().h(1.0).fill(c.hairline))
    };
    let head = rows
        .columns
        .iter()
        .map(|name| text(name.clone()).font(font::SMALL_MEDIUM).color(c.text).truncate());
    let head = line(head.collect());
    let body = rows.rows.iter().enumerate().map(|(at, row)| {
        let cells = row.iter().map(|cell| {
            let ink = if matches!(cell, Cell::Blob(_)) { c.text_muted } else { c.text };
            let cell = text(shown(app, cell)).font(font::SMALL).color(ink);
            cell.font_features([(*b"tnum", 1)]).wrap_anywhere().selectable(true)
        });
        line(cells.collect()).key(format!("{}:{at}", view.page))
    });
    let body = el()
        .key(format!("{}:cells:{}:{}", key.id(), view.table, view.page))
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .child(col().children(body));
    // The names stay put while the rows scroll, and both move sideways together.
    let sheet = col().h_full().child(head).child(body);
    el().key(format!("{}:grid", key.id())).w_full().grow(1.0).min_h(0.0).scroll_x().child(sheet)
}
