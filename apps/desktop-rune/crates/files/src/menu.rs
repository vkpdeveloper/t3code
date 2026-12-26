//! The tree's menus.

use rune::{El, Tx, el};
use t3_core::App;
use t3_prefs::{server, t};
use t3_ui::{Icon, Menu, MenuItem, context_menu, editor_icon, open_menu_at};

use crate::actions;
use crate::state::{Browser, Root, browser_mut};
use crate::tree::{Path, Row};

const KEY: &str = "files-menu";

/// Opens the menu for `path` and whatever is selected along with it, or for the workspace.
pub fn open_on(app: &mut App, tx: &mut Tx, root: &Root, path: Option<&Path>, at: [f32; 2]) {
    let Some(browser) = browser_mut(app, root) else { return };
    match path {
        Some(path) if browser.selection.contains(path) => {}
        Some(path) => browser.selection.only(path.clone()),
        None => browser.selection.clear(),
    }
    open_menu_at(app, tx, KEY, at);
}

/// Draws the menu while it is open. Goes anywhere in the panel, and takes no room.
pub fn layer(app: &App, browser: &Browser) -> El {
    context_menu(app, KEY, el(), |menu| {
        let rows = browser.selection.roots(&browser.rows);
        match &*rows {
            [] => new_items(app, browser, menu, "".into()),
            rows => for_rows(app, browser, menu, rows),
        }
    })
}

fn for_rows(app: &App, browser: &Browser, menu: Menu, rows: &[&Row]) -> Menu {
    let root = &browser.root;
    let paths: Vec<Path> = rows.iter().map(|row| row.path.clone()).collect();
    let one = if let [row] = rows { Some(*row) } else { None };
    let file = one.filter(|row| !row.is_folder());

    let open = file.map(|row| {
        let (thread, path) = (browser.thread.clone(), row.path.clone());
        MenuItem::new(t!(app, "Open in new tab"))
            .icon(Icon::FileText)
            .on_select(move |app, tx| actions::open_file(app, tx, &thread, &path))
    });
    let look = one.filter(|_| cfg!(target_os = "macos") && browser.local).map(|row| {
        let (root, path) = (root.clone(), row.path.clone());
        MenuItem::new(t!(app, "Quick Look")).icon(Icon::Eye).shortcut("space").on_select(
            move |app, tx| {
                actions::quick_look(app, tx, &root, &path);
            },
        )
    });
    let mut menu = menu.maybe(open).maybe(look);
    if let Some(row) = one {
        menu = elsewhere(app, browser, menu, row);
    }
    let download = file.map(|row| {
        let (root, path) = (root.clone(), row.path.clone());
        MenuItem::new(t!(app, "Download"))
            .icon(Icon::Download)
            .on_select(move |app, tx| actions::download(app, tx, &root, path.clone()))
    });
    let (at, to_copy) = (root.clone(), paths.clone());
    let copy_path = MenuItem::new(t!(app, "Copy path"))
        .icon(Icon::Copy)
        .on_select(move |_, tx| actions::copy_paths(tx, &at, &to_copy));
    let to_mention = paths.clone();
    let copy_mention = MenuItem::new(t!(app, "Copy mention"))
        .icon(Icon::AtSign)
        .on_select(move |_, tx| actions::copy_mentions(tx, &to_mention));
    let (thread, to_add) = (browser.thread.clone(), paths.clone());
    let add = MenuItem::new(t!(app, "Add to chat"))
        .icon(Icon::MessageSquarePlus)
        .on_select(move |app, tx| actions::add_to_chat(app, tx, &thread, &to_add));
    menu = menu.maybe(download).item(copy_path).item(copy_mention).item(add).separator();
    if let Some(row) = one {
        menu = new_items(app, browser, menu, row.folder().into()).separator();
    }
    if browser.local { change_items(app, root, menu, one, paths) } else { menu }
}

/// Ways to open something outside the app, on the server's machine.
fn elsewhere(app: &App, browser: &Browser, menu: Menu, row: &Row) -> Menu {
    let root = &browser.root;
    let config = server::config(app, &root.environment);
    let text = |key: &str| config.and_then(|config| config.get(key)?.as_str());
    let is_on = |key: &str| config.and_then(|config| config.get(key)?.as_bool()) == Some(true);
    let (managers, editors): (Vec<_>, Vec<_>) =
        actions::editors(app, root).into_iter().partition(|(id, _)| *id == "file-manager");

    let open = (browser.local && !managers.is_empty()).then(|| {
        let (root, path) = (root.clone(), row.path.clone());
        MenuItem::new(t!(app, "Open")).icon(Icon::ExternalLink).on_select(move |app, _| {
            let failed = t!(app, "Could not open file");
            actions::open_in(app, &root, &path, "file-manager", failed);
        })
    });
    let reveal = is_on("shellRevealInFileManager").then(|| {
        let (root, path) = (root.clone(), row.path.clone());
        let label = match text("shellRevealInFileManagerKind") {
            Some("finder") => t!(app, "Reveal in Finder"),
            Some("file-explorer") => t!(app, "Reveal in File Explorer"),
            _ => t!(app, "Reveal in Files"),
        };
        MenuItem::new(label)
            .icon(Icon::FolderOpen)
            .on_select(move |app, _| actions::reveal_in_file_manager(app, &root, &path))
    });
    let open_with = (!editors.is_empty()).then(|| {
        let items = editors.into_iter().map(|(id, name)| {
            let (root, path) = (root.clone(), row.path.clone());
            MenuItem::new(name).lead(editor_icon(app, id, 16.0)).on_select(move |app, _| {
                let failed = t!(app, "Could not open in {editor}", editor = name);
                actions::open_in(app, &root, &path, id, failed);
            })
        });
        MenuItem::new(t!(app, "Open with"))
            .icon(Icon::SquareArrowOutUpRight)
            .submenu(|menu| menu.items(items))
    });
    menu.maybe(open).maybe(reveal).maybe(open_with)
}

/// What can be put in `folder`. A server on another machine only takes new files.
pub fn new_items(app: &App, browser: &Browser, menu: Menu, folder: Path) -> Menu {
    let new = |label: String, icon, is_folder| {
        let (root, folder) = (browser.root.clone(), folder.clone());
        MenuItem::new(label).icon(icon).on_select(move |app, tx| {
            actions::start_new(app, tx, &root, folder.clone(), is_folder);
        })
    };
    let menu = menu.item(new(t!(app, "New file"), Icon::Plus, false));
    if !browser.local {
        return menu;
    }
    let (root, into) = (browser.root.clone(), folder.clone());
    let upload = MenuItem::new(t!(app, "Upload files"))
        .icon(Icon::Upload)
        .on_select(move |app, tx| actions::choose_upload(app, tx, &root, into.clone()));
    menu.item(new(t!(app, "New folder"), Icon::FolderPlus, true)).item(upload)
}

fn change_items(app: &App, root: &Root, menu: Menu, one: Option<&Row>, paths: Vec<Path>) -> Menu {
    let rename = one.map(|row| {
        let (root, row) = (root.clone(), row.clone());
        MenuItem::new(t!(app, "Rename"))
            .icon(Icon::Pencil)
            .shortcut("f2")
            .on_select(move |app, tx| actions::start_rename(app, tx, &root, &row))
    });
    let (at, to_copy) = (root.clone(), paths.clone());
    let duplicate = MenuItem::new(t!(app, "Duplicate"))
        .icon(Icon::Files)
        .on_select(move |app, _| actions::duplicate(app, &at, &to_copy));
    let root = root.clone();
    let delete = MenuItem::new(t!(app, "Delete"))
        .icon(Icon::Trash2)
        .shortcut(if cfg!(target_os = "macos") { "mod+backspace" } else { "delete" })
        .danger()
        .on_select(move |app, tx| actions::delete(app, tx, &root, paths.clone()));
    menu.maybe(rename).item(duplicate).item(delete)
}
