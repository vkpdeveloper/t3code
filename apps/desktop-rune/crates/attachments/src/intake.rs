//! From a chosen, dropped or pasted file to an item that is ready to upload.

use std::path::PathBuf;
use std::sync::Arc;

use rune::Tx;
use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Toast, toast};

use crate::image;
use crate::kind::{
    Class, FileLimit, MAX_FILES, MAX_IMAGE_SOURCE, MAX_IMAGES, Refusal, classify, short_mime,
    short_name,
};
use crate::model::{Attachments, Item, Key, Kind, Source, State};
use crate::{resizes_images, saved, upload};

pub struct Incoming {
    pub name: String,
    pub source: Source,
    /// Decided by the name when unset.
    pub mime: Option<String>,
    pub origin: Option<Value>,
}

impl Incoming {
    pub fn path(path: PathBuf) -> Self {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        Self { name, source: Source::Disk(path), mime: None, origin: None }
    }
}

struct Checked {
    kind: Kind,
    name: String,
    mime: String,
    size: u64,
    source: Source,
    thumb: Option<image::Picture>,
}

/// Puts files in the strip at once and checks them off the UI thread.
pub fn add(app: &mut App, tx: &mut Tx, thread: &ThreadRef, mut files: Vec<Incoming>) {
    let room = MAX_FILES.saturating_sub(app.get::<Attachments>().items(thread).len());
    if files.len() > room {
        files.truncate(room);
        let max = [("max", (MAX_FILES as i64).into())];
        let title = t(app, "You can attach up to {max} files per message.", &max);
        refuse(app, tx, title);
    }
    let limit = FileLimit::of(app, &thread.environment);
    let mut work = Vec::new();
    for file in files {
        let class = match &file.mime {
            Some(mime) => Class::File(mime.clone()),
            None => classify(&file.name),
        };
        if limit == FileLimit::Unsupported && class != Class::Image {
            let title = Refusal::NoFiles.text(app, &file.name);
            refuse(app, tx, title);
            continue;
        }
        let (kind, mime) = match &class {
            Class::Image => (Kind::Image, String::new()),
            Class::File(mime) => (Kind::File, short_mime(mime)),
        };
        let state = app.get_mut::<Attachments>();
        let key = state.next_key();
        state.push(
            thread,
            Item {
                key,
                kind,
                name: short_name(&file.name),
                mime,
                size: 0,
                source: file.source.clone(),
                origin: file.origin.clone(),
                thumb: None,
                state: State::Preparing,
                is_queued: false,
            },
        );
        work.push((key, file, class));
    }
    tx.animated();
    let Some(handle) = app.handle.clone().filter(|_| !work.is_empty()) else { return };
    let resize = resizes_images(app);
    let started = rune::task::spawn("attachments-check", move || {
        for (key, file, class) in work {
            let name = short_name(&file.name);
            let checked = check(file, class, limit, resize);
            handle.update(move |app: &mut App, tx: &mut Tx| arrived(app, tx, key, &name, checked));
        }
    });
    if started.is_err() {
        let title = t(app, "Could not attach the file", &[]);
        refuse(app, tx, title);
    }
}

fn check(file: Incoming, class: Class, limit: FileLimit, resize: bool) -> Result<Checked, Refusal> {
    let size = match &file.source {
        Source::Memory(bytes) => bytes.len() as u64,
        Source::Disk(path) => match std::fs::metadata(path) {
            Ok(meta) if meta.is_file() => meta.len(),
            _ => return Err(Refusal::Unreadable),
        },
        Source::Server => return Err(Refusal::Unreadable),
    };
    if size == 0 {
        return Err(Refusal::Unreadable);
    }
    let name = short_name(&file.name);
    let ready = match class {
        Class::File(mime) => {
            match limit {
                FileLimit::Up { max, .. } if size <= max => {}
                _ => return Err(Refusal::TooLarge(limit)),
            }
            if let Source::Disk(path) = &file.source {
                std::fs::File::open(path).map_err(|_| Refusal::Unreadable)?;
            }
            let mime = short_mime(&mime);
            return Ok(Checked {
                kind: Kind::File,
                name,
                mime,
                size,
                source: file.source,
                thumb: None,
            });
        }
        Class::Image if size > MAX_IMAGE_SOURCE => return Err(Refusal::ImageTooLarge),
        Class::Image => image::prepare(read(&file.source)?, resize)?,
    };
    Ok(Checked {
        kind: Kind::Image,
        name: image::rename(&name, ready.mime),
        mime: ready.mime.to_owned(),
        size: ready.bytes.len() as u64,
        source: Source::Memory(ready.bytes),
        thumb: ready.thumb,
    })
}

fn read(source: &Source) -> Result<Vec<u8>, Refusal> {
    match source {
        Source::Memory(bytes) => Ok(bytes.to_vec()),
        Source::Disk(path) => std::fs::read(path).map_err(|_| Refusal::Unreadable),
        Source::Server => Err(Refusal::Unreadable),
    }
}

fn arrived(app: &mut App, tx: &mut Tx, key: Key, name: &str, checked: Result<Checked, Refusal>) {
    let state = app.get_mut::<Attachments>();
    // Removed while it was being checked.
    let Some(thread) = state.thread_of(key) else { return };
    tx.animated();
    let checked = match checked {
        Ok(checked) => checked,
        Err(refusal) => {
            state.remove(&thread, key);
            let title = refusal.text(app, name);
            return refuse(app, tx, title);
        }
    };
    let others = || state.items(&thread).iter().filter(|item| item.key != key);
    let same = |item: &Item| {
        (item.kind, &item.name, &item.mime, item.size, &item.source)
            == (checked.kind, &checked.name, &checked.mime, checked.size, &checked.source)
    };
    if others().any(same) {
        state.remove(&thread, key);
        return;
    }
    let images: u64 = others().filter(|item| item.kind == Kind::Image).map(|item| item.size).sum();
    if checked.kind == Kind::Image && images + checked.size > MAX_IMAGES {
        state.remove(&thread, key);
        let title = t(
            app,
            "Images can total up to 80 MiB per message or question response. Use smaller images or send fewer at once.",
            &[],
        );
        return refuse(app, tx, title);
    }
    if let Some(item) = state.item_mut(&thread, key) {
        item.name = checked.name;
        item.mime = checked.mime;
        item.size = checked.size;
        item.source = checked.source;
        item.thumb = checked.thumb.map(image::Picture::pixels);
        item.state = State::Queued;
    }
    saved::save(app, &thread);
    upload::pump(app, tx, &thread.environment);
}

/// Swaps an image's bytes for an edited version and uploads that instead.
pub fn replace(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    key: Key,
    bytes: Arc<[u8]>,
    mime: &'static str,
    thumb: Option<image::Picture>,
) {
    let Some(item) = app.get_mut::<Attachments>().item_mut(thread, key) else { return };
    let before = std::mem::replace(&mut item.state, State::Queued);
    let was_queued = std::mem::take(&mut item.is_queued);
    item.name = image::rename(&item.name, mime);
    item.mime = mime.to_owned();
    item.size = bytes.len() as u64;
    item.source = Source::Memory(bytes);
    item.thumb = thumb.map(image::Picture::pixels);
    if !was_queued {
        upload::release(app, &thread.environment, &before);
    }
    saved::save(app, thread);
    upload::pump(app, tx, &thread.environment);
}

pub fn refuse(app: &mut App, tx: &mut Tx, title: String) {
    toast(app, tx, Toast::error(title.clone()).key(title));
}
