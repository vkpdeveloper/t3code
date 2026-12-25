//! Up and Down walk through what was sent in the thread.

use rune::Tx;
use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_store::{Actor, Id, ItemBody, Store, ThreadDetail, load_older};

use crate::Composer;
use crate::draft::splice;
use crate::markdown;
use crate::send::ATTACHMENTS_ONLY;

const PLAN_PREFIX: &str = "PLEASE IMPLEMENT THIS PLAN:";

struct Entry {
    message: Id,
    prompt: String,
    records: Vec<Value>,
}

/// What the person typed themselves, oldest first, without repeats in a row.
fn entries(detail: &ThreadDetail) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for item in detail.items() {
        let ItemBody::UserMessage(message) = &item.body else { continue };
        let own = message.created_by == Actor::User
            && message.sender_thread_id.is_none()
            && message.linked_sender.is_none()
            && message.scheduled_task_id.is_none()
            && message.idle_compaction.is_none();
        let prompt = message.text.trim();
        let skipped =
            prompt.is_empty() || prompt == ATTACHMENTS_ONLY || prompt.starts_with(PLAN_PREFIX);
        if !own || skipped {
            continue;
        }
        let records = message.context.as_ref().and_then(|context| context["records"].as_array());
        let entry = Entry {
            message: message.message_id.clone(),
            // The space keeps a chip at the end a chip.
            prompt: format!("{prompt}{}", if ends_with_chip(prompt) { " " } else { "" }),
            records: records.cloned().unwrap_or_default(),
        };
        match entries.last_mut().filter(|last| last.prompt == entry.prompt) {
            Some(last) => *last = entry,
            None => entries.push(entry),
        }
    }
    entries
}

fn ends_with_chip(prompt: &str) -> bool {
    let line = prompt.rsplit('\n').next().unwrap_or(prompt);
    crate::tokens::find(line, false).last().is_some_and(|token| token.range.end == line.len())
}

/// Which entry comes next. None when the key should move the caret instead; `Some(None)` is the
/// empty message after the newest one.
fn next(count: usize, shown: Option<usize>, is_empty: bool, back: bool) -> Option<Option<usize>> {
    match (shown, back) {
        (Some(at), true) => at.checked_sub(1).map(Some),
        (Some(at), false) => Some(Some(at + 1).filter(|at| *at < count)),
        (None, true) if is_empty => count.checked_sub(1).map(Some),
        _ => None,
    }
}

/// True when the key was used.
pub(crate) fn step(app: &mut App, tx: &mut Tx, thread: &ThreadRef, back: bool) -> bool {
    if t3_attachments::count(app, thread) > 0 {
        return false;
    }
    let Some(detail) = app.get::<Store>().detail(thread) else { return false };
    let Some(draft) = app.get::<Composer>().drafts.get(thread) else { return false };
    let text = &*draft.edit.text;
    let recalled = draft.recalled.as_ref().filter(|(_, shown)| shown == text);
    if recalled.is_none() && (!back || !text.is_empty()) {
        return false;
    }
    let entries = entries(detail);
    let shown = recalled.and_then(|(id, _)| entries.iter().position(|entry| entry.message == *id));
    let Some(target) = next(entries.len(), shown, text.is_empty(), back) else {
        if back && detail.has_older() && !detail.is_loading_older() {
            load_older(app, thread);
            return true;
        }
        return false;
    };
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    let all = 0..draft.edit.text.len();
    match target {
        Some(at) => {
            let doc = markdown::parse(&entries[at].prompt, draft.is_rich());
            draft.recalled = Some((entries[at].message.clone(), doc.text.clone()));
            for record in &entries[at].records {
                draft.add_context(record.clone());
            }
            splice(&mut draft.edit, all, doc);
        }
        None => {
            draft.recalled = None;
            splice(&mut draft.edit, all, markdown::Doc::default());
        }
    }
    crate::input::changed(app, tx, thread);
    true
}

#[cfg(test)]
mod tests {
    use super::next;

    #[test]
    fn history_starts_from_an_empty_message_and_ends_there() {
        assert_eq!(next(2, None, true, true), Some(Some(1)));
        assert_eq!(next(2, None, false, true), None);
        assert_eq!(next(2, Some(1), false, true), Some(Some(0)));
        assert_eq!(next(2, Some(0), false, true), None);
        assert_eq!(next(2, Some(0), false, false), Some(Some(1)));
        assert_eq!(next(2, Some(1), false, false), Some(None));
        assert_eq!(next(0, None, true, true), None);
    }
}
