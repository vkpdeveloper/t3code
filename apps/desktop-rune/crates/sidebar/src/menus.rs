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
    let matching = |eligible: fn(&t3_store::Thread) -> bool| {
        threads
            .iter()
            .filter(|id| store.thread(id).is_some_and(|thread| eligible(thread)))
            .cloned()
            .collect::<Vec<_>>()
    };
    let item = |source: &str, targets: Vec<ThreadRef>, run: fn(&mut App, &mut Tx, &[ThreadRef])| {
        let count = targets.len();
        MenuItem::new(t(app, source, &[("count", (count as i64).into())]))
            .disabled(count == 0)
            .on_select(move |app, tx| run(app, tx, &targets))
    };
    let pinned = matching(t3_store::Thread::is_pinned);
    let settle = matching(|thread| !thread.is_settled());
    let unread = matching(t3_sidebar_row::can_mark_unread);
    let titles = matching(|thread| thread.title_regeneration.is_none());
    let can_snooze = threads.iter().all(|id| {
        let shell = store.shell(&id.environment);
        shell.zip(store.thread(id)).is_some_and(|(shell, thread)| shell.can_snooze(thread, now))
    });
    let grouping = threads
        .iter()
        .all(|thread| server::settings(app, &thread.environment).thread_groups_enabled);
    let grouped = matching(|thread| thread.group.is_some());
    menu.maybe((!pinned.is_empty()).then(|| {
        item("Unpin ({count})", pinned, |app, tx, threads| {
            t3_sidebar_row::unpin(app, tx, threads);
            select::clear(app);
        })
    }))
    .maybe(can_snooze.then(|| {
        let snooze = t(app, "Snooze ({count})", &[("count", threads.len().into())]);
        MenuItem::new(snooze)
            .submenu(|menu| t3_sidebar_row::snooze_choices(app, menu, threads.clone()))
    }))
    .item(item("Settle ({count})", settle, actions::settle))
    .maybe(
        (!unread.is_empty()).then(|| item("Mark unread ({count})", unread, actions::mark_unread)),
    )
    .separator()
    .item(if titles.is_empty() {
        MenuItem::new(t(app, "Regenerating… ({count})", &[("count", threads.len().into())]))
            .disabled(true)
    } else {
        item("Regenerate titles ({count})", titles, actions::regenerate_titles)
    })
    .maybe(grouping.then(|| {
        item("Add to group…", threads.clone(), |app, tx, threads| {
            t3_sidebar_row::add_to_group(app, tx, threads.to_vec());
        })
    }))
    .maybe(
        (grouping && !grouped.is_empty())
            .then(|| item("Remove from group", grouped, actions::ungroup)),
    )
    .separator()
    .item(item("Delete ({count})", threads, actions::delete).danger())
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
pub fn new_thread_in_group(app: &App, group: &t3_store::ThreadGroup) -> MenuItem {
    let store = app.get::<Store>();
    let machines = app.get::<t3_machines::live::Machines>();
    let mut seen = std::collections::HashSet::new();
    let destinations: Vec<_> = store
        .threads()
        .filter_map(|(environment, thread)| {
            if thread.group.as_ref()?.id != group.id
                || !seen.insert((environment, &thread.project_id))
                || !machines.is_connected(environment)
                || !machines.grants(environment).operate
                || !server::settings(app, environment).thread_groups_enabled
            {
                return None;
            }
            let project = store.project(environment, &thread.project_id)?;
            project.archived_at.is_none().then_some((environment, project))
        })
        .collect();
    let start = |environment: &t3_core::EnvironmentId, project: &t3_store::Id| {
        let (environment, project, group) = (environment.clone(), project.clone(), group.clone());
        move |app: &mut App, tx: &mut Tx| {
            t3_composer::new_thread_in_group(app, tx, &environment, &project, Some(&group));
        }
    };
    let item = MenuItem::new(t(app, "New thread in group", &[])).icon(Icon::SquarePen);
    match destinations.as_slice() {
        [] => item.disabled(true),
        [(environment, project)] => item.on_select(start(environment, &project.id)),
        [(first, _), ..] => {
            let several = destinations.iter().any(|(environment, _)| environment != first);
            let scope = t3_sidebar_chrome::scope(app);
            let projects = destinations.iter().map(|(environment, project)| {
                let title =
                    scope.group_of(environment, &project.id).map_or(&project.title, |it| &it.title);
                let item = MenuItem::new(title).on_select(start(environment, &project.id));
                if several && let Some(machine) = app.environments.get(*environment) {
                    return item.detail(&machine.label);
                }
                item
            });
            item.submenu(|menu| menu.items(projects))
        }
    }
}

fn pin_project(app: &mut App, tx: &mut Tx, group: &ProjectGroup, pinned: bool) {
    let title = if pinned { "Failed to pin project" } else { "Failed to unpin project" };
    let change = ProjectChange { pinned: Some(pinned), ..ProjectChange::default() };
    let members = group.members.iter().filter(|it| it.project.pinned_at.is_some() != pinned);
    for member in members.take(if pinned { 1 } else { usize::MAX }) {
        update_project(app, tx, &member.environment, &member.project.id, &change, or_toast(title));
    }
}
