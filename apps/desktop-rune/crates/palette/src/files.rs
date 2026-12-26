//! Files of the open project by name.

use serde_json::json;
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;

use crate::item::{Group, Item, Lead, Row, rows as grouped};
use crate::state::{palette, palette_mut, place, refresh, settled};
use crate::{paths, rank};

const TYPING_PAUSE: u64 = 80;
const LIMIT: usize = 200;

#[derive(PartialEq)]
struct Asked {
    environment: EnvironmentId,
    folder: String,
    query: String,
}

#[derive(Default)]
pub struct Files {
    /// The folder and text `found` is for.
    of: Option<Asked>,
    /// In the server's order.
    found: Vec<String>,
    waiting: bool,
    error: Option<String>,
}

/// Looks for what is typed. The rows of the text before stay until the answer is here.
pub fn ask(app: &mut App) {
    let Some(place) = place(app) else { return };
    let wanted = Asked {
        environment: place.environment.clone(),
        folder: place.folder,
        query: palette(app).typed().trim().to_owned(),
    };
    let files = &mut palette_mut(app).files;
    if files
        .of
        .as_ref()
        .is_some_and(|of| of.environment != wanted.environment || of.folder != wanted.folder)
    {
        files.of = None;
        files.found.clear();
    }
    files.waiting = files.of.as_ref() != Some(&wanted);
    files.error = None;
    if !files.waiting {
        return;
    }
    let delay = if wanted.query.is_empty() { 0 } else { TYPING_PAUSE };
    settled(app, delay, move |app, _| {
        let turn = palette(app).turn;
        let input = json!({
            "cwd": wanted.folder,
            "query": wanted.query,
            "limit": LIMIT,
            "kind": "file",
        });
        app.call(&place.environment, "projects.searchEntries", input, move |app, _, answer| {
            if palette(app).turn != turn {
                return;
            }
            let files = &mut palette_mut(app).files;
            files.waiting = false;
            match answer {
                Ok(value) => {
                    let entries = value["entries"].as_array().into_iter().flatten();
                    files.found =
                        entries.filter_map(|it| Some(it["path"].as_str()?.to_owned())).collect();
                    files.of = Some(wanted);
                }
                Err(error) => {
                    files.found.clear();
                    files.of = None;
                    files.error = Some(error.to_string());
                }
            }
            refresh(app, true);
        });
    });
}

pub fn rows(app: &App) -> Vec<Row> {
    let Some(place) = place(app) else { return Vec::new() };
    let typed = palette(app).typed().trim();
    let items = palette(app).files.found.iter().map(|path| {
        let (thread, file) = (place.thread.clone(), path.clone());
        let name = paths::name(path);
        let folder = paths::split(path).0.trim_end_matches('/');
        let mut item =
            Item::new(format!("file:{path}"), name, Lead::File(path.clone()), move |app, tx| {
                let panel = Panel::File { path: file.clone(), line: None };
                app.emit(tx, OpenPanel { thread: thread.clone(), panel });
            });
        item.note = Some(folder.to_owned()).filter(|folder| !folder.is_empty());
        item.marks = rank::letters(paths::name(typed), name);
        item
    });
    grouped(vec![Group::new("files", "", items.collect())])
}

pub fn empty(app: &App) -> String {
    let files = &palette(app).files;
    let text = match &files.error {
        _ if place(app).is_none() => "Open a project to search its files.",
        Some(why) => return why.clone(),
        None if files.waiting => "Searching workspace files…",
        None if palette(app).typed().trim().is_empty() => "No files found.",
        None => "No matching files.",
    };
    t(app, text, &[])
}
