//! One file in the panel: its header, what stands in for missing lines, and its menu.

use rune::{Cursor, El, PointerPress, Tx, col, row, text};
use rune_kit::diff::FileStatus;
use t3_core::intent::{OpenPanel, Panel as Opened};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{
    Button, ButtonSize, Icon, Menu, MenuItem, Toggle, copy_button, font, icon, text_button,
};

use crate::look::{HEADER_HEIGHT, path_label, stat, status_mark};
use crate::model::{Diffs, Entry, Patch, Picture};
use crate::scope::{self, Query};
use crate::{editors, load, paths, picture, viewed};

pub const MENU: &str = "diff-file-menu";

/// Where the file is on the server's machine.
fn absolute(app: &App, thread: &ThreadRef, entry: &Entry) -> Option<String> {
    let folder = scope::thread_folder(app, thread);
    let root = match &app.get::<Diffs>().panel(thread)?.asked {
        _ if entry.from_folder => folder,
        Some(Query::Git { cwd, .. }) if Some(cwd) != folder.as_ref() => Some(cwd.clone()),
        _ => {
            // Git names files from the top of the repository, which a project may be a part of.
            let store = app.get::<Store>();
            let row = store.thread(thread)?;
            let project = store.project(&thread.environment, &row.project_id);
            let top =
                project.and_then(|project| project.repository_identity.as_ref()?.root_path.clone());
            top.filter(|_| row.worktree_path.is_none()).or(folder)
        }
    };
    Some(paths::join(&root?, &entry.path))
}

/// The path other panels know the file by: from the thread's folder, or in full outside of it.
pub fn thread_path(app: &App, thread: &ThreadRef, entry: &Entry) -> Option<String> {
    let full = absolute(app, thread, entry)?;
    let folder = scope::thread_folder(app, thread)?;
    let inside =
        full.strip_prefix(folder.trim_end_matches('/')).and_then(|rest| rest.strip_prefix('/'));
    Some(inside.map(str::to_owned).unwrap_or(full))
}

fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, file: usize) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let fold = !panel.diff.collapsed(file);
    let pinned = panel.diff.sticky_file() == Some(file);
    panel.set_folded(file, fold);
    if fold && pinned {
        // Its header was held at the top. Without this the view would land rows further down.
        panel.diff.scroll_to_file(file, tx);
    }
    load::fill(app, thread);
}

fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, file: usize) {
    let panel = app.get::<Diffs>().panel(thread);
    let entry = panel.and_then(|panel| panel.entry(file));
    if let Some(path) = entry.and_then(|entry| thread_path(app, thread, entry)) {
        app.emit(
            tx,
            OpenPanel { thread: thread.clone(), panel: Opened::File { path, line: None } },
        );
    }
}

pub fn header(app: &App, thread: &ThreadRef, file: usize, collapsed: bool) -> El {
    let c = &app.colors;
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return row() };
    let Some(entry) = panel.entry(file) else { return row() };
    let group = format!("diff-file-{file}");
    let on = |run: fn(&mut App, &mut Tx, &ThreadRef, usize)| {
        let thread = thread.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread, file)
    };
    let previous = entry.previous.as_ref().map(|previous| {
        row()
            .key("previous")
            .min_w(0.0)
            .shrink()
            .gap(6.0)
            .items_center()
            .child(path_label(app, previous))
            .child(icon(Icon::ArrowRight, 12.0).color(c.text_faint))
    });
    let mut path = row().min_w(0.0).shrink().items_center().child(path_label(app, &entry.path));
    if entry.status != FileStatus::Deleted {
        path = path
            .key(format!("diff-path-{file}"))
            .cursor(Cursor::Pointer)
            .role("link")
            .label(t(app, "Open file", &[]))
            .on_press(on(open));
    }
    let copy = {
        let path = entry.path.clone();
        let label = t(app, "Copy file path", &[]);
        copy_button(app, &format!("diff-copy-{file}"), &label, ButtonSize::Micro, move |_| {
            path.clone()
        })
    };
    let mark = viewed_box(app, thread, file, panel.is_viewed(entry));
    let (letter, hue) = status_mark(app, entry.status);
    let status = (entry.status != FileStatus::Modified)
        .then(|| text(letter).key("status").font(font::TINY_MEDIUM).color(hue));
    let menu = thread.clone();
    let toggle_label = if collapsed { "Expand diff" } else { "Collapse diff" };
    row()
        .key(group.clone())
        .w_full()
        .h(HEADER_HEIGHT)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .fill(c.surface)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .hover_fill(c.row_hover)
        .hover_group()
        .role("button")
        .label(t(app, toggle_label, &[]))
        .expanded(!collapsed)
        .on_press(on(toggle))
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            app.get_mut::<Diffs>().panel_mut(&menu).menu = Some(file);
            t3_ui::open_menu_at(app, tx, MENU, [press.x, press.y]);
        })
        .child(t3_ui::disclosure_chevron(app, !collapsed, 14.0))
        .child(t3_ui::file_icon(&entry.path, 16.0))
        .children(previous)
        .child(path)
        .children(status)
        .child(t3_ui::motion::reveal_on_hover(copy, group).key("copy-path"))
        .child(row().key("gap").grow(1.0))
        .child(stat(app, entry.added, entry.removed).key("stat"))
        .child(mark)
}

fn viewed_box(app: &App, thread: &ThreadRef, file: usize, on: bool) -> El {
    let owner = thread.clone();
    let set = std::rc::Rc::new(move |app: &mut App, on: bool, tx: &mut Tx| {
        let panel = app.get::<Diffs>().panel(&owner);
        let pinned = panel.is_some_and(|panel| panel.diff.sticky_file() == Some(file));
        viewed::set(app, &owner, file, on);
        if on && pinned {
            app.get_mut::<Diffs>().panel_mut(&owner).diff.scroll_to_file(file, tx);
        }
        load::fill(app, &owner);
    });
    let label = t(app, "Viewed", &[]);
    let words = text(label.clone()).font(font::SMALL).color(app.colors.text_muted);
    let press = set.clone();
    let mark = Toggle::new(format!("diff-viewed-{file}"), label, on)
        .hide_label()
        .on_change(move |app, on, tx| set(app, on, tx))
        .checkbox(app);
    // The words are part of the target, though only the box is a stop for the keyboard.
    row().key("viewed").gap(6.0).items_center().child(mark).child(
        words.on_press(move |app: &mut App, tx: &mut Tx| press(app, !on, tx)).focusable(false),
    )
}

/// What a file without lines says in their place.
pub fn note(app: &App, thread: &ThreadRef, file: usize, width: f32) -> El {
    let c = &app.colors;
    let say = |words: &str| text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap();
    let line =
        |content: El| row().w_full().px(16.0).py(12.0).gap(10.0).items_center().child(content);
    let Some(panel) = app.get::<Diffs>().panel(thread) else { return row() };
    let Some(entry) = panel.entry(file) else { return row() };
    match (&entry.patch, &entry.picture) {
        (Patch::Waiting | Patch::Loading, _) => line(say("Loading changes...").color(c.text_faint)),
        (Patch::Failed(reason), _) => {
            let owner = thread.clone();
            let retry = Button::new(t(app, "Retry", &[]))
                .key(format!("diff-retry-{file}"))
                .size(ButtonSize::Xs)
                .on_press(move |app, _| load::retry(app, &owner, file));
            let reason =
                if reason.is_empty() { "No patch available for this selection." } else { reason };
            line(say(reason).shrink()).child(retry.build(app))
        }
        (_, Some(Picture::Ready { pixels, size })) => {
            picture::view(app, &entry.path, pixels, *size, width - 36.0)
        }
        (_, Some(Picture::Loading)) => line(say("Loading image...").color(c.text_faint)),
        _ if entry.cut => cut(app),
        _ if panel.diff.files()[file].binary => line(say("Binary file not shown")),
        _ if entry.status == FileStatus::Renamed => line(say("File renamed without changes.")),
        _ => line(say("No changes")),
    }
}

/// Under a file the server cut short.
pub fn cut(app: &App) -> El {
    let c = &app.colors;
    let words = "This file is too large to show in full. Counts include all changes.";
    row()
        .w_full()
        .px(16.0)
        .py(10.0)
        .gap(8.0)
        .items_center()
        .fill(c.surface)
        .child(icon(Icon::Info, 14.0).color(c.text_faint))
        .child(text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap().shrink())
}

pub fn menu(app: &App, thread: &ThreadRef, menu: Menu) -> Menu {
    let panel = app.get::<Diffs>().panel(thread);
    let Some((panel, file)) = panel.and_then(|panel| Some((panel, panel.menu?))) else {
        return menu;
    };
    let Some(entry) = panel.entry(file) else { return menu };
    let (full, path) = (absolute(app, thread, entry), entry.path.clone());
    let menu = if entry.status == FileStatus::Deleted {
        menu
    } else {
        let owner = thread.clone();
        let editors = editors::available(app, thread);
        let open_in = full.filter(|_| !editors.is_empty()).map(|full| {
            let items = editors.into_iter().map(move |(id, name)| {
                let (thread, full) = (owner.clone(), full.clone());
                MenuItem::new(name)
                    .key(id)
                    .on_select(move |app, tx| editors::open(app, tx, &thread, &full, id))
            });
            let items: Vec<MenuItem> = items.collect();
            MenuItem::new(t(app, "Open in editor", &[]))
                .icon(Icon::ExternalLink)
                .submenu(|menu| menu.items(items))
        });
        let owner = thread.clone();
        menu.item(
            MenuItem::new(t(app, "Open file", &[]))
                .icon(Icon::File)
                .on_select(move |app, tx| open(app, tx, &owner, file)),
        )
        .maybe(open_in)
    };
    menu.item(
        MenuItem::new(t(app, "Copy file path", &[]))
            .icon(Icon::Copy)
            .on_select(move |_, tx| t3_ui::copy(tx, path.clone())),
    )
}

/// Shown when every changed file is a hidden test.
pub fn only_tests(app: &App, hidden: usize) -> El {
    let c = &app.colors;
    let one = "{count} test file hidden";
    let words = t(
        app,
        if hidden == 1 { one } else { "{count} test files hidden" },
        &[("count", hidden.into())],
    );
    let show = text_button(app, "diff-show-tests", &t(app, "Show test files", &[]), |app, tx| {
        crate::panel::set_hide_tests(app, tx, false);
    });
    col().w_full().grow(1.0).center().child(
        row()
            .gap(8.0)
            .items_center()
            .child(text(words).font(font::SMALL).color(c.text_muted))
            .child(show.transition(motion::swap())),
    )
}
