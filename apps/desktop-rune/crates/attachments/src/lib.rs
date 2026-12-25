//! Files on the next message: paste, drop, pick, upload, the strip above the editor, and drawing
//! on an image. Everything is per thread, and uploading starts as soon as a file is added.
//!
//! The composer's side of it:
//!
//! ```ignore
//! .on_input_paste(move |app: &mut App, content, tx| {
//!     t3_attachments::paste(app, tx, &thread, content, Paste { text_chars, as_text })
//! })
//! // on send
//! match t3_attachments::take(app, tx, &thread) {
//!     Ok(attachments) => send(NewMessage { attachments, .. }),
//!     Err(reason) => { /* still uploading: keep the draft and show why */ }
//! }
//! // when the server refused the message
//! t3_attachments::put_back(app, tx, &thread, attachments);
//! ```

mod annotate;
mod drop;
mod image;
mod intake;
mod kind;
mod model;
mod paste;
mod saved;
mod strip;
mod upload;
mod viewer;

use std::path::PathBuf;

use rune::{Cx, El, Tx};
use t3_core::{App, Slot, ThreadRef, intent};
use t3_prefs::{t, ui_state};
use t3_store::Attachment;
use t3_ui::{Button, ButtonSize, Icon};

pub use drop::{drop_target, is_dropping};
pub use kind::MAX_FILES;
pub use paste::{Paste, paste};

use model::{Attachments, State};

pub fn register(app: &mut App) {
    app.insert(Attachments::default());
    app.fill(Slot::Overlay("attachments"), viewer::overlay);
    app.on(|app, tx, attach: &intent::AttachFiles| {
        attach_files(app, tx, &attach.thread, attach.paths.clone());
    });
    app.on(|app, tx, connected: &intent::Connected| {
        saved::restore(app, tx, &connected.0);
        upload::reconnected(app, tx, &connected.0);
    });
}

/// Attached files above the editor.
pub fn strip(app: &App, _cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    strip::view(app, thread)
}

/// The paperclip button that opens the file picker.
pub fn attach_button(app: &App, thread: &ThreadRef) -> El {
    let thread = thread.clone();
    let label = t(app, "Attach files", &[]);
    Button::icon(Icon::Paperclip, label.clone())
        .key("attach-files")
        .size(ButtonSize::Sm)
        .tooltip(label)
        .on_press(move |app, tx| choose(app, tx, &thread))
        .build(app)
}

/// Opens the file picker and attaches what is chosen.
pub fn choose(app: &App, tx: &mut Tx, thread: &ThreadRef) {
    let thread = thread.clone();
    let title = t(app, "Attach files", &[]);
    t3_ui::choose_files(tx, &title, &[], move |app, paths, tx| {
        attach_files(app, tx, &thread, paths);
    });
}

/// Attaches local files and starts uploading them.
pub fn attach_files(app: &mut App, tx: &mut Tx, thread: &ThreadRef, paths: Vec<PathBuf>) {
    let files = paths.into_iter().map(intake::Incoming::path).collect();
    intake::add(app, tx, thread, files);
}

/// Attaches a voice recording, a WAV file.
pub fn attach_recording(app: &mut App, tx: &mut Tx, thread: &ThreadRef, wav: Vec<u8>) {
    let file = intake::Incoming {
        name: format!("recording-{}.wav", t3_prefs::now_ms()),
        source: model::Source::Memory(wav.into()),
        mime: Some("audio/wav".into()),
        origin: None,
    };
    intake::add(app, tx, thread, vec![file]);
}

/// How many files the next message has, uploaded or not.
pub fn count(app: &App, thread: &ThreadRef) -> usize {
    app.get::<Attachments>().items(thread).len()
}

/// Why the message cannot go yet, in a few words for the send button. A failed upload does not
/// count: [`take`] starts it again.
pub fn block_reason(app: &App, thread: &ThreadRef) -> Option<String> {
    let waiting = |state: &State| !matches!(state, State::Ready(_) | State::Failed(_));
    let items = app.get::<Attachments>().items(thread);
    match items.iter().filter(|item| waiting(&item.state)).count() {
        0 => None,
        1 => Some(t(app, "Attachment still uploading", &[])),
        _ => Some(t(app, "Attachments still uploading", &[])),
    }
}

/// The files, once all are uploaded, without emptying the strip. Until then the reason comes back
/// and failed uploads are started again.
pub fn ready(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Result<Vec<Attachment>, String> {
    if let Some(failed) = upload::retry_failed(app, tx, thread) {
        return Err(failed);
    }
    Ok(app.get::<Attachments>().stored(thread))
}

/// Empties the strip into the message being sent, or says like [`ready`] why it cannot.
pub fn take(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Result<Vec<Attachment>, String> {
    ready(app, tx, thread)?;
    let taken = app.get_mut::<Attachments>().take(thread);
    saved::save(app, thread);
    tx.animated();
    Ok(taken)
}

/// Puts a message's files back in the strip: after a failed send, or to edit a queued message.
pub fn put_back(app: &mut App, tx: &mut Tx, thread: &ThreadRef, files: Vec<Attachment>) {
    let missing = app.get_mut::<Attachments>().put_back(thread, files);
    for (key, id) in missing {
        saved::load_picture(app, thread, key, id);
    }
    saved::save(app, thread);
    tx.animated();
}

/// Shows a queued message's files in place of the thread's own, which wait for [`close_edit`].
pub fn open_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef, files: &[Attachment]) {
    let missing = app.get_mut::<Attachments>().open_edit(thread, files);
    for (key, id) in missing {
        saved::load_picture(app, thread, key, id);
    }
    tx.animated();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndEdit {
    /// The queued message has the files now.
    Saved,
    Cancelled,
    /// The queued message was sent as it was. What was added since is for the next one.
    Kept,
}

/// Whether the thread has files of its own waiting for [`close_edit`].
pub fn has_files_aside(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Attachments>().has_aside(thread)
}

/// Whether files were added to the queued message being edited.
pub fn has_added(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Attachments>().items(thread).iter().any(|item| !item.is_queued)
}

/// Brings back the files the thread had before [`open_edit`].
pub fn close_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef, end: EndEdit) {
    let added = app.get_mut::<Attachments>().close_edit(thread);
    match end {
        EndEdit::Saved => {}
        EndEdit::Cancelled => {
            for item in added {
                upload::release(app, &thread.environment, &item.state);
            }
        }
        EndEdit::Kept => {
            app.get_mut::<Attachments>().drafts.entry(thread.clone()).or_default().extend(added);
        }
    }
    saved::save(app, thread);
    tx.animated();
}

/// Removes every file from the next message and from the server.
pub fn discard(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    for item in app.get_mut::<Attachments>().drafts.remove(thread).unwrap_or_default() {
        upload::release_item(app, &thread.environment, &item);
    }
    saved::save(app, thread);
    tx.animated();
}

/// Moves the files along when a draft becomes a real thread.
pub fn move_draft(app: &mut App, from: &ThreadRef, to: &ThreadRef) {
    let state = app.get_mut::<Attachments>();
    if let Some(items) = state.drafts.remove(from) {
        state.drafts.entry(to.clone()).or_default().extend(items);
        saved::save(app, from);
        saved::save(app, to);
    }
}

const RESIZE: &str = "attachments.resizeImages";

/// Whether large PNG and JPEG images are made smaller before uploading. On unless turned off.
pub fn resizes_images(app: &App) -> bool {
    ui_state::get(app, RESIZE).unwrap_or(true)
}

pub fn set_resizes_images(app: &mut App, on: bool) {
    ui_state::set(app, RESIZE, &on);
}
