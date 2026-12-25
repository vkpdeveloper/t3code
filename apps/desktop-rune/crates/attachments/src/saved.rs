//! Keeps unsent files across a restart. Uploaded ones are on the server for a day; ones still on
//! their way are remembered by path.

use std::path::PathBuf;
use std::sync::Arc;

use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{t, ui_state};
use t3_store::{Attachment, Id};

use crate::image;
use crate::intake::{self, Incoming};
use crate::kind::MAX_IMAGE;
use crate::model::{Again, Attachments, Failure, Item, Key, Kind, Source, State, owner};
use crate::upload;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Saved {
    Stored(Attachment),
    Path(PathBuf),
}

const PREFIX: &str = "attachments.draft/";

fn slot(thread: &ThreadRef) -> String {
    format!("{PREFIX}{}/{}", thread.environment, thread.thread)
}

pub fn save(app: &mut App, thread: &ThreadRef) {
    // The files of a queued message being edited are not the thread's.
    if app.get::<Attachments>().is_editing(thread) {
        return;
    }
    let keep = |item: &Item| match (&item.state, &item.source) {
        (State::Ready(id) | State::Checking(id), _) => Some(Saved::Stored(item.attachment(id))),
        (State::Failed(Failure { id: Some(id), again: Again::Verify, .. }), _) => {
            Some(Saved::Stored(item.attachment(id)))
        }
        (_, Source::Disk(path)) => Some(Saved::Path(path.clone())),
        _ => None,
    };
    let items: Vec<Saved> =
        app.get::<Attachments>().items(thread).iter().filter_map(keep).collect();
    let slot = slot(&owner(thread));
    if items.is_empty() {
        ui_state::remove(app, &slot);
    } else {
        ui_state::set(app, &slot, &items);
    }
}

/// Brings back the files a server's threads had when the app last closed.
pub fn restore(app: &mut App, tx: &mut Tx, environment: &str) {
    let prefix = format!("{PREFIX}{environment}/");
    let slots: Vec<String> = ui_state::keys(app, &prefix).map(str::to_owned).collect();
    for slot in slots {
        let thread =
            ThreadRef { environment: environment.into(), thread: slot[prefix.len()..].into() };
        // Already here: this is a reconnect, not a start.
        let state = app.get::<Attachments>();
        if !state.items(&thread).is_empty() || state.is_editing(&thread) {
            continue;
        }
        let mut paths = Vec::new();
        for saved in ui_state::get::<Vec<Saved>>(app, &slot).unwrap_or_default() {
            match saved {
                Saved::Path(path) => paths.push(Incoming::path(path)),
                Saved::Stored(file) => {
                    let state = app.get_mut::<Attachments>();
                    let key = state.next_key();
                    let checking = State::Checking(file.id.clone());
                    state.push(&thread, Item::from_attachment(key, &file, checking));
                    check(app, &thread, key);
                }
            }
        }
        if !paths.is_empty() {
            intake::add(app, tx, &thread, paths);
        }
    }
}

/// Asks the server whether it still has a file, and fetches the picture if it is one.
pub fn check(app: &App, thread: &ThreadRef, key: Key) {
    let item = app.get::<Attachments>().item(thread, key);
    let Some(id) = item.and_then(|item| item.state.stored()).cloned() else { return };
    load_picture(app, thread, key, id);
}

pub fn load_picture(app: &App, thread: &ThreadRef, key: Key, id: Id) {
    let environment = thread.environment.clone();
    let resource = json!({ "resource": { "_tag": "attachment", "attachmentId": id } });
    app.call(&thread.environment, "assets.createUrl", resource, move |app, tx, reply| {
        let base = app.environments.get(&environment).map(|e| e.http_base.clone());
        let url = match reply {
            Ok(reply) => reply["relativeUrl"]
                .as_str()
                .zip(base)
                .map(|(url, base)| format!("{}{url}", base.trim_end_matches('/'))),
            Err(error) => {
                let gone = upload::is_missing(&error);
                return settle(app, tx, key, Err(gone));
            }
        };
        settle(app, tx, key, Ok(()));
        let state = app.get::<Attachments>();
        let mut items = state.drafts.values().flatten();
        let wanted = items.any(|item| item.key == key && item.kind == Kind::Image);
        let (Some(url), Some(handle), true) = (url, app.handle.clone(), wanted) else { return };
        // Without the picture the strip shows an icon, and the file still sends.
        let _ = rune::task::spawn("attachments-fetch", move || {
            let Some(bytes) = fetch(&url) else { return };
            let thumb = image::thumb(bytes.clone());
            handle.update(move |app: &mut App, tx: &mut Tx| {
                let state = app.get_mut::<Attachments>();
                let Some(thread) = state.thread_of(key) else { return };
                if let Some(item) = state.item_mut(&thread, key)
                    && item.source == Source::Server
                {
                    item.source = Source::Memory(bytes);
                    item.thumb = thumb.map(image::Picture::pixels);
                    tx.animated();
                }
            });
        });
    });
}

fn fetch(url: &str) -> Option<Arc<[u8]>> {
    let mut reply = ureq::get(url).call().ok()?;
    let bytes = reply.body_mut().with_config().limit(MAX_IMAGE + 1).read_to_vec().ok()?;
    Some(bytes.into())
}

/// `Err(true)` when the server no longer has the file.
fn settle(app: &mut App, tx: &mut Tx, key: Key, found: Result<(), bool>) {
    let expired = t(app, "Uploaded attachment expired. Remove it and attach it again.", &[]);
    let unsure =
        t(app, "Uploaded attachment could not be verified. Retry when the server reconnects.", &[]);
    let state = app.get_mut::<Attachments>();
    let Some(thread) = state.thread_of(key) else { return };
    let Some(item) = state.item_mut(&thread, key) else { return };
    let State::Checking(id) = &item.state else { return };
    let id = id.clone();
    item.state = match found {
        Ok(()) => State::Ready(id),
        Err(true) => State::Failed(Failure { reason: expired, id: None, again: Again::Never }),
        Err(false) => State::Failed(Failure { reason: unsure, id: Some(id), again: Again::Verify }),
    };
    save(app, &thread);
    tx.animated();
}
