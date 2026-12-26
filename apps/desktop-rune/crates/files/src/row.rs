//! One row of the tree, or a block of them on the move.

use rune::{
    Cursor, DragPayload, El, PayloadHover, PayloadHoverPhase, PointerPress, Tx, col, el, row, text,
};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{FieldSize, disclosure_chevron, file_icon, folder_icon, font, icon, input, motion};

use crate::FileDrag;
use crate::actions::{self, NAME_FIELD, SPRING_OPEN};
use crate::changes::Change;
use crate::state::{Browser, Item, Name, Naming, Root, browser, browser_mut, set_open};
use crate::tree::{Kind, Path, Row};
use crate::view::TREE;
use crate::{menu, path};

pub const ROW: f32 = 28.0;
const TOP_SPACE: f32 = 4.0;
const INDENT: f32 = 14.0;
const START: f32 = 8.0;
/// From the start of a row to its name: the chevron, the icon and the room after each.
const NAME: f32 = 14.0 + 6.0 + 16.0 + 6.0;
/// What is wrong with a name, under its field.
const PROBLEM: f32 = 20.0;

pub fn key(browser: &Browser, index: usize) -> String {
    match browser.item(index) {
        None => crate::state::TOP.into(),
        Some(Item::Row(row)) => row.key.to_string(),
        Some(Item::Block { rows, .. }) => {
            format!("block:{}", rows.first().map(|row| &*row.key).unwrap_or_default())
        }
    }
}

pub fn item(app: &App, root: &Root, index: usize) -> El {
    let Some(browser) = browser(app, root) else { return el() };
    match browser.item(index) {
        None => el().w_full().h(TOP_SPACE),
        Some(Item::Row(row)) => draw(app, browser, row, false),
        Some(Item::Block { rows, open, leaving }) => {
            let height: f32 = rows.iter().map(|row| height(browser, row)).sum();
            col()
                .w_full()
                .h(if open { height } else { 0.0 })
                .clip_y()
                .fold_glide(motion::LAYOUT)
                .children(rows.iter().map(|row| draw(app, browser, row, leaving)))
        }
    }
}

/// The name being typed at `row`, if one is.
fn naming<'a>(browser: &'a Browser, row: &Row) -> Option<&'a Naming> {
    browser.naming.as_ref().filter(|naming| match (&naming.name, &row.kind) {
        (Name::New { .. }, Kind::Draft { .. }) => true,
        (Name::Existing(path), Kind::File | Kind::Folder { .. }) => *path == row.path,
        _ => false,
    })
}

fn height(browser: &Browser, row: &Row) -> f32 {
    let has_problem = naming(browser, row).is_some_and(|naming| naming.error.is_some());
    if has_problem { ROW + PROBLEM } else { ROW }
}

fn draw(app: &App, browser: &Browser, row: &Row, leaving: bool) -> El {
    let line = match &row.kind {
        Kind::Failed(reason) => failed(app, browser, row, reason),
        _ => match naming(browser, row) {
            Some(naming) => name_field(app, browser, row, naming),
            None => entry(app, browser, row, leaving),
        },
    };
    col()
        .key(row.key.to_string())
        .w_full()
        .h(height(browser, row))
        .clip_y()
        .fold_glide(motion::LAYOUT)
        .child(line)
}

fn line(row_: &Row) -> El {
    row().w_full().h(ROW).items_center().gap(6.0).pl(START + row_.depth as f32 * INDENT).pr(8.0)
}

/// The chevron of a folder, or as much room, so names line up.
fn chevron(app: &App, row: &Row) -> El {
    let place = el().w(14.0).h(14.0);
    if row.is_folder() { place.child(disclosure_chevron(app, row.is_open(), 14.0)) } else { place }
}

fn mark(app: &App, name: &str, is_folder: bool) -> El {
    if is_folder { folder_icon(app, 16.0) } else { file_icon(name, 16.0) }
}

fn entry(app: &App, browser: &Browser, row: &Row, leaving: bool) -> El {
    let c = &app.colors;
    let changes = browser.changes.as_ref();
    let change = changes.and_then(|changes| changes.file(&row.path));
    let has_changes = row.is_folder() && changes.is_some_and(|c| c.is_inside(&row.path));
    let ink = if row.ignored { c.text_faint } else { c.text };
    let letter = change.map(|change| match change {
        Change::Added => ("A", c.success),
        Change::Edited => ("M", c.attention),
    });
    let label = match change.is_some() || has_changes {
        true => t!(app, "{name}, changed", name = row.name()),
        false => row.name().to_owned(),
    };
    // The row that takes its place may be drawn already, and the selection is on that one.
    let is_selected = !leaving && browser.selection.contains(&row.path);
    let is_cursor = browser.selection.cursor() == Some(&row.path);
    let is_target = row.is_folder() && browser.drop_on.as_ref() == Some(&row.path);
    let icon_el = mark(app, row.name(), row.is_folder());
    let is_loading = matches!(row.kind, Kind::Folder { loading: true, .. });
    // The marks at either end come and go. The keys keep one from turning into another.
    let mut line = line(row)
        .radius(8.0)
        .hover_fill(c.hover())
        .cursor(Cursor::Pointer)
        .role("treeitem")
        .label(label)
        .level(row.depth as u32 + 1)
        .a11y_selected(is_selected);
    if row.is_folder() {
        line = line.expanded(row.is_open());
    }
    if is_cursor {
        line = line.focus_ring_for(TREE, 1.5, -1.5, c.focus);
    }
    if is_target {
        line = line.fill(c.accent_soft()).border(1.0, c.row_selected_border);
    } else if is_selected && browser.selection.len() == 1 {
        line = line.child(motion::selection(app, TREE, 8.0));
    } else if is_selected {
        line = line.fill(c.accent_soft()).hover_fill(c.accent_soft());
    }
    let line = line
        .child(chevron(app, row).key("chevron"))
        .child(if row.ignored { icon_el.opacity(0.55) } else { icon_el }.key("icon"))
        .child(
            text(row.name()).key("name").font(font::ROW).color(ink).truncate().shrink().grow(1.0),
        )
        .children(is_loading.then(|| {
            let mark = icon(t3_ui::Icon::LoaderCircle, 12.0).color(c.text_faint);
            mark.help(t!(app, "Loading\u{2026}")).key("loading")
        }))
        .children(letter.map(|(letter, hue)| {
            end(text(letter).font(font::TINY_MEDIUM).color(hue)).key("letter")
        }))
        .children(
            has_changes.then(|| end(el().size(5.0, 5.0).radius(2.5).fill(c.attention)).key("dot")),
        );
    interactive(line, browser, row)
}

/// The marks at the end of the rows stand in one column.
fn end(mark: El) -> El {
    rune::row().w(14.0).h_full().center().child(mark)
}

fn interactive(line: El, browser: &Browser, row: &Row) -> El {
    let root = browser.root.clone();
    let (at, path) = (root.clone(), row.path.clone());
    let line = line.on_press(move |app: &mut App, tx: &mut Tx| pressed(app, tx, &at, &path));
    let (at, path) = (root.clone(), row.path.clone());
    let line = if row.is_folder() {
        line
    } else {
        let (thread, file) = (browser.thread.clone(), row.path.clone());
        line.on_double_press(move |app: &mut App, tx: &mut Tx| {
            actions::open_file(app, tx, &thread, &file);
        })
    };
    let line = line.on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
        menu::open_on(app, tx, &at, Some(&path), [press.x, press.y]);
    });
    let (at, path) = (root.clone(), row.path.clone());
    let line = line
        .on_drag_payload(move |app: &App| {
            let browser = self::browser(app, &at)?;
            let paths = dragged(browser, &path);
            Some(DragPayload::new(FileDrag { thread: browser.thread.clone(), paths }))
        })
        .on_payload_drag_end(clear_target(root.clone()));
    // Takes over once the drag leaves the window.
    let (at, path) = (root.clone(), row.path.clone());
    let line = line.drag_out(move |app: &App| {
        let browser = self::browser(app, &at)?;
        actions::carry(app, browser, &dragged(browser, &path))
    });
    let line = match browser.selection.len() {
        count if count > 1 && browser.selection.contains(&row.path) => {
            line.drag_preview_label(count.to_string() + " \u{d7} " + path::name(&row.path))
        }
        _ => line.drag_preview_label(path::name(&row.path)),
    };
    if browser.local { drop_target(line, root, row.folder().into()) } else { line }
}

fn clear_target(root: Root) -> impl Fn(&mut App, rune::PayloadDragOutcome, &mut Tx) {
    move |app, _, tx| point_at(app, tx, &root, None)
}

/// A drag takes the whole selection when it starts on it.
fn dragged(browser: &Browser, path: &Path) -> Vec<Path> {
    if browser.selection.contains(path) {
        browser.selection.roots(&browser.rows).iter().map(|row| row.path.clone()).collect()
    } else {
        vec![path.clone()]
    }
}

/// Takes files from the tree and from outside the app into `folder`.
pub fn drop_target(target: El, root: Root, folder: Path) -> El {
    let (over, into) = ((root.clone(), folder.clone()), (root.clone(), folder.clone()));
    let (from_disk, to_disk) = ((root.clone(), folder.clone()), (root, folder));
    target
        .accepts_payload(|_: &App, payload| payload.is::<FileDrag>())
        .on_payload_hover(move |app: &mut App, hover: &PayloadHover, tx: &mut Tx| {
            let (root, folder) = &over;
            let paths = hover.payload().downcast_ref::<FileDrag>().map(|drag| &*drag.paths);
            let can_go = paths.is_some_and(|paths| actions::can_move(paths, folder));
            hovered(app, tx, root, folder, can_go && hover.phase() != PayloadHoverPhase::Leave);
        })
        .on_payload_drop_as(move |app: &mut App, drag: &FileDrag, _, tx: &mut Tx| {
            let (root, folder) = &into;
            point_at(app, tx, root, None);
            if actions::can_move(&drag.paths, folder) {
                actions::move_into(app, root, &drag.paths, folder);
            }
        })
        .on_drop_hover(move |app: &mut App, is_over, tx: &mut Tx| {
            let (root, folder) = &from_disk;
            hovered(app, tx, root, folder, is_over);
        })
        .on_drop_files(move |app: &mut App, files: &[std::path::PathBuf], tx: &mut Tx| {
            let (root, folder) = &to_disk;
            point_at(app, tx, root, None);
            actions::upload(app, root, files.to_vec(), folder);
        })
}

fn hovered(app: &mut App, tx: &mut Tx, root: &Root, folder: &Path, is_over: bool) {
    let Some(browser) = browser(app, root) else { return };
    let was_over = browser.drop_on.as_ref() == Some(folder);
    if is_over == was_over {
        return tx.live_only();
    }
    // The scroll bar hears the same movement and says it changes nothing on screen, which would
    // hold this back, so it goes in on its own.
    if let Some(handle) = app.handle.clone() {
        let (root, folder) = (root.clone(), folder.clone());
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let now = self::browser(app, &root).and_then(|browser| browser.drop_on.as_ref());
            // By now it may be over another folder, which this one leaving must not clear.
            if is_over || now == Some(&folder) {
                point_at(app, tx, &root, is_over.then_some(folder));
            }
        });
    }
    tx.live_only();
    if !is_over || folder.is_empty() {
        return;
    }
    let (root, folder) = (root.clone(), folder.clone());
    t3_ui::after(app, SPRING_OPEN, move |app, tx| {
        let rests = self::browser(app, &root).is_some_and(|browser| {
            browser.drop_on.as_ref() == Some(&folder)
                && !browser.shown_tree().open.contains(&folder)
        });
        if rests { set_open(app, tx, &root, &folder, true) } else { tx.live_only() }
    });
}

fn point_at(app: &mut App, tx: &mut Tx, root: &Root, folder: Option<Path>) {
    if let Some(browser) = browser_mut(app, root).filter(|browser| browser.drop_on != folder) {
        browser.drop_on = folder;
        tx.animated();
    }
}

fn pressed(app: &mut App, tx: &mut Tx, root: &Root, path: &Path) {
    tx.focus(TREE, false);
    let mods = tx.mods();
    let Some(browser) = browser_mut(app, root) else { return };
    if mods.shift {
        browser.selection.extend(&browser.rows, path.clone());
        return;
    }
    if mods.cmd {
        browser.selection.toggle(path.clone());
        return;
    }
    browser.selection.only(path.clone());
    activate(app, tx, root, path);
}

/// Opens a file, or opens or closes a folder.
pub fn activate(app: &mut App, tx: &mut Tx, root: &Root, path: &Path) {
    let Some(browser) = browser(app, root) else { return };
    let thread = browser.thread.clone();
    match browser.rows.iter().find(|row| row.is_entry() && row.path == *path) {
        Some(row) if row.is_folder() => {
            let open = !row.is_open();
            set_open(app, tx, root, path, open);
        }
        Some(_) => app.emit(tx, crate::PreviewFile { thread, path: path::unambiguous(path) }),
        None => {}
    }
}

fn failed(app: &App, browser: &Browser, row: &Row, reason: &str) -> El {
    let c = &app.colors;
    let (root, folder) = (browser.root.clone(), row.path.clone());
    let reason = match reason {
        "" => t!(app, "Unable to load folder."),
        reason => reason.to_owned(),
    };
    line(row)
        .radius(8.0)
        .hover_fill(c.hover())
        .cursor(Cursor::Pointer)
        .help(reason.clone())
        .child(chevron(app, row))
        .child(
            rune::row().w(16.0).center().child(icon(t3_ui::Icon::RefreshCw, 12.0).color(c.error)),
        )
        .child(text(reason).font(font::SMALL).color(c.text_muted).truncate().shrink())
        .on_press(move |app: &mut App, tx: &mut Tx| set_open(app, tx, &root, &folder, true))
}

fn name_field(app: &App, browser: &Browser, row: &Row, naming: &Naming) -> El {
    let is_folder = row.is_folder() || matches!(row.kind, Kind::Draft { folder: true });
    let label = match &naming.name {
        Name::Existing(_) => t!(app, "Rename"),
        Name::New { folder: true, .. } => t!(app, "Folder name"),
        Name::New { .. } => t!(app, "File name"),
    };
    let [edited, submitted, left, keyed] = std::array::from_fn(|_| browser.root.clone());
    let field = input(&naming.edit, label, FieldSize::Compact)
        .height(24.0)
        .invalid(naming.error.is_some())
        .autofocus()
        .on_edit_opt(move |app: &mut App| {
            browser_mut(app, &edited)?.naming.as_mut().map(|naming| &mut naming.edit)
        })
        .on_submit(move |app: &mut App, tx: &mut Tx| actions::finish_naming(app, tx, &submitted))
        .on_blur(move |app: &mut App, tx: &mut Tx| actions::leave_naming(app, tx, &left))
        .on_key(move |app: &mut App, event, tx: &mut Tx| {
            let is_escape = event.key == rune::Key::Escape;
            if is_escape {
                actions::cancel_naming(app, tx, &keyed);
            }
            is_escape
        })
        .build(&app.kit)
        .key(NAME_FIELD);
    let field = line(row)
        .pr(2.0)
        .child(chevron(app, row))
        .child(mark(app, naming.edit.text.trim(), is_folder))
        .child(el().grow(1.0).min_w(0.0).child(field));
    let problem = naming.error.as_ref().map(|problem| {
        let start = START + row.depth as f32 * INDENT + NAME;
        let words = text(problem.clone()).font(font::TINY).color(app.colors.error);
        rune::row().w_full().h(PROBLEM).items_center().pl(start).child(words.truncate().shrink())
    });
    col().w_full().child(field).children(problem)
}
