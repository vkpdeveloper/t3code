//! New thread, the three pages with a line of their own, and thread search.

use rune::{Color, El, Tx, col, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{server, t, t_in, ui_state};
use t3_store::Store;
use t3_ui::{Icon, font, icon, motion};

use crate::{scope, scope_menu, search};

/// Whether the Machines page was there last time, so that it does not come in after the others.
const MACHINES: &str = "sidebar.hasMachines";

pub fn register(app: &mut App) {
    app.on::<server::ServerSettingsChanged>(|app, _, _| {
        let has = has_machines(app);
        ui_state::set(app, MACHINES, &has);
    });
}

/// Only our own server follows machines. While one has not answered, as it was last time.
fn has_machines(app: &App) -> bool {
    let waiting = || {
        app.environments.is_empty() || app.environments.keys().any(|id| !server::is_loaded(app, id))
    };
    server::any_has_setting(app, "machineHosts")
        || waiting() && ui_state::get(app, MACHINES).unwrap_or(false)
}

pub fn view(app: &App) -> El {
    let search = row()
        .w_full()
        .gap(4.0)
        .center_y()
        .child(search::field(app))
        .children(scope_menu::button(app));
    let search = col().w_full().gap(4.0).pt(8.0).pb(4.0).child(search).children(scope_chip(app));
    col().w_full().px(8.0).child(new_thread(app)).child(pages(app)).child(search)
}

/// One line of the list above the threads, its icon and words in line with theirs.
fn line(app: &App, key: String, mark: Icon, label: String, on: bool, ink: Color) -> El {
    let c = &app.colors;
    let line = row()
        .key(key)
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .press_scale(0.985)
        .hover_group()
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .children(on.then(|| motion::selection(app, "sidebar", 8.0)))
        .child(icon(mark, 16.0).key("icon").color(ink).group_color(c.text))
        .child(
            text(label)
                .key("label")
                .font(font::ROW)
                .color(ink)
                .group_color(c.text)
                .truncate()
                .grow(1.0)
                .w(0.0),
        );
    if on { line } else { line.hover_fill(c.hover()) }
}

/// A plain press starts where the person works now or asks; Shift stays in the current project.
fn new_thread(app: &App) -> El {
    let ready = app.get::<Store>().projects().next().is_some();
    let label = t(app, "New thread", &[]);
    let line = line(
        app,
        "sidebar-new-thread".into(),
        Icon::SquarePen,
        label.clone(),
        false,
        app.colors.text,
    );
    let button = line.role("button").help(label).disabled(!ready);
    if !ready {
        return button.opacity(0.5);
    }
    button.on_press(|app: &mut App, tx: &mut Tx| {
        let command = if tx.mods().shift { "chat.newLocal" } else { "chat.new" };
        app.run_command(command, tx);
    })
}

fn pages(app: &App) -> El {
    let tasks = t_in(app, "sidebar link to the board of Plane work items", "Tasks", &[]);
    let automations = t_in(app, "sidebar link to scheduled and webhook tasks", "Automations", &[]);
    let machines = has_machines(app).then(|| {
        let label = t_in(app, "sidebar link to the list of connected computers", "Machines", &[]);
        page(app, "machines", Icon::Monitor, label, scope::environments(app).len())
    });
    col()
        .w_full()
        .role("navigation")
        .child(page(app, "tasks", Icon::SquareKanban, tasks, 0))
        .child(page(app, "automations", Icon::CalendarClock, automations, 0))
        .children(machines)
}

fn page(app: &App, page: &'static str, mark: Icon, label: String, count: usize) -> El {
    let c = &app.colors;
    let on = app.route == Route::Page(page);
    let key = format!("sidebar-page-{page}");
    let count = (count > 0)
        .then(|| motion::number(app, format!("{key}-count"), count, font::SMALL, c.text_faint));
    let line = line(app, key, mark, label, on, if on { c.text } else { c.text_muted })
        .role("link")
        .on_press(move |app: &mut App, tx: &mut Tx| app.emit(tx, Navigate(Route::Page(page))))
        .children(count);
    if on { line.current(rune::Current::Page) } else { line }
}

/// Says which projects the list is narrowed to. A press shows all again.
fn scope_chip(app: &App) -> Option<El> {
    let scope = scope::scope(app);
    let names: Vec<&str> = scope.selected_groups().map(|group| group.title.as_str()).collect();
    if names.is_empty() {
        return None;
    }
    let c = &app.colors;
    let names = names.join(", ");
    let chip = row()
        .key("sidebar-scope-chip")
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(c.accent_faint())
        .hover_fill(c.accent_soft())
        .hover_group()
        .role("button")
        .label(names.clone())
        .help(t(app, "Show all projects", &[]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(scope::clear_scope)
        .child(row().size(16.0, 16.0).center().child(icon(Icon::ListFilter, 14.0).color(c.link)))
        .child(text(names).font(font::SMALL).color(c.text).truncate().grow(1.0).w(0.0))
        .child(icon(Icon::X, 14.0).color(c.text_faint).group_color(c.text));
    Some(chip)
}
