//! Pictures and site icons, fetched and decoded away from the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use rune::image::Image;
use rune::{AppHandle, ImageCache, Tx};
use serde_json::json;
use t3_core::intent::PictureSource;
use t3_core::{App, ThreadRef};

use crate::links;
use crate::paths;
use crate::state::State;

const PICTURE_LIMIT: u64 = 32 * 1024 * 1024;
const ICON_LIMIT: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
/// Entries kept before the finished ones are forgotten and asked for again.
const KEPT: usize = 200;

enum Picture {
    Loading,
    Ready(Image),
    Failed,
}

pub struct Media {
    handle: Option<AppHandle<App>>,
    cache: ImageCache,
    pictures: RefCell<HashMap<String, Picture>>,
    /// Counts what arrived, for the caches of rows that show it.
    pub arrived: Cell<u64>,
}

impl Media {
    pub fn new(app: &App) -> Self {
        let handle = app.handle.clone();
        let waker = handle.clone();
        let cache = ImageCache::new(Arc::new(move || {
            if let Some(handle) = &waker {
                handle.update(|app: &mut App, _: &mut Tx| arrived(app));
            }
        }));
        Self { handle, cache, pictures: RefCell::default(), arrived: Cell::new(0) }
    }

    pub fn get(&self, key: &str) -> Option<Image> {
        match self.pictures.borrow().get(key) {
            Some(Picture::Ready(image)) => {
                (image.is_ready() && image.error().is_none()).then(|| image.clone())
            }
            _ => None,
        }
    }

    /// False when it is already here, on its way or known to be missing.
    fn begin(&self, key: &str) -> bool {
        let mut pictures = self.pictures.borrow_mut();
        if pictures.contains_key(key) {
            return false;
        }
        if pictures.len() >= KEPT {
            pictures.retain(|_, picture| matches!(picture, Picture::Loading));
        }
        pictures.insert(key.to_owned(), Picture::Loading);
        true
    }

    fn finish(&self, key: String, bytes: Option<Vec<u8>>) {
        let picture = match bytes {
            Some(bytes) => Picture::Ready(self.cache.load(bytes)),
            None => Picture::Failed,
        };
        self.pictures.borrow_mut().insert(key, picture);
        self.arrived.set(self.arrived.get() + 1);
    }

    fn fetch(&self, key: String, url: String, limit: u64) {
        let Some(handle) = self.handle.clone() else { return };
        std::thread::spawn(move || {
            let bytes = download(&url, limit);
            handle.update(move |app: &mut App, _: &mut Tx| {
                app.get::<State>().media.finish(key, bytes);
            });
        });
    }

    pub fn want_icon(&self, host: &str) {
        let key = icon_key(host);
        if self.begin(&key) {
            self.fetch(key, format!("https://{host}/favicon.ico"), ICON_LIMIT);
        }
    }
}

fn arrived(app: &mut App) {
    let media = &app.get::<State>().media;
    media.arrived.set(media.arrived.get() + 1);
}

pub fn icon_key(host: &str) -> String {
    format!("icon {host}")
}

/// The same path is a different file on another server.
pub fn picture_key(source: &str, thread: Option<&ThreadRef>) -> String {
    match thread {
        Some(thread) => format!("{} {} {source}", thread.environment, thread.thread),
        None => source.to_owned(),
    }
}

pub fn want(app: &App, source: &str, root: Option<&str>, thread: Option<&ThreadRef>) {
    let media = &app.get::<State>().media;
    let key = picture_key(source, thread);
    if !media.begin(&key) {
        return;
    }
    match links::image_source(source, root) {
        Some(PictureSource::Direct(url))
            if url.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("data:")) =>
        {
            media.finish(key, written_out(&url));
        }
        Some(PictureSource::Direct(url)) => media.fetch(key, url, PICTURE_LIMIT),
        Some(PictureSource::Host { path, relative }) => match thread {
            Some(thread) => sign(app, thread, key, &path, relative),
            None => media.finish(key, None),
        },
        None => media.finish(key, None),
    }
}

/// Asks the thread's server for an address its file can be read from.
fn sign(app: &App, thread: &ThreadRef, key: String, path: &str, relative: bool) {
    let mut resource = json!({ "_tag": "media-file", "threadId": &*thread.thread, "path": path });
    if relative {
        resource["hostOnly"] = true.into();
    }
    let environment = thread.environment.clone();
    let payload = json!({ "resource": resource });
    app.call(&thread.environment, "assets.createUrl", payload, move |app, _, reply| {
        let base = app.environments.get(&environment).map(|e| e.http_base.clone());
        let url = reply.ok().as_ref().and_then(|reply| {
            Some(format!("{}{}", base?.trim_end_matches('/'), reply.get("relativeUrl")?.as_str()?))
        });
        let media = &app.get::<State>().media;
        match url {
            Some(url) => media.fetch(key, url, PICTURE_LIMIT),
            None => media.finish(key, None),
        }
    });
}

fn download(url: &str, limit: u64) -> Option<Vec<u8>> {
    let request = ureq::get(url).config().timeout_global(Some(TIMEOUT)).build();
    request.call().ok()?.into_body().with_config().limit(limit).read_to_vec().ok()
}

/// The bytes a `data:` address spells out.
pub fn written_out(url: &str) -> Option<Vec<u8>> {
    let (kind, data) = url.get(5..)?.split_once(',')?;
    if kind.to_ascii_lowercase().ends_with(";base64") {
        let engine = base64::engine::general_purpose::STANDARD;
        let data: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        return engine.decode(paths::percent_decode(&data)).ok();
    }
    Some(paths::percent_decode(data).into_bytes())
}
