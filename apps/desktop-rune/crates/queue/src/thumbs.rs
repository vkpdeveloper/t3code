//! Small pictures of image attachments, fetched once and kept while the app runs.

use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use rune::{AppHandle, El, Image, ImageCache, SurfaceFit, el};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_store::{Attachment, Id};
use t3_ui::attachment_icon;

/// The largest a thumbnail is drawn, at the densest common screen.
const SIZE: (f32, f32) = (32.0, 2.0);

pub struct Thumbs {
    cache: ImageCache,
    images: HashMap<Id, Option<Image>>,
}

impl Thumbs {
    pub fn new(handle: Option<AppHandle<App>>) -> Self {
        let wake = move || {
            if let Some(handle) = &handle {
                handle.wake();
            }
        };
        Self { cache: ImageCache::new(Arc::new(wake)), images: HashMap::new() }
    }
}

pub fn is_image(attachment: &Attachment) -> bool {
    &*attachment.kind == "image"
}

/// Fetches the pictures not here yet.
pub fn want(app: &mut App, environment: &EnvironmentId, attachments: &[Attachment]) {
    for attachment in attachments.iter().filter(|attachment| is_image(attachment)) {
        let id = attachment.id.clone();
        if app.get::<Thumbs>().images.contains_key(&id) {
            continue;
        }
        fetch(app, environment, &attachment.id, move |app, bytes| match bytes {
            Some(bytes) => show_image(app, id, &bytes),
            // Asked for again the next time it is wanted.
            None => _ = app.get_mut::<Thumbs>().images.remove(&id),
        });
    }
}

/// Shows a picture that is already on this device, such as one the composer has just sent.
pub fn show_image(app: &mut App, attachment: Id, bytes: &[u8]) {
    let thumbs = app.get_mut::<Thumbs>();
    let image = thumbs.cache.load_scaled(bytes, SIZE.0, SIZE.1);
    thumbs.images.insert(attachment, Some(image));
}

/// Shows the picture in a file, read off this thread.
pub fn show_file(app: &mut App, attachment: &Attachment, path: PathBuf) {
    let id = attachment.id.clone();
    let Some(handle) = app.handle.clone() else { return };
    if app.get::<Thumbs>().images.contains_key(&id) {
        return;
    }
    app.get_mut::<Thumbs>().images.insert(id.clone(), None);
    std::thread::spawn(move || {
        let bytes = std::fs::read(path).ok();
        handle.update(move |app: &mut App, _| match bytes {
            Some(bytes) => show_image(app, id, &bytes),
            None => _ = app.get_mut::<Thumbs>().images.remove(&id),
        });
    });
}

/// Downloads an attachment, then calls `done` on the app with its bytes.
pub fn fetch(
    app: &mut App,
    environment: &EnvironmentId,
    attachment: &Id,
    done: impl FnOnce(&mut App, Option<Vec<u8>>) + Send + 'static,
) {
    let base = app.environments.get(environment).map(|environment| environment.http_base.clone());
    let (Some(base), Some(handle)) = (base, app.handle.clone()) else { return };
    app.get_mut::<Thumbs>().images.entry(attachment.clone()).or_insert(None);
    let resource = json!({ "resource": { "_tag": "attachment", "attachmentId": attachment } });
    app.call(environment, "assets.createUrl", resource, move |app, _, result| {
        let url = result.ok().and_then(|url| {
            Some(format!("{}{}", base.trim_end_matches('/'), url["relativeUrl"].as_str()?))
        });
        let Some(url) = url else { return done(app, None) };
        std::thread::spawn(move || {
            let bytes = download(&url);
            handle.update(move |app: &mut App, _| done(app, bytes));
        });
    });
}

fn download(url: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut body = ureq::get(url).call().ok()?.into_body().into_reader();
    body.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The picture, or the file type's icon until there is one.
pub fn thumbnail(app: &App, attachment: &Attachment, size: f32, radius: f32) -> El {
    let image = app.get::<Thumbs>().images.get(&attachment.id).and_then(Option::as_ref);
    let c = &app.colors;
    let frame =
        el().size(size, size).radius(radius).fill(c.raised).border(1.0, c.hairline).center();
    match image.filter(|image| image.is_ready()) {
        Some(image) => frame.pixels_fit(image.pixels(), SurfaceFit::Fill),
        None => frame.child(attachment_icon(&attachment.name, &attachment.mime_type, size / 2.0)),
    }
}
