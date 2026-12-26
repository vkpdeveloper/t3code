//! What can be done from a message: copy, edit and resend, revert, fork.

use std::time::Duration;

use rune::{Cx, El, Tx, el};
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::t;
use t3_queue::Draft;
use t3_store::{Checkpoint, Id, Item, ItemBody, Store, ThreadDetail, UserMessage};
use t3_ui::{Button, ButtonKind, Dialog, Toast, toast};

use crate::media::{self, Source};
use crate::text::{field, record, replace_references, rewind_target};

const DIALOG: &str = "edit-from-here";

/// A message going back to the composer.
#[derive(Default)]
pub(crate) struct Edits {
    asked: Option<Edit>,
    /// Accepted by the server, and waiting for the message to leave the timeline.
    leaving: Option<Edit>,
    busy: bool,
}

#[derive(Clone)]
struct Edit {
    thread: ThreadRef,
    item: Id,
    draft: Draft,
    checkpoint: Checkpoint,
    /// Whether the files can go back too.
    restorable: bool,
    /// The failure the thread already had, so an old one is not taken for this one's.
    failure: Option<serde_json::Value>,
}

/// What the message says without its chips, for copying and summaries.
pub(crate) fn plain_text(text: &str, message: &UserMessage) -> String {
    replace_references(text, |reference| {
        let known = record(message.context.as_ref(), &reference.id);
        let name = |name| known.and_then(|known| field(known, name));
        match &*reference.kind {
            "mention" => name("path").map(|path| format!("@{path}")),
            "skill" => name("name").map(|skill| format!("${skill}")),
            "terminal" => name("text").map(|lines| format!("\n```\n{lines}\n```\n")),
            _ => None,
        }
        .unwrap_or_else(|| reference.label.clone())
    })
}

/// The checkpoint the thread goes back to when this message is edited, if it can be.
fn target(detail: &ThreadDetail, item: &Item) -> Option<Checkpoint> {
    let run = item.run_id.as_ref()?;
    let starts = |item: &Item| match &item.body {
        ItemBody::UserMessage(message) => {
            matches!(&*message.input_intent, "turn_start" | "queued_turn")
        }
        _ => false,
    };
    if !starts(item)
        || item.thread_id != detail.thread.id
        || detail.run(run).is_none_or(|run| run.status.is_active())
    {
        return None;
    }
    // Only a conversation the current provider still holds can be taken back.
    let provider = detail.provider_thread()?;
    provider.provider_session_id.as_ref()?;
    if provider.provider_instance_id != detail.thread.provider_instance_id {
        return None;
    }
    let turns: Vec<Id> = detail
        .items()
        .filter(|it| starts(it) && it.thread_id == detail.thread.id)
        .filter_map(|it| it.run_id.clone())
        .collect();
    let starts_here = !detail.has_older() && checkpoint(detail, 0).is_some();
    let count = rewind_target(&turns, run, starts_here, |run| {
        let ordinal = detail.run(run)?.ordinal;
        checkpoint(detail, ordinal).map(|_| ordinal)
    })?;
    checkpoint(detail, count).cloned()
}

fn checkpoint(detail: &ThreadDetail, count: i64) -> Option<&Checkpoint> {
    let in_repository = |checkpoint: &Checkpoint| {
        let scope = detail.checkpoint_scopes.iter().find(|it| it.id == checkpoint.scope_id);
        scope.is_some_and(|scope| scope.repository_path.is_some())
    };
    detail.checkpoints.iter().rev().find(|checkpoint| {
        let at = match checkpoint.app_run_ordinal {
            Some(ordinal) => ordinal == count,
            None => count == 0 && checkpoint.ordinal_within_scope == 0,
        };
        at && &*checkpoint.status != "stale" && !in_repository(checkpoint)
    })
}

pub(crate) fn can_edit(app: &App, thread: &ThreadRef, item: &Item) -> bool {
    app.get::<Store>().detail(thread).is_some_and(|detail| target(detail, item).is_some())
}

/// Asks before going back to where `item` was sent from.
pub(crate) fn ask_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &str, text: &str) {
    let Some(detail) = app.get::<Store>().detail(thread) else { return };
    if detail.active_run().is_some() {
        let line = t!(app, "Interrupt the current turn before reverting checkpoints.");
        return toast(app, tx, Toast::error(line));
    }
    let Some(item) = detail.item(id) else { return };
    let (Some(checkpoint), ItemBody::UserMessage(message)) = (target(detail, item), &item.body)
    else {
        return;
    };
    let edit = Edit {
        thread: thread.clone(),
        item: item.id.clone(),
        draft: Draft {
            prompt: text.to_owned(),
            context: message.context.clone(),
            attachments: message.attachments.clone(),
        },
        restorable: detail.thread.worktree_path.is_some() && &*checkpoint.status == "ready",
        checkpoint,
        failure: detail.thread.rollback_failure.clone(),
    };
    app.get_mut::<Edits>().asked = Some(edit);
    t3_ui::open(app, tx, DIALOG);
}

pub(crate) fn overlay(app: &App, _: &mut Cx<App>) -> El {
    let edits = app.get::<Edits>();
    if let Some(edit) = &edits.asked {
        let question = t!(
            app,
            "Rewind chat to before this message. Your prompt and attachments return to the composer. “Revert files too” also undoes your own edits."
        );
        Dialog::new(DIALOG, t!(app, "Edit from here?"))
            .description(question)
            .alert()
            .locked(edits.busy)
            .build(app, |mut dialog| {
                dialog = dialog.cancel(t!(app, "Cancel"));
                if edit.restorable {
                    dialog = dialog.action(
                        Button::new(t!(app, "Revert files too"))
                            .key("revert-files")
                            .kind(ButtonKind::DangerOutline)
                            .disabled(edits.busy)
                            .on_press(|app, tx| revert(app, tx, true)),
                    );
                }
                dialog.action(
                    Button::new(t!(app, "Revert and keep changes"))
                        .key("revert-chat")
                        .primary()
                        .busy(edits.busy)
                        .autofocus()
                        .on_press(|app, tx| revert(app, tx, false)),
                )
            });
    }
    el().absolute(0.0, 0.0)
}

fn revert(app: &mut App, tx: &mut Tx, files_too: bool) {
    let edits = app.get_mut::<Edits>();
    let Some(edit) = edits.asked.clone().filter(|_| !edits.busy) else { return };
    edits.busy = true;
    keep_files(app, tx, edit, 0, files_too);
}

// Rewinding removes the originals. Finish each copy before risking the message, so even an
// interrupted upload leaves the original intact. Context ids stay stable across the copies.
fn keep_files(app: &mut App, tx: &mut Tx, mut edit: Edit, index: usize, files_too: bool) {
    let Some(file) = edit.draft.attachments.get(index) else {
        return roll_back(app, tx, edit, files_too);
    };
    let environment = edit.thread.environment.clone();
    let source = Source::attachment(&environment, file);
    media::fetch(app, &source, move |app, tx, bytes| {
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(why) => return failed(app, tx, why),
        };
        let file = &edit.draft.attachments[index];
        let request = json!({
            "type": file.kind, "name": file.name, "mimeType": file.mime_type, "sizeBytes": bytes.len(),
        });
        let mime = file.mime_type.clone();
        let Some(server) = app.environments.get(&environment) else {
            return failed(app, tx, t!(app, "Not connected"));
        };
        let base = server.http_base.trim_end_matches('/').to_owned();
        app.call(&environment, "attachments.createUploadUrl", request, move |app, tx, reply| {
            let reply = match reply {
                Ok(reply) => reply,
                Err(error) => return failed(app, tx, error.to_string()),
            };
            let (Some(id), Some(path)) =
                (field(&reply, "attachmentId"), field(&reply, "relativeUrl"))
            else {
                return failed(app, tx, t!(app, "Upload could not start"));
            };
            let url = format!("{base}{path}");
            let id = Id::from(id);
            let upload = move || {
                ureq::post(&url)
                    .config()
                    .timeout_global(Some(Duration::from_secs(300)))
                    .build()
                    .header("content-type", &mime)
                    .send(&bytes[..])
                    .map(|_| bytes.len() as u64)
                    .map_err(|error| error.to_string())
            };
            media::away(app, upload, move |app, tx, result| match result {
                Ok(size) => {
                    let file = &mut edit.draft.attachments[index];
                    file.size_bytes = size;
                    let old = std::mem::replace(&mut file.id, id);
                    if let Some(records) =
                        edit.draft.context.as_mut().and_then(|it| it["records"].as_array_mut())
                    {
                        for record in records.iter_mut().filter(|it| it["attachmentId"] == *old) {
                            record["attachmentId"] = Value::from(&*file.id);
                        }
                    }
                    keep_files(app, tx, edit, index + 1, files_too);
                }
                Err(why) => failed(app, tx, why),
            });
        });
    });
}

fn roll_back(app: &mut App, tx: &mut Tx, edit: Edit, files_too: bool) {
    let (thread, checkpoint) = (edit.thread.clone(), edit.checkpoint.clone());
    t3_store::roll_back(app, tx, &thread, &checkpoint, files_too, move |app, tx, result| {
        if let Err(error) = result {
            return failed(app, tx, error.to_string());
        }
        let edits = app.get_mut::<Edits>();
        (edits.busy, edits.asked) = (false, None);
        edits.leaving = Some(edit);
        t3_ui::close(app, tx, DIALOG);
        settle(app, tx, None);
    });
}

fn failed(app: &mut App, tx: &mut Tx, why: String) {
    app.get_mut::<Edits>().busy = false;
    let title = t!(app, "Could not revert the thread");
    toast(app, tx, Toast::error(title).description(why));
}

/// Hands the message to the composer once it has left the timeline, or says why it did not.
pub(crate) fn settle(app: &mut App, tx: &mut Tx, changed: Option<&ThreadRef>) {
    let Some(edit) = &app.get::<Edits>().leaving else { return };
    if changed.is_some_and(|thread| *thread != edit.thread) {
        return;
    }
    let Some(detail) = app.get::<Store>().detail(&edit.thread) else { return };
    // Rolled-back runs leave the timeline but can still be in the item cache.
    let gone = detail.is_loaded() && detail.index_of(&edit.item).is_none();
    let failure =
        detail.thread.rollback_failure.clone().filter(|it| Some(it) != edit.failure.as_ref());
    if !gone && failure.is_none() {
        return;
    }
    let Some(edit) = app.get_mut::<Edits>().leaving.take() else { return };
    if let Some(failure) = failure.filter(|_| !gone) {
        let why = field(&failure, "message").unwrap_or_default().to_owned();
        return failed(app, tx, why);
    }
    if let Some(composer) = t3_queue::composer(app) {
        (composer.restore)(app, tx, &edit.thread, edit.draft);
    }
}

/// Copies the thread as it was after `run` into a new one and opens it.
pub fn fork_from_run(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &str) {
    let title = app.get::<Store>().thread(thread).map(|source| format!("{} fork", source.title));
    let source = thread.clone();
    let target = t3_store::fork(
        app,
        tx,
        thread,
        Some(run),
        false,
        title.as_deref(),
        move |app, tx, result| {
            if let Err(error) = result {
                let title = t!(app, "Failed to fork this response.");
                toast(app, tx, Toast::error(title).description(error.to_string()));
                app.emit(tx, Navigate(Route::Thread(source)));
            }
        },
    );
    app.emit(tx, Navigate(Route::Thread(target)));
}
