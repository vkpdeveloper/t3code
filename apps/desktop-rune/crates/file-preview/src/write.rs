//! Sends drafts to the server when [`crate::save::Saves`] says it is time.

use std::time::{Duration, Instant};

use rune::{QuitResponse, Tx};
use serde_json::json;
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::t;
use t3_ui::{Confirm, Toast, after, confirm, dismiss_toast, toast};

use crate::load;
use crate::save::{Next, Outcome, revision};
use crate::state::{Content, FileKey, Files, OpenFile};
use crate::text;

fn toast_key(key: &FileKey) -> String {
    format!("{}:save", key.id())
}

/// The person changed the text.
pub fn edited(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let files = app.get_mut::<Files>();
    if let Some(file) = files.file_mut(key) {
        file.marked = None;
    }
    let quitting = files.quit_deadline.is_some();
    let Some(text) = files.text_mut(key) else { return };
    let first = !text.saves.is_pending();
    let loaded = &text.loaded;
    text.saves.edited(Instant::now(), || revision(loaded));
    if quitting {
        text.saves.flush();
    }
    if first && let Some(file) = files.file(key) {
        let thread = file.thread.clone();
        app.emit(tx, crate::Editing(thread));
    }
    pump(app, key);
    crate::find::refresh(app, tx, key);
}

/// Writes now rather than after the pause.
pub fn flush(app: &mut App, key: &FileKey) {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    if text.saves.is_pending() {
        text.saves.flush();
        pump(app, key);
    }
}

/// Every draft on this server gets another chance, as when it came back.
pub fn resume(app: &mut App, _tx: &mut Tx, environment: &EnvironmentId) {
    flush_where(app, |key| key.environment == *environment);
}

pub fn flush_all(app: &mut App) {
    flush_where(app, |_| true);
}

fn flush_where(app: &mut App, include: impl Fn(&FileKey) -> bool) {
    let drafts =
        app.get::<Files>().open.iter().filter(|(key, file)| include(key) && file.has_draft());
    let drafts: Vec<FileKey> = drafts.map(|(key, _)| key.clone()).collect();
    for key in drafts {
        flush(app, &key);
    }
}

/// Leave the event loop running so even a write of an older edit can finish and send its successor.
pub fn before_quit(app: &mut App, tx: &mut Tx) -> QuitResponse {
    let files = app.get::<Files>();
    if !files.open.values().any(OpenFile::has_draft) {
        return QuitResponse::Quit;
    }
    if files.quit_deadline.is_some() {
        return QuitResponse::Defer;
    }
    flush_all(app);
    let limit = Duration::from_secs(1);
    let deadline = Instant::now() + limit;
    app.get_mut::<Files>().quit_deadline = Some(deadline);
    let timer = app.handle.clone().is_some_and(|handle| {
        rune::task::spawn_after("quit-save", limit, move || {
            handle.update(move |app: &mut App, tx| {
                if app.get::<Files>().quit_deadline == Some(deadline) {
                    finish_quit(app, tx, true);
                }
            });
        })
        .is_ok()
    });
    finish_quit(app, tx, !timer);
    QuitResponse::Defer
}

fn finish_quit(app: &mut App, tx: &mut Tx, timed_out: bool) {
    let files = app.get_mut::<Files>();
    if files.quit_deadline.is_none() {
        return;
    }
    if !timed_out
        && files
            .open
            .values()
            .any(|file| matches!(&file.content, Content::Text(text) if text.saves.is_writing()))
    {
        return;
    }
    files.quit_deadline = None;
    if !files.open.values().any(OpenFile::has_draft) {
        tx.quit();
        return;
    }
    // A tray quit or a held quit shortcut may have hidden the window.
    if let Some(handle) = &app.handle {
        handle.open();
    }
    tx.set_window_opacity(1.0);
    let question = Confirm::new(t(app, "Quit without saving?", &[]))
        .body(t(
            app,
            "Some file changes could not be saved. If you quit now, you may lose them.",
            &[],
        ))
        .action(t(app, "Quit anyway", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger()
        .unasked()
        .on_confirm(|_, tx| tx.quit())
        .on_cancel(|_, tx| tx.cancel_quit());
    confirm(app, tx, question);
}

fn pump(app: &mut App, key: &FileKey) {
    let files = app.get::<Files>();
    if !files.can_write(key) || !app.environments.contains_key(&key.environment) {
        return;
    }
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    match text.saves.next(Instant::now()) {
        Next::Nothing => {}
        Next::Wait(_) if text.timer => {}
        Next::Wait(delay) => {
            text.timer = true;
            let key = key.clone();
            after(app, delay, move |app, _| {
                if let Some(text) = app.get_mut::<Files>().text_mut(&key) {
                    text.timer = false;
                    pump(app, &key);
                }
            });
        }
        Next::Write => {
            let contents = text::restore(&text.loaded, &text.edit.text);
            let replaces = text.saves.begin(contents.clone());
            let mut payload =
                json!({ "cwd": key.cwd, "relativePath": key.path, "contents": contents });
            if let Some(replaces) = replaces {
                payload["ifRevisions"] = json!(replaces);
            }
            let written = key.clone();
            app.call(&key.environment, "projects.writeFile", payload, move |app, tx, result| {
                wrote(app, tx, &written, result.map(|_| ()));
            });
        }
    }
}

fn wrote(app: &mut App, tx: &mut Tx, key: &FileKey, result: Result<(), RpcError>) {
    let outcome = match &result {
        Ok(()) => Outcome::Saved,
        Err(RpcError::Failed(error)) if error["failure"] == "changed_on_disk" => {
            Outcome::ChangedOnDisk
        }
        Err(RpcError::Interrupted | RpcError::Disconnected(_)) => Outcome::Unknown,
        Err(_) => Outcome::Failed,
    };
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    let was_pending = text.saves.is_pending();
    let (loaded, edited) = (&text.loaded, &text.edit.text);
    let on_disk = text.saves.finish(outcome, |saved| saved == text::restore(loaded, edited));
    let saved = on_disk.is_some();
    if let Some(contents) = on_disk {
        text.bytes = contents.len() as u64;
        text.loaded = contents;
    }
    let again = !matches!(text.saves.next(Instant::now()), Next::Nothing);
    if !was_pending {
        // The draft was dropped while it was on its way, so the file may hold it now.
        reload(app, tx, key);
    } else if saved {
        dismiss_toast(app, tx, &toast_key(key));
    } else if let Err(error) = result
        && !again
    {
        report(tx, key, outcome, error);
    }
    pump(app, key);
    finish_quit(app, tx, false);
}

/// Says why a draft is not saved. The panel shows a changed file itself, so that needs a message
/// only while the panel is out of sight.
fn report(tx: &mut Tx, key: &FileKey, outcome: Outcome, error: RpcError) {
    let key = key.clone();
    tx.read_layout(key.id(), move |app: &mut App, shown: Option<[f32; 4]>, tx: &mut Tx| {
        let changed = outcome == Outcome::ChangedOnDisk;
        if changed && shown.is_some() {
            return;
        }
        let reason = match &error {
            _ if changed => t!(
                app,
                "{path} changed on disk while you were editing. Open it again to choose which version to keep.",
                path = key.path.to_string(),
            ),
            RpcError::Failed(error) => error["message"]
                .as_str()
                .map_or_else(|| t(app, "Please try again.", &[]), str::to_owned),
            _ => t(app, "Please try again.", &[]),
        };
        let title = t(app, "Could not save file", &[]);
        toast(app, tx, Toast::error(title).key(toast_key(&key)).description(reason));
    });
}

/// Keeps the person's text, whatever the file holds by now.
pub fn overwrite(app: &mut App, key: &FileKey) {
    if let Some(text) = app.get_mut::<Files>().text_mut(key) {
        text.saves.overwrite();
        pump(app, key);
    }
}

/// Takes the text on disk and forgets the draft.
pub fn discard(app: &mut App, tx: &mut Tx, key: &FileKey) {
    let Some(text) = app.get_mut::<Files>().text_mut(key) else { return };
    text.saves.discard();
    dismiss_toast(app, tx, &toast_key(key));
    reload(app, tx, key);
}

pub fn reload(app: &mut App, tx: &mut Tx, key: &FileKey) {
    if let Some(thread) = app.get::<Files>().file(key).map(|file| file.thread.clone()) {
        load::load(app, tx, key, &thread);
    }
}
