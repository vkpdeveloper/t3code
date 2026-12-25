//! The path to a file or folder. Each folder on it goes there in the tree, and the chevron after it
//! browses what is inside.

use rune::{Cursor, El, Tx, el, row, text};
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Icon, Menu, MenuItem, disclosure_chevron, file_icon, folder_icon, font, icon, menu};

use crate::load::{ensure, request_if_needed};
use crate::state::{Files, Root, browser, browser_mut, reveal, root_of};
use crate::tree::{Entry, Path};
use crate::{actions, path};

/// The way to `path` in the thread's folder, for a bar above the file. It scrolls sideways when
/// there is not enough room.
pub fn breadcrumbs(app: &App, thread: &ThreadRef, path: &str) -> El {
    match root_of(app, thread) {
        Some((root, project)) => trail(app, thread, &root, &project, path::entry(path), true),
        None => el(),
    }
}

/// `opens_tree` shows the tree when a folder is pressed, for a bar outside it.
pub fn trail(
    app: &App,
    thread: &ThreadRef,
    root: &Root,
    project: &str,
    place: &str,
    opens_tree: bool,
) -> El {
    // A file outside the workspace is in no folder the tree can show.
    let is_outside = place.starts_with(['/', '~']) || place.get(1..2) == Some(":");
    let mut crumbs: Vec<&str> = vec![""];
    if !place.is_empty() {
        crumbs.extend(path::ancestors(place));
        crumbs.push(place);
    }
    if is_outside {
        crumbs.retain(|crumb| !path::name(crumb).is_empty());
    }
    let last = crumbs.len().saturating_sub(1);
    let id = if opens_tree { "file-path" } else { "files-path" };
    let items = crumbs.into_iter().enumerate().map(|(index, crumb)| {
        let name = if crumb.is_empty() { project } else { path::name(crumb) };
        let is_last = index == last;
        let label = label(app, thread, root, crumb, name, is_last, is_outside, opens_tree);
        let after = match (is_last, is_outside) {
            (true, _) => None,
            (_, true) => Some(icon(Icon::ChevronRight, 14.0).color(app.colors.text_faint)),
            _ => Some(browse(app, thread, root, id, project, crumb, name, place)),
        };
        row().key(format!("{id}:{crumb}")).items_center().child(label).children(after)
    });
    // The end of a long path is the part worth seeing, whenever it changes.
    let scroller = format!("{id}-scroller");
    let end = el().key(format!("{id}-end:{place}")).on_mount(move |_: &mut App, tx: &mut Tx| {
        tx.scroll_to_x(&*scroller, f32::MAX);
    });
    let (at, of) = (root.clone(), thread.clone());
    row()
        .key(format!("{id}-scroller"))
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .items_center()
        .role("navigation")
        .label(t!(app, "File path"))
        .on_mount(move |app: &mut App, _: &mut Tx| ensure(app, &of, &at))
        .scroll_x()
        .scroll_x_wheel(true)
        .scroll_edge_fade(16.0)
        .children(items)
        .child(end)
}

#[allow(clippy::too_many_arguments)]
fn label(
    app: &App,
    thread: &ThreadRef,
    root: &Root,
    crumb: &str,
    name: &str,
    is_last: bool,
    is_outside: bool,
    opens_tree: bool,
) -> El {
    let c = &app.colors;
    let style = if is_last { font::SMALL_MEDIUM } else { font::SMALL };
    let words =
        text(name).font(style).color(if is_last { c.text } else { c.text_muted }).truncate();
    let label = row().max_w(160.0).px(2.0).radius(4.0).child(words.shrink());
    let label = label.help(if crumb.is_empty() { name } else { crumb });
    if is_last || is_outside {
        return label;
    }
    let (thread, root, crumb) = (thread.clone(), root.clone(), Path::from(crumb));
    label
        .hover_fill(c.row_hover)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if opens_tree {
                app.emit(tx, OpenPanel { thread: thread.clone(), panel: Panel::Files });
            }
            if !crumb.is_empty() {
                reveal(app, tx, &root, &crumb);
            } else if let Some(browser) = browser_mut(app, &root) {
                browser.selection.clear();
                tx.scroll_to_y(crate::view::SCROLLER, 0.0);
            }
        })
}

#[allow(clippy::too_many_arguments)]
fn browse(
    app: &App,
    thread: &ThreadRef,
    root: &Root,
    id: &str,
    project: &str,
    crumb: &str,
    name: &str,
    place: &str,
) -> El {
    let c = &app.colors;
    let key = format!("{id}-menu:{crumb}");
    let is_open = t3_ui::is_open(app, &key);
    let trigger = row()
        .w(16.0)
        .h(20.0)
        .center()
        .radius(4.0)
        .hover_fill(c.row_hover)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .label(t!(app, "Browse {folder}", folder = name))
        .child(disclosure_chevron(app, is_open, 14.0));
    menu(app, &key, trigger, |menu| {
        let folder = app.get::<Files>().drilled.get(&key).cloned();
        let folder = folder.unwrap_or_else(|| crumb.into());
        let (at, first, opened, closed) = (root.clone(), folder.clone(), key.clone(), key.clone());
        // What a folder holds may have changed since the menu was last open.
        let loads = el()
            .key(format!("{key}-loads"))
            .on_mount(move |app: &mut App, _: &mut Tx| {
                app.get_mut::<Files>().drilled.remove(&opened);
                read(app, &at, &first);
            })
            .on_unmount(move |app: &mut App, _: &mut Tx| {
                app.get_mut::<Files>().drilled.remove(&closed);
            });
        let menu = menu.min_width(200.0).max_width(320.0).custom(loads);
        contents(app, menu, thread, root, &key, project, crumb, &folder, place)
    })
}

fn read(app: &mut App, root: &Root, folder: &str) {
    if let Some(listing) =
        browser_mut(app, root).and_then(|browser| browser.tree.folders.get_mut(folder))
    {
        listing.stale = true;
        listing.error = None;
    }
    request_if_needed(app, root, folder);
}

#[allow(clippy::too_many_arguments)]
fn contents(
    app: &App,
    mut menu: Menu,
    thread: &ThreadRef,
    root: &Root,
    key: &str,
    project: &str,
    start: &str,
    folder: &Path,
    place: &str,
) -> Menu {
    let go = |folder: Path| {
        let (root, key) = (root.clone(), key.to_owned());
        move |app: &mut App, _: &mut Tx| {
            app.get_mut::<Files>().drilled.insert(key.clone(), folder.clone());
            read(app, &root, &folder);
        }
    };
    if **folder != *start {
        let parent = path::parent(folder);
        let name = if parent.is_empty() { project } else { path::name(parent) };
        let back = MenuItem::new(t!(app, "Back to {folder}", folder = name))
            .key("back")
            .icon(Icon::ArrowLeft)
            .keep_open()
            .on_select(go(parent.into()));
        menu = menu.item(back).separator();
    }
    let listing = browser(app, root).and_then(|browser| browser.tree.folders.get(folder));
    let retry = |label: String| {
        let select = go(folder.clone());
        MenuItem::new(label).key("retry").icon(Icon::RefreshCw).keep_open().on_select(select)
    };
    let failed = listing.is_some_and(|listing| listing.error.is_some());
    let entries = listing.and_then(|listing| listing.entries.as_deref());
    menu = match entries {
        None if failed => menu.item(retry(t!(app, "Retry loading folder"))),
        None => menu.item(MenuItem::new(t!(app, "Loading folder\u{2026}")).disabled(true)),
        Some([]) => menu.item(MenuItem::new(t!(app, "This folder is empty.")).disabled(true)),
        Some(entries) => {
            menu.items(entries.iter().map(|entry| choice(app, thread, entry, place, &go)))
        }
    };
    if failed && entries.is_some() {
        menu = menu.separator().item(retry(t!(app, "Refresh failed. Retry")));
    }
    if listing.is_some_and(|listing| listing.truncated) {
        let note = t!(app, "Some workspace entries are not shown.");
        menu = menu.separator().item(MenuItem::new(note).disabled(true));
    }
    menu
}

fn choice<F: Fn(&mut App, &mut Tx) + 'static>(
    app: &App,
    thread: &ThreadRef,
    entry: &Entry,
    place: &str,
    go: &impl Fn(Path) -> F,
) -> MenuItem {
    let name = path::name(&entry.path);
    let item = MenuItem::new(name).key(entry.path.to_string());
    if entry.folder {
        let item = item.lead(folder_icon(app, 16.0)).keep_open();
        return item.on_select(go(entry.path.clone()));
    }
    let (thread, path) = (thread.clone(), entry.path.clone());
    item.lead(file_icon(name, 16.0))
        .radio(*entry.path == *place)
        .on_select(move |app, tx| actions::open_file(app, tx, &thread, &path))
}
