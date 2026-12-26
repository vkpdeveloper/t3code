//! The list as it is drawn: virtual rows, search results, empty states and the row being dragged.

use std::rc::Rc;

use rune::{
    Cx, Drag, DragAutoScroll, El, GrowthSpec, Key, KeyEvent, ScrollSpec, Tx, col, el, text,
};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_sidebar_chrome::{
    clear_scope, footer, header, highlighted_result, recent_searches, scope, search_query,
    set_environments_hidden,
};
use t3_sidebar_row::{GroupHeading, Place, RowLook, group_row, lazy_row, project_icon, row_key};
use t3_store::{Store, ThreadGroup};
use t3_thread_find::search::{self, Results};
use t3_ui::{Button, ButtonSize, Icon, font};

use crate::drag::{self, RowTag};
use crate::list::{Group, Kind, List, Row, Section};
use crate::navigate::open_thread_of;
use crate::state::{self, LIST, Sidebar};
use crate::{drafts, frame, headings, menus, select};

/// The common row, on two lines or in folders on one. Rows are measured once they are near.
const ROW_ESTIMATE: f32 = 52.0;
const FOLDER_ROW_ESTIMATE: f32 = 28.0;

pub fn sidebar(app: &App, cx: &mut Cx<App>) -> El {
    if !frame::is_shown(app) {
        return el();
    }
    menus::draw(app);
    // A narrow header would otherwise show past the edge of a hidden pane.
    let content = col()
        .w_full()
        .h_full()
        .clip_x()
        .child(header(app, cx).key("sidebar-header"))
        .child(body(app))
        .child(footer(app, cx).key("sidebar-footer"));
    let content = crate::drop_files::sidebar(app, content);
    frame::view(app, cx, content, ghost(app))
}

fn body(app: &App) -> El {
    if let Some(recent) = recent_searches(app) {
        return viewport(el().w_full().child(recent)).key("sidebar-recent");
    }
    if !search_query(app).is_empty() {
        return results(app);
    }
    let list = state::list(app);
    let above: Vec<El> =
        t3_bots::sidebar_section(app).into_iter().chain(drafts::section(app)).collect();
    if list.is_empty() {
        let empty = empty(app);
        if above.is_empty() {
            return empty;
        }
        return viewport(col().w_full().children(above).child(empty)).key(LIST);
    }
    let count = list.rows.len();
    let version = list.version;
    let settled_only = list.is_all_settled();
    let estimate = if list.in_folders { FOLDER_ROW_ESTIMATE } else { ROW_ESTIMATE };
    let keys = list.clone();
    let rows = col()
        .key("sidebar-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            estimate,
            move |_: &App, index| keys.rows[index].key.clone().into(),
            move |app: &App, index| list_row(app, &list, index),
        )
        .virtual_rows_version(version);
    let rows = viewport(col().w_full().children(above).child(rows))
        .key(LIST)
        .focusable(true)
        .on_key(on_key)
        .label(t(app, "Threads", &[]));
    let quiet = drag::active(app).is_none() && settled_only;
    match nothing_in_projects(app, true).filter(|_| quiet) {
        Some(note) => col().w_full().grow(1.0).min_h(0.0).child(note.grow(0.0)).child(rows),
        None => rows,
    }
}

fn viewport(content: El) -> El {
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(8.0)
        .pb(8.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_anchor_off_top()
        .scroll_drag_auto_scroll(DragAutoScroll::default().on_pointer_drag(true))
        .child(content)
}

fn list_row(app: &App, list: &Rc<List>, index: usize) -> El {
    let row = &list.rows[index];
    let dragging = drag::active(app);
    let target = dragging.and_then(|drag| drag.place.as_ref()).map(|place| place.section);
    let content = match &row.kind {
        Kind::Thread { thread, group, section } => {
            let next = list.rows.get(index + 1);
            let last = !next.is_some_and(
                |next| matches!(&next.kind, Kind::Thread { group: other, .. } if other == group),
            );
            let place = match group {
                Some(group) => Place::Group { last, active: holds_open_thread(app, group) },
                None if list.in_folders => Place::Folder { foreign: *section != Section::Active },
                None => Place::List,
            };
            thread_row(app, thread, place)
        }
        Kind::Group(group) => group_row(app, &group_heading(app, group)),
        Kind::Shelf { section, count, open } => {
            headings::shelf(app, *section, *count, *open, target == Some(*section))
        }
        Kind::Folder(folder) => headings::folder(app, folder),
        Kind::MoreSettled(hidden) => headings::more_settled(app, &row.key, *hidden),
        Kind::MoreInFolder { folder, hidden } => {
            headings::more_in_folder(app, &row.key, folder, *hidden)
        }
        Kind::Marker(section) => headings::marker(app, *section, target == Some(*section)),
    };
    let lifted = dragging.is_some_and(|drag| is_lifted(drag, row));
    let content = if lifted { content.opacity(0.35) } else { content };
    let wrapper = el().w_full().data(RowTag(row.key.clone())).child(content);
    let wrapper = match &row.kind {
        Kind::Thread { thread, .. } => crate::drop_files::row(app, wrapper, thread, false),
        Kind::Group(_) | Kind::Folder(_) => wrapper,
        _ => return wrapper,
    };
    let key = row.key.clone();
    wrapper.claims_drag_axis(false).on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
        drag::on_drag(app, tx, &key, drag);
    })
}

fn is_lifted(drag: &drag::Dragging, row: &Row) -> bool {
    match (&drag.lift, &row.kind) {
        (Some(lift), Kind::Thread { thread, .. }) => lift.threads.contains(thread),
        _ => drag.key == row.key,
    }
}

fn thread_row(app: &App, thread: &ThreadRef, place: Place) -> El {
    let selection = &app.get::<Sidebar>().selection;
    let look = RowLook {
        selected: open_thread_of(app) == Some(thread),
        marked: selection.contains(thread),
        place,
    };
    lazy_row(app, thread, look)
}

fn holds_open_thread(app: &App, group: &str) -> bool {
    let open = open_thread_of(app).and_then(|thread| app.get::<Store>().thread(thread));
    open.and_then(|thread| thread.group.as_ref()).is_some_and(|it| &*it.id == group)
}

fn group_heading(app: &App, group: &Group) -> GroupHeading {
    let section = match group.section {
        Section::Pinned => t3_sidebar_row::Section::Pinned,
        Section::Active | Section::Working => t3_sidebar_row::Section::Active,
        Section::Snoozed => t3_sidebar_row::Section::Snoozed,
        Section::Settled => t3_sidebar_row::Section::Settled,
    };
    let key = crate::list::group_key(group.section, &group.id);
    let (id, name, icon) = (group.id.clone(), group.name.clone(), group.icon.clone());
    GroupHeading {
        section,
        group: ThreadGroup { id, name, icon },
        threads: group.members.clone(),
        partial: group.partial,
        open: group.open,
        active: holds_open_thread(app, &group.id),
        on_toggle: Rc::new(move |app, tx| state::toggle(app, tx, &key)),
        new_thread: Some(crate::menus::new_thread_in_group),
    }
}

/// A copy of the dragged row that follows the pointer up and down.
fn ghost(app: &App) -> Option<El> {
    let drag = drag::active(app)?;
    let list = state::list(app);
    let content = match &list.row(&drag.key)?.kind {
        // Not drawn as selected, since the sliding selection belongs to one row.
        Kind::Thread { thread, .. } => lazy_row(app, thread, RowLook::default()),
        Kind::Group(group) => group_row(app, &group_heading(app, group)),
        Kind::Folder(folder) => headings::folder(app, folder),
        _ => return None,
    };
    let c = &app.colors;
    let copy = el()
        .key("sidebar-ghost")
        .absolute(drag.at[0], drag.at[1])
        .w(drag.size[0])
        .radius(8.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shadow(8.0, 24.0, c.shade())
        .raise()
        .inert()
        .a11y_hidden()
        .child(content);
    Some(copy)
}

/// What the search field finds, in the projects the filter lets through.
pub fn found(app: &App) -> Rc<Results> {
    let scope = scope(app);
    search::results(app, search_query(app), |environment, project| {
        scope.contains(environment, project)
    })
}

fn results(app: &App) -> El {
    let rows = search::list(app, &found(app), highlighted_result(app), project_icon);
    viewport(rows).key("sidebar-results")
}

/// Quiet words where the list would be, and a way out.
fn note(app: &App, words: String, action: Option<Button>) -> El {
    let c = &app.colors;
    let words = text(words).font(font::SMALL).color(c.text_muted).wrap().align(rune::Align::Center);
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(16.0)
        .py(24.0)
        .gap(8.0)
        .center_y()
        .child(words)
        .children(action.map(|action| action.size(ButtonSize::Xs).build(app)))
}

/// Says that the chosen projects have nothing to show. None when no project is chosen.
fn nothing_in_projects(app: &App, has_settled: bool) -> Option<El> {
    let scope = scope(app);
    let selected: Vec<_> = scope.selected_groups().collect();
    let words = match (selected.as_slice(), has_settled) {
        ([], _) => return None,
        ([project], settled) => {
            let name = [("project", project.title.as_str().into())];
            let words = match settled {
                true => "No active threads in {project}",
                false => "No threads in {project} yet",
            };
            t(app, words, &name)
        }
        (_, true) => t(app, "No active threads in these projects", &[]),
        (_, false) => t(app, "No threads in these projects yet", &[]),
    };
    let all = Button::new(t(app, "Show all projects", &[])).key("sidebar-empty-action");
    Some(note(app, words, Some(all.on_press(clear_scope))))
}

fn empty(app: &App) -> El {
    let scope = scope(app);
    let store = app.get::<Store>();
    let action = |label: &str| Button::new(t(app, label, &[])).key("sidebar-empty-action");
    if store.projects().next().is_none() {
        // Until a machine has sent its projects, there may well be some.
        if !store.shells().any(|(_, shell)| shell.is_loaded()) {
            return el().w_full().grow(1.0);
        }
        let add = action("Add project").lead(Icon::Plus);
        let add = add.on_press(|app, tx| {
            app.run_command("project.add", tx);
        });
        return note(app, t(app, "No projects yet", &[]), Some(add));
    }
    if let Some(note) = nothing_in_projects(app, false) {
        return note;
    }
    if !scope.hidden_environments.is_empty() {
        let show = action("Show all environments");
        let show = show.on_press(|app, tx| set_environments_hidden(app, tx, Vec::new()));
        return note(app, t(app, "No threads in the selected environments", &[]), Some(show));
    }
    note(app, t(app, "No threads yet", &[]), None)
}

/// The key that takes focus when the arrows reach a row. Group headings are left to Tab.
fn focus_key(row: &Row) -> Option<String> {
    match &row.kind {
        Kind::Thread { thread, .. } => Some(row_key(thread)),
        Kind::Shelf { .. } | Kind::Folder(_) => Some(headings::focus_key(&row.key)),
        _ => None,
    }
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape => select::clear(app),
        Key::Up | Key::Down | Key::Home | Key::End => {
            step(app, tx, &event.key, event.mods.shift);
            true
        }
        _ => false,
    }
}

/// Moves the keyboard's place in the list. With Shift, threads on the way are selected.
fn step(app: &mut App, tx: &mut Tx, key: &Key, selecting: bool) {
    let list = state::list(app);
    let stops: Vec<&Row> = list.rows.iter().filter(|row| focus_key(row).is_some()).collect();
    if stops.is_empty() {
        return;
    }
    let at = match &app.get::<Sidebar>().cursor {
        Some(key) => stops.iter().position(|row| row.key == *key),
        None => open_thread_of(app).and_then(|open| {
            stops
                .iter()
                .position(|row| matches!(&row.kind, Kind::Thread { thread, .. } if thread == open))
        }),
    };
    let next = match (key, at) {
        (Key::Home, _) | (Key::Down, None) => 0,
        (Key::End, _) | (Key::Up, None) => stops.len() - 1,
        (Key::Down, Some(at)) => (at + 1).min(stops.len() - 1),
        (_, Some(at)) => at.saturating_sub(1),
        (_, None) => 0,
    };
    let row = stops[next];
    if selecting && let Kind::Thread { thread, .. } = &row.kind {
        select::extend(app, tx, thread);
    }
    app.get_mut::<Sidebar>().cursor = Some(row.key.clone());
    tx.scroll_into_view_in(LIST, row.key.clone());
    tx.focus_when_shown(focus_key(row).unwrap_or_default(), true);
}
