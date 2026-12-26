//! Opening a file and reading it again when it may have changed.

use std::sync::Arc;

use rune::{ImageCache, TextEdit, Tx};
use rune_kit::ImageZoom;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::{t, tr};

use crate::archive::{self, Archive};
use crate::asset::{self, Failure, MB, Purpose};
use crate::kind::Kind;
use crate::large::{self, LargeText};
use crate::media::Media;
use crate::save::Saves;
use crate::sqlite;
use crate::state::{
    ArchiveView, Content, Database, Failed, FileKey, Files, OpenFile, TextFile, waker, work_seen,
};
use crate::text::{self, NotText};

const DOCUMENT_LIMIT: u64 = 50 * MB;
const NOTEBOOK_LIMIT: u64 = 8 * MB;
const IMAGE_LIMIT: u64 = 100 * MB;
const FONT_LIMIT: u64 = 50 * MB;
/// Longer texts than this open in the plain viewer, which lays out only the lines in view.
const EDITOR_LIMIT: usize = 8 * MB as usize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileRead {
    contents: String,
    #[serde(default)]
    byte_length: u64,
    #[serde(default)]
    truncated: bool,
    exists: Option<bool>,
    #[serde(default)]
    read_only: bool,
}

/// Opens the file if it is not open, or reads it again.
pub fn load(app: &mut App, tx: &mut Tx, key: &FileKey, thread: &ThreadRef) {
    let seen = work_seen(app, thread);
    let files = app.get_mut::<Files>();
    files.answered(key);
    let file = files
        .open
        .entry(key.clone())
        .or_insert_with(|| OpenFile::new(thread.clone(), Kind::of(&key.path)));
    file.thread = thread.clone();
    file.stale = false;
    file.seen = seen;
    file.loading = true;
    file.request += 1;
    let (request, kind) = (file.request, file.kind);
    files.make_room();
    let Some(grants) = files.grants.get(&key.environment).copied() else {
        return check_access(app, tx, key);
    };
    if !grants.read {
        let message = t(app, "This connection cannot read host files.", &[]);
        return fail(app, key, request, Failed { message, fixed: true, ..Failed::default() });
    }
    if kind.is_text() { read(app, key, request) } else { address(app, key, request, kind) }
}

/// Reads every open file of this server once it is known what the connection may do.
fn check_access(app: &mut App, _tx: &mut Tx, key: &FileKey) {
    let environment = key.environment.clone();
    if !app.environments.contains_key(&environment)
        || !app.get_mut::<Files>().asking_grants.insert(environment.clone())
    {
        return;
    }
    asset::grants(app, &environment.clone(), move |app, tx, grants| {
        let files = app.get_mut::<Files>();
        files.asking_grants.remove(&environment);
        files.grants.insert(environment.clone(), grants);
        let waiting =
            files.open.iter().filter(|(key, file)| key.environment == environment && file.loading);
        let waiting: Vec<_> =
            waiting.map(|(key, file)| (key.clone(), file.thread.clone())).collect();
        for (key, thread) in waiting {
            load(app, tx, &key, &thread);
        }
        crate::write::resume(app, tx, &environment);
    });
}

fn current<'a>(app: &'a mut App, key: &FileKey, request: u64) -> Option<&'a mut OpenFile> {
    app.get_mut::<Files>().file_mut(key).filter(|file| file.request == request)
}

/// Shows `content` unless a newer read has begun.
fn show(app: &mut App, key: &FileKey, request: u64, content: Content) {
    if let Some(file) = current(app, key, request) {
        file.loading = false;
        file.content = content;
    }
}

fn fail(app: &mut App, key: &FileKey, request: u64, failed: Failed) {
    if let Some(file) = current(app, key, request) {
        file.loading = false;
        // The person's text matters more than the reason the file behind it cannot be read.
        if !file.has_draft() {
            file.content = Content::Failed(failed);
        }
    }
}

fn read(app: &mut App, key: &FileKey, request: u64) {
    let payload = json!({ "cwd": key.cwd, "relativePath": key.path });
    let reply = {
        let key = key.clone();
        move |app: &mut App, tx: &mut Tx, result: Result<Value, RpcError>| {
            let read = result.and_then(|value| {
                serde_json::from_value::<FileRead>(value)
                    .map_err(|error| RpcError::Defect(error.to_string().into()))
            });
            match read {
                Ok(read) => show_text(app, tx, &key, request, read),
                Err(RpcError::Failed(error)) if error["failure"] == "binary_file" => {
                    if let Some(file) = current(app, &key, request) {
                        file.kind = Kind::Binary;
                        address(app, &key, request, Kind::Binary);
                    }
                }
                Err(error) => {
                    let failed = read_failure(app, &key, &error);
                    fail(app, &key, request, failed);
                }
            }
        }
    };
    app.call(&key.environment, "projects.readFile", payload, reply);
}

fn read_failure(app: &App, key: &FileKey, error: &RpcError) -> Failed {
    let RpcError::Failed(error) = error else {
        return Failed { message: error.to_string(), ..Failed::default() };
    };
    let message = match (error["failure"].as_str(), error["operation"].as_str()) {
        (Some("path_not_file"), _) => {
            "The path is a directory or special file, not a regular file."
        }
        (Some("binary_file"), _) => "The file is binary and cannot be displayed as text.",
        (Some("workspace_path_outside_root"), _) => "The requested path is outside the workspace.",
        (Some("resolved_path_outside_root"), _) => {
            "The path resolves to a location outside the workspace."
        }
        (Some("operation_failed"), Some("realpath-workspace-root")) => {
            "The workspace folder could not be accessed."
        }
        (Some("operation_failed"), _) => {
            "The file could not be accessed or read. It may be missing or inaccessible."
        }
        _ => {
            let message = error["message"].as_str().unwrap_or("Could not read this file.");
            return Failed { message: message.to_owned(), ..Failed::default() };
        }
    };
    let path = error["resolvedPath"].as_str().or(error["operationPath"].as_str());
    Failed {
        message: t(app, message, &[]),
        attempted: Some(path.map_or_else(|| key.absolute(), str::to_owned)),
        folder: (!key.is_host()).then(|| key.cwd.to_string()),
        ..Failed::default()
    }
}

fn show_text(app: &mut App, tx: &mut Tx, key: &FileKey, request: u64, read: FileRead) {
    if read.exists == Some(false) {
        let message = t!(app, "'{path}' does not exist.", path = key.path.to_string());
        return fail(app, key, request, Failed { message, ..Failed::default() });
    }
    let Some(file) = current(app, key, request) else { return };
    file.loading = read.truncated;
    let is_table = file.kind == Kind::Table;
    match &mut file.content {
        // Reading a long file again keeps the whole text in view until the new one is here.
        Content::Large(_) if read.truncated => {}
        Content::Text(text) if read.truncated && !text.truncated => text.read_only = true,
        Content::Text(text) if !text.truncated => {
            text.read_only = read.read_only;
            // A draft stays; saving it finds out whether the file changed underneath.
            if !text.saves.is_pending() && text.loaded != read.contents {
                text.replace(read.contents);
                text.bytes = read.byte_length;
                text.table = is_table.then(|| text.edit.text.as_bytes().into());
            }
        }
        content => {
            let mut text = TextFile::new(read.contents, read.byte_length);
            text.truncated = read.truncated;
            text.read_only = read.read_only || read.truncated;
            text.table = is_table.then(|| text.edit.text.as_bytes().into());
            *content = Content::Text(Box::new(text));
        }
    }
    if read.truncated {
        address(app, key, request, Kind::Text);
    }
    crate::find::refresh(app, tx, key);
}

impl TextFile {
    pub fn new(loaded: String, bytes: u64) -> Self {
        Self {
            edit: TextEdit::new(text::uniform(&loaded)),
            loaded,
            bytes,
            truncated: false,
            read_only: false,
            saves: Saves::default(),
            timer: false,
            layout: Default::default(),
            commenting: None,
            moves: 0,
            table: None,
        }
    }

    /// Takes a new text from disk. Undo would only lead back to a text that is gone.
    fn replace(&mut self, loaded: String) {
        let caret = self.edit.range().1;
        self.edit.replace_text(text::uniform(&loaded));
        let mut caret = caret.min(self.edit.text.len());
        while !self.edit.text.is_char_boundary(caret) {
            caret -= 1;
        }
        self.edit.set_caret(caret);
        self.loaded = loaded;
        self.commenting = None;
    }
}

/// Signs an address for the file and shows it by its kind.
fn address(app: &mut App, key: &FileKey, request: u64, kind: Kind) {
    let Some(file) = current(app, key, request) else { return };
    let thread = file.thread.clone();
    let purpose = match kind {
        Kind::Image | Kind::Audio | Kind::Video => Purpose::Show,
        _ => Purpose::Attachment,
    };
    let target = key.clone();
    asset::create(app, &thread, key, purpose, move |app, _, asset| {
        let key = target;
        let asset = match asset {
            Ok(asset) => asset,
            Err(error) => {
                let failed = Failed { message: unavailable(app, kind, error), ..Failed::default() };
                return fail(app, &key, request, failed);
            }
        };
        let Some(file) = current(app, &key, request) else { return };
        let unchanged = asset.file_revision.is_some() && asset.file_revision == file.revision;
        if unchanged
            && !matches!(file.content, Content::Failed(_) | Content::Loading)
            && !file.any_size
        {
            file.loading = false;
            return;
        }
        file.revision = asset.file_revision;
        let any_size = file.any_size;
        fetch(app, &key, request, kind, asset.url, any_size);
    });
}

fn unavailable(app: &App, kind: Kind, error: RpcError) -> String {
    let fallback = match kind {
        Kind::Image => "Unable to load workspace image.",
        Kind::Audio => "Unable to load audio.",
        _ => "This file is unavailable.",
    };
    match error {
        RpcError::Failed(error) => {
            error["message"].as_str().map_or_else(|| t(app, fallback, &[]), str::to_owned)
        }
        _ => t(app, fallback, &[]),
    }
}

/// What a download became on its own thread.
enum Fetched {
    Bytes(Vec<u8>),
    Font(Vec<u8>),
    Text(String, u64),
    Large(LargeText),
    Archive(Archive, u64),
    Database(Arc<[u8]>, Vec<sqlite::Table>, Option<sqlite::Rows>),
    Failed(&'static str),
}

fn fetch(app: &mut App, key: &FileKey, request: u64, kind: Kind, url: String, any_size: bool) {
    if matches!(kind, Kind::Audio | Kind::Video) {
        let media = Media::open(app, key, url, kind == Kind::Video);
        if let Some(file) = current(app, key, request) {
            file.loading = false;
            // A changed file waits until playback pauses.
            match &mut file.content {
                Content::Media(old) if old.player.is_playing() => old.next = Some(Box::new(media)),
                content => *content = Content::Media(Box::new(media)),
            }
        }
        return;
    }
    let limit = match kind {
        _ if any_size => u64::MAX - 1,
        Kind::Text => large::LIMIT,
        Kind::Image => IMAGE_LIMIT,
        Kind::Font => FONT_LIMIT,
        Kind::Document if key.path.ends_with(".ipynb") || key.path.ends_with(".rtf") => {
            NOTEBOOK_LIMIT
        }
        Kind::Document => DOCUMENT_LIMIT,
        _ => archive::MAX_BYTES,
    };
    let name = key.name().to_owned();
    let key = key.clone();
    let work = move |bytes: Vec<u8>| read_bytes(kind, &name, bytes);
    asset::download(app, url, limit, work, move |app, tx, result| match result {
        Ok(fetched) => show_fetched(app, tx, &key, request, kind, fetched),
        Err(Failure::TooLarge(size)) => {
            let message = t(app, "This file is too large to preview.", &[]);
            let failed = Failed { message, size, too_large: true, ..Failed::default() };
            // The start of a long text is already on screen and says it is only that.
            match current(app, &key, request) {
                Some(file) if matches!(file.content, Content::Text(_)) => file.loading = false,
                _ => fail(app, &key, request, failed),
            }
        }
        Err(Failure::Message(_)) => {
            let message = match kind {
                Kind::Image => "Unable to load workspace image.",
                _ => "The file could not be loaded. Close it and try again.",
            };
            let message = t(app, message, &[]);
            fail(app, &key, request, Failed { message, ..Failed::default() });
        }
    });
}

fn read_bytes(kind: Kind, name: &str, bytes: Vec<u8>) -> Fetched {
    let size = bytes.len() as u64;
    match kind {
        Kind::Image | Kind::Document => return Fetched::Bytes(bytes),
        Kind::Font => return Fetched::Font(bytes),
        _ => {}
    }
    let sqlite = kind == Kind::Sqlite || bytes.starts_with(b"SQLite format 3\0");
    if sqlite && kind != Kind::Text {
        let bytes: Arc<[u8]> = bytes.into();
        return match sqlite::tables(&bytes) {
            Ok(tables) => {
                let rows = tables.first().and_then(|it| sqlite::rows(&bytes, &it.name, 0).ok());
                Fetched::Database(bytes, tables, rows)
            }
            Err(message) => Fetched::Failed(message),
        };
    }
    let packed = bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"\x1f\x8b");
    if kind == Kind::Archive || (kind == Kind::Binary && packed) {
        return match Archive::open(name, bytes.into()) {
            Ok(archive) => Fetched::Archive(archive, size),
            Err(archive::Error::Message(message)) => Fetched::Failed(message),
            Err(archive::Error::Password(_)) => Fetched::Failed("This file requires a password."),
        };
    }
    match text::decode(&bytes) {
        Ok(text) if text.len() <= EDITOR_LIMIT => Fetched::Text(text, size),
        Ok(text) => match LargeText::new(text, size) {
            Ok(text) => Fetched::Large(text),
            Err(message) => Fetched::Failed(message),
        },
        Err(NotText::Binary) => Fetched::Failed("This file contains binary data."),
        Err(NotText::NotUtf8) => Fetched::Failed(
            "This file is not UTF-8 text. Open it in another app to view its contents.",
        ),
    }
}

fn show_fetched(
    app: &mut App,
    tx: &mut Tx,
    key: &FileKey,
    request: u64,
    kind: Kind,
    fetched: Fetched,
) {
    if current(app, key, request).is_none() {
        return;
    }
    let content = match fetched {
        Fetched::Failed(message) => {
            let message = t(app, message, &[]);
            let fixed = kind == Kind::Binary;
            return fail(app, key, request, Failed { message, fixed, ..Failed::default() });
        }
        Fetched::Bytes(bytes) if kind == Kind::Image => {
            let image = images(app).load(std::sync::Arc::<[u8]>::from(bytes));
            Content::Image { image, zoom: ImageZoom::new() }
        }
        Fetched::Bytes(bytes) => Content::Document(bytes.into()),
        Fetched::Font(bytes) => Content::Font(tx.add_font(bytes)),
        Fetched::Text(full, bytes) => {
            let Some(file) = current(app, key, request) else { return };
            file.loading = false;
            // The first part is on screen, perhaps scrolled or searched, so the rest joins it.
            if let Content::Text(text) = &mut file.content {
                if text.saves.is_pending() {
                    return;
                }
                let is_table = text.table.is_some();
                let selection = text.edit.range();
                text.truncated = false;
                text.read_only = true;
                text.bytes = bytes;
                if text.loaded != full {
                    text.replace(full);
                    if text.edit.text.is_char_boundary(selection.1) {
                        text.edit.set_selection(selection.0, selection.1);
                    }
                    text.table = is_table.then(|| text.edit.text.as_bytes().into());
                }
                return crate::find::refresh(app, tx, key);
            }
            let mut text = TextFile::new(full, bytes);
            text.read_only = true;
            Content::Text(Box::new(text))
        }
        Fetched::Large(text) => Content::Large(text),
        Fetched::Archive(archive, bytes) => Content::Archive(Box::new(ArchiveView {
            rows: archive.rows(""),
            archive,
            bytes,
            folder: String::new(),
            member: None,
            password: TextEdit::new(""),
            unlocked: None,
        })),
        Fetched::Database(bytes, tables, rows) => {
            let missing = rows.is_none() && !tables.is_empty();
            let error = missing.then(|| t(app, "This table is unavailable.", &[]));
            let view = Database { bytes, tables, table: 0, page: 0, rows, busy: false, error };
            Content::Database(Box::new(view))
        }
    };
    show(app, key, request, content);
    crate::find::refresh(app, tx, key);
}

pub fn images(app: &mut App) -> &mut ImageCache {
    let waker = waker(app);
    app.get_mut::<Files>().images(move || waker)
}

/// The size line, such as "12,204 lines · 3.1 MB".
pub fn size_label(app: &App, lines: usize, bytes: u64) -> String {
    let format = tr(app);
    let count = format.count(lines as i64);
    let lines = t!(
        app,
        "{count, plural, one {{formatted} line} other {{formatted} lines}}",
        count = lines as i64,
        formatted = count
    );
    format!("{lines} · {}", format.bytes(bytes))
}
