//! A queued message being edited, while the thread's own draft waits aside.

use rune::Tx;
use t3_attachments::EndEdit;
use t3_core::{App, ThreadRef};
use t3_store::SendMode;

use crate::draft::Draft;
use crate::send::{self, How};
use crate::{Composer, saved};

/// The thread's own draft, and what the queued message was.
pub(crate) struct Aside {
    pub draft: Draft,
    original: String,
    files: usize,
}

pub(crate) fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef, queued: t3_queue::Draft) {
    saved::save(app, thread);
    let composer = app.get_mut::<Composer>();
    composer.held.remove(thread);
    let records = queued.context.as_ref().and_then(|context| context["records"].as_array());
    let records = records.cloned().unwrap_or_default();
    let mut edit = Draft::new(&queued.prompt, records, composer.rich);
    let original = edit.prompt();
    let own = composer.draft_mut(thread);
    edit.edit.focused = own.edit.focused;
    let own = std::mem::replace(own, edit);
    let files = queued.attachments.len();
    composer.aside.insert(thread.clone(), Aside { draft: own, original, files });
    t3_attachments::open_edit(app, tx, thread, &queued.attachments);
    t3_composer_menus::reset(app, thread);
    crate::focus(app, tx, thread);
    tx.animated();
}

pub(crate) fn close(app: &mut App, tx: &mut Tx, thread: &ThreadRef, end: t3_queue::EndEdit) {
    let end = match end {
        t3_queue::EndEdit::Saved => EndEdit::Saved,
        t3_queue::EndEdit::Cancelled => EndEdit::Cancelled,
    };
    bring_back(app, tx, thread, end);
}

fn bring_back(app: &mut App, tx: &mut Tx, thread: &ThreadRef, end: EndEdit) {
    let composer = app.get_mut::<Composer>();
    let Some(aside) = composer.aside.remove(thread) else { return };
    composer.held.remove(thread);
    let draft = composer.draft_mut(thread);
    let focused = draft.edit.focused;
    *draft = aside.draft;
    draft.edit.focused = focused;
    t3_attachments::close_edit(app, tx, thread, end);
    t3_composer_menus::reset(app, thread);
    tx.animated();
}

/// See `t3_queue::Composer::leave_edit`.
pub(crate) fn leave(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Option<bool> {
    let composer = app.get::<Composer>();
    let (aside, draft) = (composer.aside.get(thread)?, composer.drafts.get(thread)?);
    let prompt = draft.prompt();
    let is_changed = prompt != aside.original || t3_attachments::count(app, thread) != aside.files;
    if !is_changed {
        bring_back(app, tx, thread, EndEdit::Cancelled);
        return None;
    }
    // The files the queued message had went with it.
    let gone = draft.contexts.iter().filter(|record| record.get("attachmentId").is_some());
    let gone: Vec<String> =
        gone.filter_map(|record| record["contextId"].as_str().map(str::to_owned)).collect();
    let prompt = t3_queue::without_context(&prompt, &gone);
    let has_draft = !aside.draft.is_empty() || t3_attachments::has_files_aside(app, thread);
    if has_draft || prompt.trim().is_empty() && !t3_attachments::has_added(app, thread) {
        bring_back(app, tx, thread, EndEdit::Cancelled);
        return Some(false);
    }
    app.get_mut::<Composer>().aside.remove(thread);
    t3_attachments::close_edit(app, tx, thread, EndEdit::Kept);
    crate::set_text(app, tx, thread, &prompt);
    Some(true)
}

/// Saves the edit as the queued message. The other way of sending also sends it now.
pub(crate) fn save(app: &mut App, tx: &mut Tx, thread: &ThreadRef, how: How) {
    let attachments = match t3_attachments::ready(app, tx, thread) {
        Ok(attachments) => attachments,
        Err(reason) => return send::not_ready(app, tx, thread, how, reason),
    };
    let context = app.get::<Composer>().drafts.get(thread).and_then(Draft::context);
    let prompt = crate::text(app, thread).trim().to_owned();
    let steers = how == How::Alternate && send::mode(app, thread, true) == SendMode::Steer;
    let written = t3_queue::Draft { prompt, attachments, context };
    t3_queue::save_edit(app, tx, thread, written, steers);
}
