//! Uploading: a signed address from the server, then the bytes in one request, a few files at a
//! time for each server.

use std::fs::File;
use std::io::{self, Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::t;
use t3_store::Id;

use crate::model::{Again, Attachments, Failure, Item, Key, Kind, Source, State, Upload};
use crate::{block_reason, saved};

const AT_ONCE: usize = 3;
/// A quick upload never shows a number.
const SHOW_AFTER: Duration = Duration::from_millis(150);
const STEP: u8 = 5;
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// Slower than this for a whole file counts as stuck.
const SLOWEST: u64 = 16 * 1024;

/// Starts as many waiting uploads as there is room for.
pub fn pump(app: &mut App, tx: &mut Tx, environment: &str) {
    loop {
        let state = app.get::<Attachments>();
        let here = || {
            let drafts = state.drafts.iter().filter(|(t, _)| &*t.environment == environment);
            drafts.flat_map(|(thread, items)| items.iter().map(move |item| (thread, item)))
        };
        let active = here().filter(|(_, item)| matches!(item.state, State::Uploading(_))).count();
        let next = here()
            .filter(|(_, item)| matches!(item.state, State::Queued))
            .min_by_key(|(_, item)| item.key)
            .map(|(thread, item)| (thread.clone(), item.key));
        let Some((thread, key)) = next.filter(|_| active < AT_ONCE) else { return };
        start(app, tx, &thread, key);
    }
}

fn start(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: Key) {
    tx.animated();
    let connected = app.environments.contains_key(&thread.environment);
    let offline = failure(app, "Not connected", None);
    let state = app.get_mut::<Attachments>();
    let job = state.next_key();
    let Some(item) = state.item_mut(thread, key) else { return };
    if !connected {
        item.state = State::Failed(offline);
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    item.state = State::Uploading(Upload { job, cancel, id: None, percent: None });
    let kind = if item.kind == Kind::Image { "image" } else { "file" };
    let request = json!({
        "type": kind,
        "name": item.name,
        "mimeType": item.mime,
        "sizeBytes": item.size,
    });
    let environment = thread.environment.clone();
    app.call(&thread.environment, "attachments.createUploadUrl", request, move |app, tx, reply| {
        let address = reply.map(|reply| {
            let part = |name: &str| reply[name].as_str().unwrap_or_default().to_owned();
            (Id::from(part("attachmentId")), part("relativeUrl"))
        });
        if !is_current(app, key, job) {
            if let Ok((id, _)) = address {
                delete(app, &environment, &id);
            }
            return;
        }
        match address {
            Ok((id, url)) => send(app, tx, key, job, id, &url),
            Err(RpcError::Disconnected(_) | RpcError::Interrupted) => {
                fail(app, tx, key, "Not connected");
            }
            Err(_) => fail(app, tx, key, "Upload could not start"),
        }
    });
}

fn is_current(app: &App, key: Key, job: u64) -> bool {
    let items = app.get::<Attachments>().drafts.values().flatten();
    let mut same = items.filter(|item| item.key == key);
    same.any(|item| matches!(&item.state, State::Uploading(upload) if upload.job == job))
}

fn send(app: &mut App, tx: &mut Tx, key: Key, job: u64, id: Id, url: &str) {
    let state = app.get::<Attachments>();
    let Some(thread) = state.thread_of(key) else { return };
    let (Some(environment), Some(handle)) =
        (app.environments.get(&thread.environment), app.handle.clone())
    else {
        return fail(app, tx, key, "Not connected");
    };
    let url = format!("{}{url}", environment.http_base.trim_end_matches('/'));
    let Some(item) = app.get_mut::<Attachments>().item_mut(&thread, key) else { return };
    let State::Uploading(upload) = &mut item.state else { return };
    upload.id = Some(id);
    let (cancel, source, size, mime) =
        (upload.cancel.clone(), item.source.clone(), item.size, item.mime.clone());
    let progress = handle.clone();
    let report = move |percent: u8| {
        progress.update(move |app: &mut App, tx: &mut Tx| {
            let state = app.get_mut::<Attachments>();
            let Some(thread) = state.thread_of(key) else { return };
            if let Some(State::Uploading(upload)) =
                state.item_mut(&thread, key).map(|item| &mut item.state)
                && upload.job == job
            {
                upload.percent = Some(percent);
                tx.animated();
            }
        });
    };
    // A thread of its own: a large file on a slow line would hold a shared one for minutes.
    let started = std::thread::Builder::new().name("attachment-upload".into()).spawn(move || {
        let sent = post(&url, &source, size, &mime, cancel, report);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if is_current(app, key, job) {
                finish(app, tx, key, sent);
            }
        });
    });
    if started.is_err() {
        fail(app, tx, key, "Upload could not start");
    }
}

enum Stopped {
    Rejected(u16),
    Missing,
    TimedOut,
    Failed,
}

fn post(
    url: &str,
    source: &Source,
    size: u64,
    mime: &str,
    cancel: Arc<AtomicBool>,
    report: impl FnMut(u8) + Send + 'static,
) -> Result<(), Stopped> {
    let bytes: Box<dyn Read + Send> = match source {
        Source::Memory(bytes) => Box::new(Cursor::new(bytes.clone())),
        Source::Disk(path) => {
            let file = File::open(path).map_err(|_| Stopped::Missing)?;
            // The address is good for the size it was asked for and nothing else.
            if file.metadata().map_or(0, |meta| meta.len()) != size {
                return Err(Stopped::Missing);
            }
            Box::new(file.take(size))
        }
        Source::Server => return Err(Stopped::Missing),
    };
    let mut body = Body { bytes, sent: 0, size, shown: 0, started: Instant::now(), cancel, report };
    let sent = ureq::post(url)
        .config()
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_send_body(Some(PATIENCE + Duration::from_secs(size / SLOWEST)))
        .timeout_recv_response(Some(PATIENCE))
        .build()
        .header("content-type", mime)
        .header("content-length", size.to_string())
        .send(ureq::SendBody::from_reader(&mut body));
    match sent {
        Ok(_) => Ok(()),
        Err(ureq::Error::StatusCode(status)) => Err(Stopped::Rejected(status)),
        Err(ureq::Error::Timeout(_)) => Err(Stopped::TimedOut),
        Err(_) => Err(Stopped::Failed),
    }
}

/// The file as it goes out: counts what was read, and stops when the upload is cancelled.
struct Body<R> {
    bytes: Box<dyn Read + Send>,
    sent: u64,
    size: u64,
    shown: u8,
    started: Instant,
    cancel: Arc<AtomicBool>,
    report: R,
}

impl<R: FnMut(u8)> Read for Body<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("cancelled"));
        }
        let read = self.bytes.read(buffer)?;
        self.sent += read as u64;
        let percent = (self.sent * 100 / self.size.max(1)).min(99) as u8 / STEP * STEP;
        if percent > self.shown && self.started.elapsed() >= SHOW_AFTER {
            self.shown = percent;
            (self.report)(percent);
        }
        Ok(read)
    }
}

fn finish(app: &mut App, tx: &mut Tx, key: Key, sent: Result<(), Stopped>) {
    let state = app.get_mut::<Attachments>();
    let Some(thread) = state.thread_of(key) else { return };
    match sent {
        Ok(()) => {
            if let Some(item) = state.item_mut(&thread, key)
                && let Some(id) = item.state.stored().cloned()
            {
                item.state = State::Ready(id);
            }
            saved::save(app, &thread);
            tx.animated();
            pump(app, tx, &thread.environment);
        }
        Err(Stopped::Rejected(status)) => {
            let reason =
                t(app, "Upload rejected ({status})", &[("status", i64::from(status).into())]);
            fail_with(app, tx, key, reason);
        }
        Err(Stopped::Missing) => fail(app, tx, key, "Original file is no longer available"),
        Err(Stopped::TimedOut) => fail(app, tx, key, "Upload timed out"),
        Err(Stopped::Failed) => fail(app, tx, key, "Upload failed"),
    }
}

fn failure(app: &App, reason: &str, id: Option<Id>) -> Failure {
    Failure { reason: t(app, reason, &[]), id, again: Again::Upload }
}

fn fail(app: &mut App, tx: &mut Tx, key: Key, reason: &str) {
    let reason = t(app, reason, &[]);
    fail_with(app, tx, key, reason);
}

fn fail_with(app: &mut App, tx: &mut Tx, key: Key, reason: String) {
    let state = app.get_mut::<Attachments>();
    let Some(thread) = state.thread_of(key) else { return };
    if let Some(item) = state.item_mut(&thread, key) {
        let id = item.state.stored().cloned();
        item.state = State::Failed(Failure { reason, id, again: Again::Upload });
    }
    saved::save(app, &thread);
    tx.animated();
    pump(app, tx, &thread.environment);
}

/// Stops an upload and deletes what the server already has of it.
pub fn release(app: &App, environment: &str, state: &State) {
    if let State::Uploading(upload) = state {
        upload.cancel.store(true, Ordering::Relaxed);
    }
    if let Some(id) = state.stored() {
        delete(app, environment, id);
    }
}

/// [`release`], unless the file belongs to a queued message.
pub fn release_item(app: &App, environment: &str, item: &Item) {
    if !item.is_queued {
        release(app, environment, &item.state);
    }
}

fn delete(app: &App, environment: &str, id: &Id) {
    // Best effort: the server drops files no message uses after a day.
    app.call(environment, "attachments.delete", json!({ "attachmentId": id }), |_, _, _| {});
}

pub fn remove(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: Key) {
    let Some(item) = app.get_mut::<Attachments>().remove(thread, key) else { return };
    release_item(app, &thread.environment, &item);
    saved::save(app, thread);
    tx.animated();
    pump(app, tx, &thread.environment);
}

pub fn retry(app: &mut App, tx: &mut Tx, thread: &ThreadRef, key: Key) {
    let Some(item) = app.get_mut::<Attachments>().item_mut(thread, key) else { return };
    let State::Failed(failed) = &item.state else { return };
    match (failed.again, failed.id.clone()) {
        (Again::Never, _) => {}
        (Again::Verify, Some(id)) => {
            item.state = State::Checking(id);
            saved::check(app, thread, key);
        }
        (Again::Verify | Again::Upload, _) => {
            let before = std::mem::replace(&mut item.state, State::Queued);
            release(app, &thread.environment, &before);
            pump(app, tx, &thread.environment);
        }
    }
    tx.animated();
}

fn failed(items: &[Item]) -> Vec<Key> {
    let again = |state: &State| matches!(state, State::Failed(f) if f.again != Again::Never);
    items.iter().filter(|item| again(&item.state)).map(|item| item.key).collect()
}

/// Starts a thread's failed uploads again. Returns why its message still cannot go, if it cannot.
pub fn retry_failed(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Option<String> {
    for key in failed(app.get::<Attachments>().items(thread)) {
        retry(app, tx, thread, key);
    }
    let waiting = block_reason(app, thread);
    waiting.or_else(|| {
        app.get::<Attachments>().items(thread).iter().find_map(|item| match &item.state {
            State::Failed(failed) => Some(failed.reason.clone()),
            _ => None,
        })
    })
}

/// A server came back: whatever failed while it was away starts again.
pub fn reconnected(app: &mut App, tx: &mut Tx, environment: &str) {
    let drafts = app.get::<Attachments>().drafts.iter();
    let lost: Vec<(ThreadRef, Vec<Key>)> = drafts
        .filter(|(thread, _)| &*thread.environment == environment)
        .map(|(thread, items)| (thread.clone(), failed(items)))
        .collect();
    for (thread, keys) in lost {
        for key in keys {
            retry(app, tx, &thread, key);
        }
    }
}

pub fn is_missing(error: &RpcError) -> bool {
    matches!(error, RpcError::Failed(Value::Object(error))
        if error.get("_tag").and_then(Value::as_str) == Some("AssetAttachmentNotFoundError"))
}
