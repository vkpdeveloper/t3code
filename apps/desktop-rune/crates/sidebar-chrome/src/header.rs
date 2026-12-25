//! New thread, the three pages with a tile, and thread search.

use rune::{El, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{keys, t, t_in};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, font, icon, keycaps, split_keys};

use crate::{scope, scope_menu, search};

pub fn view(app: &App) -> El {
    let search = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(search::field(app))
        .children(scope_menu::button(app));
    let mut header = col()
        .w_full()
        .px(8.0)
        .pb(8.0)
        .gap(8.0)
        .child(new_thread(app))
        .child(pages(app))
        .child(search);
    if let Some(chip) = scope_chip(app) {
        header = header.child(chip);
    }
    header
}

/// A plain press starts where the person works now or asks; Shift stays in the current project.
fn new_thread(app: &App) -> El {
    let c = &app.colors;
    let ready = app.get::<Store>().projects().next().is_some();
    let shortcut = crate::keys(app, "chat.new");
    let in_project = match keys::label(app, "chat.newLocal") {
        Some(keys) => t(
            app,
            "New thread in current project: Shift+click ({shortcut})",
            &[("shortcut", keys.into())],
        ),
        None => t(app, "New thread in current project: Shift+click", &[]),
    };
    let mut button = row()
        .key("sidebar-new-thread")
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .hover_border(c.overlay_border)
        .hover_group()
        .role("button")
        .label(t(app, "New thread", &[]))
        .help(t(app, "New thread", &[]))
        .help_keys(shortcut.as_deref().map(split_keys).unwrap_or_default())
        .help_row(in_project)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .disabled(!ready)
        .child(icon(Icon::SquarePen, 14.0).color(c.text_muted).group_color(c.text))
        .child(
            text(t(app, "Start a thread…", &[]))
                .font(font::ROW)
                .color(c.text_muted)
                .group_color(c.text)
                .truncate()
                .grow(1.0)
                .w(0.0),
        )
        .children(shortcut.map(|keys| keycaps(app, &keys)));
    if ready {
        button = button.on_press(|app: &mut App, tx: &mut Tx| {
            let command = if tx.mods().shift { "chat.newLocal" } else { "chat.new" };
            app.run_command(command, tx);
        });
    } else {
        button = button.opacity(0.64);
    }
    button
}

fn pages(app: &App) -> El {
    let machines = scope::environments(app).len();
    let tasks = t_in(app, "sidebar link to the board of Plane work items", "Tasks", &[]);
    let automations = t_in(app, "sidebar link to scheduled and webhook tasks", "Automations", &[]);
    let connected = t_in(app, "sidebar link to the list of connected computers", "Machines", &[]);
    row()
        .w_full()
        .gap(6.0)
        .role("navigation")
        .child(tile(app, "tasks", Icon::SquareKanban, tasks, None))
        .child(tile(app, "automations", Icon::CalendarClock, automations, None))
        .child(tile(app, "machines", Icon::Monitor, connected, Some(machines)))
}

fn tile(app: &App, page: &'static str, mark: Icon, label: String, count: Option<usize>) -> El {
    let c = &app.colors;
    let on = app.route == Route::Page(page);
    let ink = if on { c.text } else { c.text_muted };
    let count = count.filter(|count| *count > 0).map(|count| {
        let count = text(count.to_string()).font(font::MICRO).color(c.text_faint);
        row().absolute(0.0, 0.0).w_full().pt(5.0).pr(6.0).justify_end().child(count)
    });
    let tile = col()
        .key(format!("sidebar-page-{page}"))
        .grow(1.0)
        .w(0.0)
        .h(48.0)
        .px(4.0)
        .gap(3.0)
        .center()
        .radius(8.0)
        .border(1.0, if on { c.row_selected_border } else { c.hairline })
        .hover_border(c.overlay_border)
        .hover_group()
        .role("link")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| app.emit(tx, Navigate(Route::Page(page))))
        .child(icon(mark, 16.0).color(ink).group_color(c.text))
        .child(text(label).font(font::TINY).color(ink).group_color(c.text).truncate().max_w_full())
        .children(count);
    if on {
        tile.fill(c.row_selected).current(rune::Current::Page)
    } else {
        tile.hover_fill(c.row_hover)
    }
}

/// Says which projects the list is narrowed to. A press shows all again.
fn scope_chip(app: &App) -> Option<El> {
    let scope = scope::scope(app);
    let names: Vec<&str> = scope.selected_groups().map(|group| group.title.as_str()).collect();
    if names.is_empty() {
        return None;
    }
    let chip = Button::new(names.join(", "))
        .key("sidebar-scope-chip")
        .size(ButtonSize::Xs)
        .lead(Icon::ListFilter)
        .trail(Icon::X)
        .tooltip(t(app, "Show all projects", &[]))
        .on_press(scope::clear_scope)
        .build(app)
        .max_w_full()
        .shrink();
    Some(row().w_full().child(chip))
}
