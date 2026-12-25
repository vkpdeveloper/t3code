//! The menus of several selected threads and of a project folder. The view draws them, since rows
//! are built too late to add popups.

use rune::{El, Tx, el};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{server, t};
use t3_sidebar_chrome::ProjectGroup;
use t3_store::{ProjectChange, Store, Timestamp, update_project};
use t3_ui::{Icon, Menu, MenuItem, context_menu, copy, open_menu_at};

use crate::actions::{self, or_toast};
use crate::state::Sidebar;
use crate::{headings, select};

const SELECTION: &str = "sidebar-selection-menu";
const FOLDER: &str = "sidebar-folder-menu";
const DRAFT: &str = "sidebar-draft-menu";

pub fn open_selection(app: &mut App, tx: &mut Tx, point: [f32; 2]) {
    open_menu_at(app, tx, SELECTION, point);
}

pub fn open_folder(app: &mut App, tx: &mut Tx, folder: &str, point: [f32; 2]) {
    app.get_mut::<Sidebar>().folder_menu = folder.to_owned();
    open_menu_at(app, tx, FOLDER, point);
}

pub fn open_draft(app: &mut App, tx: &mut Tx, draft: &ThreadRef, point: [f32; 2]) {
    app.get_mut::<Sidebar>().draft_menu = Some(draft.clone());
    open_menu_at(app, tx, DRAFT, point);
}

pub fn draw(app: &App) {
    // Only the popups they add matter; the area they return is for pressing.
    let _: [El; 3] = [
        context_menu(app, SELECTION, el(), |menu| selection(app, menu)),
        context_menu(app, FOLDER, el(), |menu| folder(app, menu)),
        context_menu(app, DRAFT, el(), |menu| draft(app, menu)),
    ];
}

fn selection(app: &App, menu: Menu) -> Menu {
    let threads = select::selected(app);
    let store = app.get::<Store>();
    let now = Timestamp::now();
    let shells = || threads.iter().filter_map(|thread| store.thread(thread));
    let count = threads.len();
    let item = |source: &str, run: fn(&mut App, &mut Tx, &[ThreadRef])| {
        let threads = threads.clone();
        MenuItem::new(t(app, source, &[("count", (count as i64).into())]))
            .on_select(move |app, tx| run(app, tx, &threads))
    };
    let pinned = shells().any(|thread| thread.is_pinned());
    let can_snooze = threads.iter().all(|id| {
        let shell = store.shell(&id.environment);
        shell.zip(store.thread(id)).is_some_and(|(shell, thread)| shell.can_snooze(thread, now))
    });
    let settled = shells().all(|thread| thread.is_settled());
    let regenerating = shells().any(|thread| thread.title_regeneration.is_some());
    let snooze = t(app, "Snooze ({count})", &[("count", (count as i64).into())]);
    let snooze = MenuItem::new(snooze);
    let snooze = if can_snooze {
        snooze.submenu(|menu| t3_sidebar_row::snooze_choices(app, menu, threads.clone()))
    } else {
        snooze.disabled(true)
    };
    let titles =
        if regenerating { "Regenerating… ({count})" } else { "Regenerate titles ({count})" };
    let grouping = threads
        .iter()
        .all(|thread| server::settings(app, &thread.environment).thread_groups_enabled);
    let grouped = shells().any(|thread| thread.group.is_some());
    menu.maybe(pinned.then(|| item("Unpin ({count})", actions::unpin)))
        .item(snooze)
        .maybe((!settled).then(|| item("Settle ({count})", actions::settle)))
        .item(item("Mark unread ({count})", actions::mark_unread))
        .item(item(titles, actions::regenerate_titles).disabled(regenerating))
        .separator()
        .maybe(grouping.then(|| {
            item("Add to group…", |app, tx, threads| {
                t3_sidebar_row::add_to_group(app, tx, threads.to_vec());
            })
        }))
        .maybe((grouping && grouped).then(|| item("Remove from group", actions::ungroup)))
        .separator()
        .item(item("Delete ({count})", actions::delete).danger())
}

fn folder(app: &App, menu: Menu) -> Menu {
    let scope = t3_sidebar_chrome::scope(app);
    let key = &app.get::<Sidebar>().folder_menu;
    let Some(group) = scope.groups.iter().find(|group| group.key == *key) else { return menu };
    let first = group.representative();
    let path = first.project.workspace_root.clone();
    let pinned = group.pinned;
    let (members, start) = (group.clone(), key.clone());
    let pin = t(app, if pinned { "Unpin project" } else { "Pin project" }, &[]);
    menu.item(
        MenuItem::new(t(app, "New thread", &[]))
            .icon(Icon::SquarePen)
            .on_select(move |app, tx| headings::new_thread(app, tx, &start)),
    )
    .item(
        MenuItem::new(t(app, "Copy path", &[]))
            .icon(Icon::Copy)
            .on_select(move |_, tx| copy(tx, path.clone())),
    )
    .item(
        MenuItem::new(pin)
            .icon(if pinned { Icon::PinOff } else { Icon::Pin })
            .on_select(move |app, tx| pin_project(app, tx, &members, !pinned)),
    )
    .item(
        MenuItem::new(t(app, "Project settings", &[]))
            .icon(Icon::Settings)
            .on_select(|app, tx| app.emit(tx, Navigate(Route::Settings("projects")))),
    )
}

fn draft(app: &App, menu: Menu) -> Menu {
    let open = app.get::<Sidebar>().draft_menu.as_ref();
    let unsent = t3_composer::unsent(app);
    let Some(draft) = unsent.into_iter().find(|it| Some(&it.thread) == open) else { return menu };
    let project = app.get::<Store>().project(&draft.thread.environment, &draft.project);
    let path = project.map(|project| project.workspace_root.clone());
    let thread = draft.thread;
    menu.maybe(path.map(|path| {
        MenuItem::new(t(app, "Copy path", &[]))
            .icon(Icon::Copy)
            .on_select(move |_, tx| copy(tx, path.clone()))
    }))
    .item(
        MenuItem::new(t(app, "Project settings", &[]))
            .icon(Icon::Settings)
            .on_select(|app, tx| app.emit(tx, Navigate(Route::Settings("projects")))),
    )
    .separator()
    .item(
        MenuItem::new(t(app, "Discard draft", &[]))
            .icon(Icon::Trash2)
            .danger()
            .on_select(move |app, tx| t3_composer::discard_unsent(app, tx, &thread)),
    )
}

/// The group counts as pinned while any of its checkouts is, so unpinning takes them all.
fn pin_project(app: &mut App, tx: &mut Tx, group: &ProjectGroup, pinned: bool) {
    let title = if pinned { "Failed to pin project" } else { "Failed to unpin project" };
    let change = ProjectChange { pinned: Some(pinned), ..ProjectChange::default() };
    let members = group.members.iter().filter(|it| it.project.pinned_at.is_some() != pinned);
    for member in members.take(if pinned { 1 } else { usize::MAX }) {
        update_project(app, tx, &member.environment, &member.project.id, &change, or_toast(title));
    }
}
