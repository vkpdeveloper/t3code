//! Editing a queued message in the composer.

use rune::Tx;
use serde_json::Value;
use t3_core::{App, ThreadRef, motion};
use t3_prefs::t;
use t3_store::{Id, NewMessage, Store};
use t3_ui::{Toast, toast};

use crate::chips;
use crate::queue::{self, strip, strip_mut};
use crate::stash::{self, Draft, EndEdit};
use crate::workflow::{Queued, Sender};

/// The message being edited. What is written is in the composer.
pub struct Edit {
    pub run: Id,
    pub is_saving: bool,
    /// The message as it was queued.
    original: Draft,
}

/// A guest's words stay as they wrote them.
pub fn can_edit(item: &Queued) -> bool {
    item.run.is_some() && !matches!(item.sender, Sender::Guest(_))
}

/// An open question has the composer for its answer.
pub fn is_blocked(app: &App, thread: &ThreadRef) -> bool {
    let detail = app.get::<Store>().detail(thread);
    detail.is_some_and(|detail| detail.pending_questions().into_iter().next().is_some())
}

/// The last queued message, when it can be edited now.
pub fn latest(app: &App, thread: &ThreadRef) -> Option<Id> {
    let strip = strip(app, thread);
    let is_taken = strip.is_some_and(|strip| strip.edit.is_some() || strip.busy.is_some());
    if is_taken || is_blocked(app, thread) {
        return None;
    }
    let flow = queue::flow(app, thread);
    let (item, run) = flow.runs().next_back()?;
    can_edit(item).then(|| run.clone())
}

pub fn start(app: &mut App, tx: &mut Tx, thread: &ThreadRef, run: &Id) {
    let flow = queue::flow(app, thread);
    let Some(item) = flow.find(run).filter(|item| can_edit(item)) else { return };
    let Some(composer) = stash::composer(app).filter(|_| !is_blocked(app, thread)) else { return };
    let open = strip(app, thread).and_then(|strip| strip.edit.as_ref());
    if open.is_some_and(|edit| edit.is_saving) {
        return;
    }
    cancel(app, tx, thread);
    let original = Draft {
        prompt: item.text.clone(),
        attachments: item.attachments.clone(),
        context: item.context.clone(),
    };
    let index = flow.items.iter().position(|item| item.run.as_ref() == Some(run));
    let strip = strip_mut(app, thread);
    strip.expanded |= index >= Some(queue::visible(flow.items.len(), strip.expanded));
    strip.edit = Some(Edit { run: run.clone(), is_saving: false, original: original.clone() });
    (composer.open_edit)(app, tx, thread, original);
    settle(tx);
}

pub fn cancel(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if strip_mut(app, thread).edit.take_if(|edit| !edit.is_saving).is_some() {
        close(app, tx, thread, EndEdit::Cancelled);
    }
}

fn close(app: &mut App, tx: &mut Tx, thread: &ThreadRef, end: EndEdit) {
    if let Some(composer) = stash::composer(app) {
        (composer.close_edit)(app, tx, thread, end);
    }
    settle(tx);
}

/// Saves what the composer holds as the queued message, and with `then_send` sends it.
pub fn save(app: &mut App, tx: &mut Tx, thread: &ThreadRef, written: Draft, then_send: bool) {
    let Some(edit) = strip_mut(app, thread).edit.as_mut().filter(|edit| !edit.is_saving) else {
        return;
    };
    let Draft { prompt, attachments, context } = written;
    if matches!(prompt.split_whitespace().next(), Some("/side" | "/btw")) {
        let title = t(app, "Queued message not updated", &[]);
        let help = "A queued message can't move to a side chat. Remove /side or /btw to save it.";
        return toast(app, tx, Toast::warning(title).description(t(app, help, &[])));
    }
    let before = &edit.original;
    let is_removed = |file: &&t3_store::Attachment| attachments.iter().all(|it| it.id != file.id);
    let records =
        |file: &t3_store::Attachment| attachment_records(before.context.as_ref(), &file.id);
    let removed: Vec<String> =
        before.attachments.iter().filter(is_removed).flat_map(records).collect();
    let text = chips::without_context(&prompt, &removed);
    let message = NewMessage {
        context: context_for(context.as_ref(), &text),
        attachments: attachments.clone(),
        ..NewMessage::text(chips::with_bootstrap(&text, !attachments.is_empty()))
    };
    edit.is_saving = true;
    let (place, run) = (thread.clone(), edit.run.clone());
    tx.animated();
    t3_store::edit_queued(app, tx, thread, &run.clone(), &message, move |app, tx, result| {
        let strip = strip_mut(app, &place);
        match result {
            Ok(()) => {
                strip.edit = None;
                close(app, tx, &place, EndEdit::Saved);
                if then_send {
                    queue::send_now(app, tx, &place, &run);
                }
            }
            Err(error) => {
                if let Some(edit) = &mut strip.edit {
                    edit.is_saving = false;
                }
                crate::fail(app, tx, "Could not save the edited queued message.", &error);
                // It may have been sent meanwhile.
                queue::refresh(app, tx, &place);
            }
        }
    });
}

/// Hands an unsaved edit to the composer when its message has already left the queue. The result
/// of a save on its way decides instead.
pub fn keep_if_sent(app: &mut App, tx: &mut Tx, thread: &ThreadRef, queued: &[Id]) {
    let is_gone = |edit: &mut Edit| !edit.is_saving && !queued.contains(&edit.run);
    if strip_mut(app, thread).edit.take_if(is_gone).is_none() {
        return;
    }
    let Some(composer) = stash::composer(app) else { return };
    let kept = (composer.leave_edit)(app, tx, thread);
    settle(tx);
    let Some(kept) = kept else { return };
    let name = app.get::<Store>().thread(thread).map(|it| it.title.clone()).unwrap_or_default();
    let outcome = if kept {
        "Your unsaved edit in \u{201c}{title}\u{201d} was kept in the composer."
    } else {
        "Your unsaved edit in \u{201c}{title}\u{201d} was discarded."
    };
    let title = t(app, "Queued message is no longer queued", &[]);
    let left = if kept { Toast::info(title) } else { Toast::warning(title) };
    toast(app, tx, left.description(t(app, outcome, &[("title", name.as_str().into())])));
}

/// The stash holds only what the composer does, so a message with files of its own stays queued.
pub fn can_stash(app: &App, thread: &ThreadRef) -> bool {
    let edit = strip(app, thread).and_then(|strip| strip.edit.as_ref());
    edit.is_none_or(|edit| !edit.is_saving && edit.original.attachments.is_empty())
}

/// Takes the edited message out of the queue, now that the stash has it. False when none is being
/// edited.
pub fn stashed(app: &mut App, tx: &mut Tx, thread: &ThreadRef, entry: Id) -> bool {
    let Some(edit) = &mut strip_mut(app, thread).edit else { return false };
    edit.is_saving = true;
    let (place, run) = (thread.clone(), edit.run.clone());
    t3_store::cancel_queued(app, tx, thread, &run, move |app, tx, result| {
        let strip = strip_mut(app, &place);
        if result.is_ok() {
            strip.edit = None;
            return close(app, tx, &place, EndEdit::Saved);
        }
        if let Some(edit) = &mut strip.edit {
            edit.is_saving = false;
        }
        stash::take(app, &entry);
        let title = t(app, "Could not move the queued message to the stash", &[]);
        let help = t(app, "The message is still queued.", &[]);
        toast(app, tx, Toast::error(title).description(help));
        queue::refresh(app, tx, &place);
    });
    true
}

fn settle(tx: &mut Tx) {
    tx.animated();
    tx.motion(motion::LAYOUT);
}

/// The context records that stand for one attachment.
pub fn attachment_records(context: Option<&Value>, attachment: &str) -> Vec<String> {
    let records = context.and_then(|context| context["records"].as_array());
    let own = |record: &&Value| record["attachmentId"] == attachment;
    let id = |record: &Value| record["contextId"].as_str().map(str::to_owned);
    records.into_iter().flatten().filter(own).filter_map(id).collect()
}

/// The records the text still refers to. None once there are none.
pub fn context_for(context: Option<&Value>, text: &str) -> Option<Value> {
    let mut context = context?.clone();
    let named: Vec<_> = chips::chips(text).into_iter().filter_map(|chip| chip.context).collect();
    if let Some(records) = context.get_mut("records").and_then(Value::as_array_mut) {
        records.retain(|record| {
            record["contextId"].as_str().is_some_and(|id| named.iter().any(|name| name == id))
        });
        if records.is_empty() {
            return None;
        }
    }
    Some(context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_save_keeps_only_the_context_the_text_names() {
        let context = json!({ "version": 1, "records": [
            { "contextId": "a", "kind": "image", "attachmentId": "file-1" },
            { "contextId": "b", "kind": "thread" },
        ] });
        let kept = context_for(Some(&context), "see [T](t3-context://v1/thread/b)").unwrap();
        assert_eq!(kept["records"], json!([{ "contextId": "b", "kind": "thread" }]));
        assert_eq!(context_for(Some(&context), "nothing"), None);
        assert_eq!(attachment_records(Some(&context), "file-1"), ["a"]);
    }
}
