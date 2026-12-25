//! Files on their way: a photo for a new pet, and what a bot made, saved here.

use std::path::Path;
use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_store::Id;
use t3_timeline_user::{Source, fetch};
use t3_ui::{Toast, choose_save_path, toast};

const LARGEST: u64 = 10 * 1024 * 1024;

pub const NOT_A_PHOTO: &str = "Choose a PNG, JPEG, WebP or GIF photo.";
pub const TOO_LARGE: &str = "Choose a photo under 10 MB.";
pub const FAILED: &str = "The photo could not be uploaded. Try again.";

fn mime(path: &Path) -> Option<&'static str> {
    let ending = path.extension()?.to_str()?.to_lowercase();
    Some(match &*ending {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return None,
    })
}

/// Why a file cannot be a pet's photo.
pub fn refuse(path: &Path) -> Option<&'static str> {
    if mime(path).is_none() {
        return Some(NOT_A_PHOTO);
    }
    let size = std::fs::metadata(path).map_or(0, |it| it.len());
    (size > LARGEST).then_some(TOO_LARGE)
}

/// Sends the photo and hands back the id the server keeps it under.
pub fn photo(
    app: &App,
    environment: &EnvironmentId,
    path: &Path,
    then: impl FnOnce(&mut App, &mut Tx, Option<Id>) + Send + 'static,
) {
    let (Some(mime), Some(at)) = (mime(path), app.environments.get(environment)) else { return };
    let base = at.http_base.trim_end_matches('/').to_owned();
    let size = std::fs::metadata(path).map_or(0, |it| it.len());
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
    let path = path.to_owned();
    let asked = json!({ "type": "image", "name": name, "mimeType": mime, "sizeBytes": size });
    app.call(environment, "attachments.createUploadUrl", asked, move |app, tx, answer| {
        let place = answer.ok().and_then(|answer: Value| {
            let id: Id = answer["attachmentId"].as_str()?.into();
            Some((id, format!("{base}{}", answer["relativeUrl"].as_str()?)))
        });
        let (Some((id, url)), Some(handle)) = (place, app.handle.clone()) else {
            return then(app, tx, None);
        };
        std::thread::spawn(move || {
            let sent = send(&url, mime, &path).then_some(id);
            handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, sent));
        });
    });
}

/// Asks where to keep a file and saves it there.
pub fn save(app: &App, tx: &mut Tx, source: Source, name: &str) {
    choose_save_path(tx, &t(app, "Save", &[]), name, move |app, path, _| {
        fetch(app, &source, move |app, tx, bytes| {
            let bytes = match bytes {
                Ok(bytes) => bytes,
                Err(why) => return not_saved(app, tx, why),
            };
            let Some(handle) = app.handle.clone() else { return };
            std::thread::spawn(move || {
                if let Err(error) = std::fs::write(&path, bytes) {
                    let why = error.to_string();
                    handle.update(move |app: &mut App, tx: &mut Tx| not_saved(app, tx, why));
                }
            });
        });
    });
}

fn not_saved(app: &mut App, tx: &mut Tx, why: String) {
    let title = t(app, "Could not download the file", &[]);
    toast(app, tx, Toast::error(title).description(why));
}

fn send(url: &str, mime: &str, path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let agent: ureq::Agent =
        ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).build().into();
    agent.post(url).header("Content-Type", mime).send(&bytes[..]).is_ok()
}
