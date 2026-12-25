//! Choosing a folder on a machine: its folders as you type, from the server.

use std::collections::HashMap;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::{server, t};
use t3_ui::Icon;

use crate::item::{Group, Item, Lead, Row, rows as grouped};
use crate::paths;
use crate::state::{Page, Purpose, palette, palette_mut, place, refresh, retype};

/// What one folder has in it.
#[derive(Clone, Debug)]
pub enum Folder {
    Loading,
    Known(Vec<String>),
    Missing,
    Failed(String),
}

/// Folders looked at since the palette was opened at this page, by machine and path.
#[derive(Default)]
pub struct Listing {
    folders: HashMap<(EnvironmentId, String), Folder>,
    /// The last one with rows, shown while the next loads.
    shown: Vec<String>,
}

/// What the server is asked for: hidden folders only come when the name starts with a dot.
fn wanted(typed: &str) -> String {
    let (folder, leaf) = paths::split(typed);
    if leaf.starts_with('.') && !matches!(leaf, "." | "..") {
        format!("{folder}.")
    } else {
        folder.into()
    }
}

fn folder<'a>(app: &'a App, environment: &EnvironmentId, typed: &str) -> Option<&'a Folder> {
    palette(app).listing.folders.get(&(environment.clone(), wanted(typed)))
}

pub fn ask(app: &mut App, environment: &EnvironmentId) {
    let typed = palette(app).typed().to_owned();
    let path = wanted(&typed);
    if !paths::is_path(&path) {
        return;
    }
    let key = (environment.clone(), path.clone());
    let listing = &mut palette_mut(app).listing;
    match listing.folders.get(&key) {
        Some(Folder::Known(names)) => listing.shown = names.clone(),
        Some(Folder::Loading) => return,
        _ => {}
    }
    // Asked again even when it is known, as folders come and go.
    if !matches!(listing.folders.get(&key), Some(Folder::Known(_))) {
        listing.folders.insert(key.clone(), Folder::Loading);
    }
    let mut input = json!({ "partialPath": path });
    if let Some(place) = place(app).filter(|place| place.environment == *environment) {
        input["cwd"] = json!(place.folder);
    }
    app.call(environment, "filesystem.browse", input, move |app, _, answer| {
        let folder = read(answer);
        let current = wanted(palette(app).typed()) == key.1;
        let listing = &mut palette_mut(app).listing;
        if let (Folder::Known(names), true) = (&folder, current) {
            listing.shown = names.clone();
        }
        listing.folders.insert(key, folder);
        if matches!(palette(app).page(), Page::Folder(..)) {
            refresh(app, false);
        }
    });
}

fn read(answer: Result<Value, RpcError>) -> Folder {
    match answer {
        Ok(value) => {
            let entries = value["entries"].as_array().into_iter().flatten();
            Folder::Known(entries.filter_map(|it| Some(it["name"].as_str()?.to_owned())).collect())
        }
        Err(RpcError::Failed(error)) if error["pathMissing"] == true => Folder::Missing,
        Err(error) => Folder::Failed(error.to_string()),
    }
}

/// Forgets what was listed, so the next visit sees new folders.
pub fn forget(app: &mut App) {
    palette_mut(app).listing = Listing::default();
}

/// The part of the last name that filters. A clone keeps its own name there.
fn filter_of<'a>(purpose: &Purpose, typed: &'a str) -> &'a str {
    let leaf = paths::split(typed).1;
    match purpose {
        Purpose::Clone(clone) if leaf == paths::name(&clone.folder) => "",
        _ => leaf,
    }
}

/// The path after going into `name`. For a clone, its own name stays at the end.
fn enter(purpose: &Purpose, typed: &str, name: &str) -> String {
    let inside = paths::as_folder(&paths::join(paths::split(typed).0, name));
    match purpose {
        Purpose::Clone(clone) if !clone.folder.is_empty() => paths::join(&inside, &clone.folder),
        _ => inside,
    }
}

fn above(purpose: &Purpose, typed: &str) -> Option<String> {
    let parent = paths::parent(paths::split(typed).0)?;
    Some(match purpose {
        Purpose::Clone(clone) if !clone.folder.is_empty() => paths::join(&parent, &clone.folder),
        _ => parent,
    })
}

pub fn rows(app: &App, _: &EnvironmentId, purpose: &Purpose, typed: &str) -> Vec<Row> {
    let mut items = Vec::new();
    if !paths::is_path(typed) {
        return Vec::new();
    }
    let icon = |icon| Lead::Icon(icon);
    let go = |to: String| move |app: &mut App, tx: &mut Tx| retype(app, tx, &to);
    if let Some(up) = above(purpose, typed) {
        items.push(Item::new("folder:..", "..", icon(Icon::CornerLeftUp), go(up)).stays());
    }
    let filter = filter_of(purpose, typed).to_lowercase();
    let names = palette(app).listing.shown.iter().filter(|name| {
        name.to_lowercase().starts_with(&filter)
            && (filter.starts_with('.') || !name.starts_with('.'))
    });
    items.extend(names.map(|name| {
        let run = go(enter(purpose, typed, name));
        let mut item = Item::new(format!("folder:{name}"), name, icon(Icon::Folder), run).stays();
        if !filter.is_empty() {
            item.marks = crate::rank::letters(&filter, name);
        }
        item
    }));
    grouped(vec![Group::new("directories", t(app, "Directories", &[]), items)])
}

/// Completes the folder that is highlighted, or the first that fits.
pub fn complete(app: &mut App, tx: &mut Tx) -> bool {
    let state = palette(app);
    let folders = |row: &&Row| matches!(row, Row::Item(item) if item.key != "folder:..");
    let row = state.at.and_then(|at| state.rows.get(at)).filter(folders);
    let Some(Row::Item(item)) = row.or_else(|| state.rows.iter().find(folders)) else {
        return false;
    };
    let run = item.run.clone();
    run(app, tx);
    true
}

/// Whether the typed path is there. None while it is not known.
pub fn exists(app: &App, environment: &EnvironmentId, typed: &str) -> Option<bool> {
    let leaf = paths::split(typed).1;
    match folder(app, environment, typed)? {
        Folder::Loading | Folder::Failed(_) => None,
        Folder::Missing => Some(false),
        Folder::Known(names) => {
            Some(matches!(leaf, "" | "." | ".." | "~") || names.iter().any(|name| name == leaf))
        }
    }
}

pub fn empty(app: &App, environment: &EnvironmentId, purpose: &Purpose) -> String {
    let typed = palette(app).typed();
    let relative = paths::is_relative(typed);
    let home = place(app).is_some_and(|place| place.environment == *environment);
    let text = match folder(app, environment, typed) {
        _ if relative && !home => "Relative paths require an active project.",
        Some(Folder::Failed(why)) => return why.clone(),
        Some(Folder::Loading) => "Loading folders...",
        _ if matches!(purpose, Purpose::Clone(_)) => {
            "Choose a destination path and press Enter to clone."
        }
        _ if exists(app, environment, typed) == Some(false) && *purpose == Purpose::AddProject => {
            "Press Enter to create this folder and add it as a project."
        }
        _ => "No matching folders.",
    };
    t(app, text, &[])
}

/// The folder a typed path means on that machine, with `~` written out. None when it is not a
/// path the machine can have.
pub fn resolve(app: &App, environment: &EnvironmentId, typed: &str) -> Result<String, String> {
    let config = server::config(app, environment);
    let word = |name: &str| config.and_then(|config| config.get(name)).and_then(Value::as_str);
    let platform = config.and_then(|config| config.get("environment"));
    let platform = platform.and_then(|it| it["platform"]["os"].as_str()).unwrap_or_default();
    let typed = typed.trim();
    let base = place(app).filter(|place| place.environment == *environment);
    if typed.is_empty() || !paths::is_path(typed) {
        return Err(t(app, "Enter a project path.", &[]));
    }
    if paths::is_windows(typed) && matches!(platform, "linux" | "darwin") {
        let text = "Windows-style paths are only supported on Windows environments.";
        return Err(t(app, text, &[]));
    }
    if paths::is_relative(typed) && base.is_none() {
        let text = "Relative paths require an active project in this environment.";
        return Err(t(app, text, &[]));
    }
    let path = paths::resolve(typed, base.as_ref().map(|place| place.folder.as_str()));
    Ok(match (path.strip_prefix('~'), word("homeDirectory")) {
        (Some(rest), Some(home)) => format!("{}{rest}", paths::without_end_slash(home)),
        _ => path,
    })
}
