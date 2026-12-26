//! Views and edits one file in the right panel.
//!
//! [`panel`] draws any file of a thread's project, or of its computer, by what it is: code in an
//! editor that saves on its own, markdown, pictures, sound, video, fonts, archives, databases, and
//! everything `t3-documents` knows. Open files are kept by project and path, so a file shown
//! from two threads of one project is one draft. [`crate::save::Saves`] decides when a draft is
//! written; the server's revision check decides whether it may replace what is on disk.

use rune::ScrollSpec;
use rune::{Cx, El, Tx, col, el};
use t3_core::intent::{Connected, OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_store::DetailChanged;

mod actions;
mod archive;
mod asset;
mod database;
mod editor;
mod find;
mod header;
mod kind;
mod large;
mod load;
mod media;
mod packed;
mod picture;
mod save;
mod selection;
mod sqlite;
mod state;
mod states;
mod text;
mod write;

pub use write::{before_quit, flush_all};

use kind::Kind;
use state::{Content, FileKey, Files, OpenFile, TextFile, locate, work_seen};

/// Emitted when the first change to a file starts a draft.
pub struct Editing(pub ThreadRef);

pub fn register(app: &mut App) {
    app.insert(Files::default());
    app.on::<Connected>(|app, tx, Connected(environment)| {
        let files = app.get_mut::<Files>();
        files.grants.remove(environment);
        files.asking_grants.remove(environment);
        // What was asked before the connection dropped will not be answered.
        for (_, file) in files.open.iter_mut().filter(|(key, _)| key.environment == *environment) {
            (file.stale, file.loading) = (true, false);
        }
        write::resume(app, tx, environment);
    });
    app.on::<DetailChanged>(|app, _, DetailChanged(thread)| {
        let Some(seen) = work_seen(app, thread) else { return };
        for file in app.get_mut::<Files>().open.values_mut() {
            if file.thread == *thread && file.seen.as_ref() != Some(&seen) {
                file.stale = true;
                file.seen = Some(seen.clone());
            }
        }
    });
    app.on::<OpenPanel>(|app, tx, open| {
        if let Panel::File { path, line: Some(line) } = &open.panel {
            reveal(app, tx, &open.thread, path, *line);
        }
    });
}

/// Brings a line, counted from 1, into view and marks it, now or once the file has loaded.
pub fn reveal(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: &str, line: u32) {
    let Some(key) = locate(app, thread, path) else { return };
    if app.get::<Files>().file(&key).is_none() {
        load::load(app, tx, &key, thread);
    }
    if let Some(file) = app.get_mut::<Files>().file_mut(&key) {
        file.reveal = Some(line.max(1));
        file.source = true;
    }
}

/// Whether the file holds changes that are not on disk yet.
pub fn is_pending(app: &App, thread: &ThreadRef, path: &str) -> bool {
    let key = locate(app, thread, path);
    key.and_then(|key| app.get::<Files>().file(&key)).is_some_and(OpenFile::has_draft)
}

/// Reads the file again. Call it when the person refreshes the files list.
pub fn refresh(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: &str) {
    if let Some(key) = locate(app, thread, path) {
        write::reload(app, tx, &key);
    }
}

/// Saves waiting changes now. Call it when the file's tab closes.
pub fn flush(app: &mut App, thread: &ThreadRef, path: &str) {
    if let Some(key) = locate(app, thread, path) {
        write::flush(app, &key);
    }
}

pub fn panel(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, path: &str) -> El {
    let page = col().w_full().h_full().min_h(0.0).fill(app.colors.canvas);
    let Some(key) = locate(app, thread, path) else { return page.child(states::loading(app)) };
    let files = app.get::<Files>();
    if files.touch(&key)
        && let Some(handle) = &app.handle
    {
        let (key, thread) = (key.clone(), thread.clone());
        handle.update(move |app: &mut App, tx| load::load(app, tx, &key, &thread));
    }
    let shown = key.clone();
    // A file that comes back into view may have changed since it was read.
    let page = page.key(key.id()).on_mount(move |app: &mut App, _| {
        if let Some(file) = app.get_mut::<Files>().file_mut(&shown) {
            file.stale |= !file.loading;
        }
    });
    let file = files.file(&key);
    let Some(grants) = files.grants.get(&key.environment) else {
        if !app.environments.contains_key(&key.environment) {
            let message = t3_prefs::t(app, "This environment is not connected.", &[]);
            return page.child(states::failure(app, &key, message, false));
        }
        return page.child(states::checking(app));
    };
    if !grants.read {
        let message = t3_prefs::t(app, "This connection cannot read host files.", &[]);
        return page.child(states::failure(app, &key, message, false));
    }
    let page = page.child(header::view(app, cx, &key, file));
    let Some(file) = file else { return page.child(states::loading(app)) };
    editor::settle_reveal(app, cx, &key, file);
    let text = match &file.content {
        Content::Text(text) => Some(&**text),
        _ => None,
    };
    let keys = key.clone();
    page.children(states::strips(app, &key, file, text)).child(body(app, cx, &key, file)).on_key(
        move |app: &mut App, event, tx: &mut Tx| {
            let has_text = app.get::<Files>().file(&keys).is_some_and(|file| {
                matches!(file.content, Content::Large(_))
                    || matches!(file.content, Content::Text(_)) && !actions::is_rendered(app, file)
            });
            has_text && editor::on_key(app, tx, &keys, event)
        },
    )
}

fn body(app: &App, cx: &mut Cx<App>, key: &FileKey, file: &OpenFile) -> El {
    match &file.content {
        Content::Loading => states::loading(app),
        Content::Failed(failed) => states::failed(app, key, failed),
        Content::Text(text) if actions::is_rendered(app, file) => {
            rendered(app, cx, key, file, text)
        }
        Content::Text(text) => editor::view(app, cx, key, file, text),
        Content::Large(large) => large::page(app, key, large),
        Content::Document(bytes) => {
            let viewer = t3_documents::viewer(app, cx, &key.path, bytes);
            el().w_full().grow(1.0).min_h(0.0).child(viewer)
        }
        Content::Image { image, zoom } => picture::image(app, cx, key, key.name(), image, zoom),
        Content::Media(media) => media::view(app, cx, key, media),
        Content::Font(families) => picture::typeface(app, key, families),
        Content::Archive(view) => packed::view(app, cx, key, view),
        Content::Database(view) => database::view(app, key, view),
    }
}

fn rendered(app: &App, cx: &mut Cx<App>, key: &FileKey, file: &OpenFile, text: &TextFile) -> El {
    if let Some(bytes) = text.table.as_ref().filter(|_| file.kind == Kind::Table) {
        let viewer = t3_documents::viewer(app, cx, &key.path, bytes);
        return el().w_full().grow(1.0).min_h(0.0).child(viewer);
    }
    let id = format!("{}:rendered", key.id());
    let drawing;
    let source = if file.kind == Kind::Mermaid {
        drawing = format!("```mermaid\n{}\n```", text.edit.text.trim_end());
        &drawing
    } else {
        &text.edit.text
    };
    let path = key.absolute();
    let folder = path.rfind(['/', '\\']).map_or("", |at| &path[..at]);
    let page = t3_markdown::document(app, cx, &id, source, Some(&file.thread), folder);
    let page = el().w_full().max_w(760.0).child(page);
    let page = col().w_full().items_center().px(24.0).py(20.0).child(page);
    let scroll = el().key(format!("{id}:scroll")).w_full().grow(1.0).min_h(0.0);
    scroll.scroll(ScrollSpec::default()).child(page)
}
