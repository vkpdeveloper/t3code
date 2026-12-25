//! What a reviewer does: writes, replies, resolves, reacts and submits.

use rune::{TextEdit, Tx};
use rune_kit::diff::{LineRange, LineRef};
use serde_json::{Value, json};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Toast, close as close_popup, toast};

use crate::load::{ask, failed, refresh_activity};
use crate::model::{Emoji, Pending, Position, Reaction, Verdict};
use crate::state::{Key, LineDraft, Review, find, find_mut};
use crate::{drafts, handoff, patch};

/// Which diff a line comment is written in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Code,
    /// An excerpt of the guide's current stop.
    Excerpt(usize),
}

/// Whether lines can be selected to say something about them.
pub fn can_select(app: &App, key: &Key, place: Place) -> bool {
    find(app, key).is_some_and(|review| {
        (review.can_comment_on_lines() || handoff::is_available(app, key))
            && (place != Place::Code || review.commit.is_none())
            && review.notes.draft.is_none()
    })
}

/// Opens the composer under the last line of `range`.
pub fn start_comment(app: &mut App, tx: &mut Tx, key: &Key, place: Place, range: LineRange) {
    if !can_select(app, key, place) {
        return;
    }
    let Some(review) = find_mut(app, key) else { return };
    let ranges =
        review.detail.as_ref().is_some_and(|detail| detail.capabilities.review.range_comment);
    let pair = match place {
        Place::Code => review.file_pair(range.file).map(|(file, shown)| (file.clone(), shown)),
        Place::Excerpt(index) => review.guide.card(index).and_then(|card| {
            let path = card.path.as_str();
            let file = review.pages.get(&None)?.files().find(|file| file.path() == path)?;
            Some((file.clone(), card.state.files().first()?))
        }),
    };
    let found = pair
        .and_then(|(file, shown)| Some((patch::anchor(&file.diff, shown, range, ranges)?, file)));
    let Some(((position, start), file)) = found else {
        let title = t(app, "Comments must be anchored to a line within the diff.", &[]);
        toast(app, tx, Toast::info(title));
        return;
    };
    let (side, line) = position.anchor();
    let unified = place != Place::Code || review.is_unified();
    let drawn = patch::place(&file.diff, patch::side(side), line, unified);
    let renamed = file.diff.old_path.as_deref().filter(|old| *old != file.path());
    review.notes.draft = Some(LineDraft {
        place,
        path: file.path().to_owned(),
        old_path: renamed.map(str::to_owned),
        range,
        at: drawn.unwrap_or(LineRef::new(patch::side(side), line)),
        position,
        start,
        text: TextEdit::default(),
    });
    match place {
        Place::Code => review.code.state.set_selection(Some(range)),
        Place::Excerpt(_) => {}
    }
    review.annotate();
    tx.motion(motion::LAYOUT);
    tx.focus("line-composer", false);
    tx.scroll_into_view("line-composer-card");
}

pub fn cancel_comment(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    review.notes.draft = None;
    review.code.state.set_selection(None);
    review.annotate();
}

/// Keeps the open line comment for the review.
pub fn add_comment(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    if !review.can_comment_on_lines() {
        return add_to_agent(app, tx, key);
    }
    let written = review.notes.draft.as_ref().is_some_and(|d| !d.text.text.trim().is_empty());
    let Some(draft) = review.notes.draft.take_if(|_| written) else { return };
    review.drafts.pending.push(Pending {
        id: format!("pending-review-comment-{}", t3_store::new_id()),
        path: draft.path,
        old_path: draft.old_path,
        position: draft.position,
        start_position: draft.start,
        body: draft.text.text.trim().to_owned(),
    });
    review.reviewing = true;
    cancel_comment(app, key);
    drafts::save(app, key);
}

/// Hands the selected lines to an agent with what was written about them.
pub fn add_to_agent(app: &mut App, tx: &mut Tx, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    let written = review.notes.draft.as_ref().is_some_and(|d| !d.text.text.trim().is_empty());
    let Some(draft) = review.notes.draft.take_if(|_| written) else { return };
    let files = [&None, &review.commit].into_iter().filter_map(|scope| review.pages.get(scope));
    let file = files.flat_map(|pages| pages.files()).find(|file| file.path() == draft.path);
    let lines = file.map(|file| patch::quote(&file.diff, draft.range)).unwrap_or_default();
    let place = format!("{}:{}", draft.path, draft.at.line);
    let request = draft.text.text.trim().to_owned();
    cancel_comment(app, key);
    handoff::add_lines(app, tx, key, place, lines, request);
}

/// Whether the host can apply a suggested change to the lines being commented.
pub fn can_suggest(review: &Review) -> bool {
    let host =
        review.detail.as_ref().is_some_and(|it| matches!(&*it.provider, "github" | "gitlab"));
    let draft = review.notes.draft.as_ref();
    host && review.can_comment_on_lines()
        && draft.is_some_and(|draft| !matches!(draft.position, Position::Deleted { .. }))
}

/// Puts a suggestion block with the commented lines in the composer, ready to change.
pub fn suggest(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key).filter(|review| can_suggest(review)) else { return };
    let gitlab = review.detail.as_ref().is_some_and(|detail| detail.provider == "gitlab");
    let Some(mut draft) = review.notes.draft.take() else { return };
    // Without a start the host attaches the comment to the last line only.
    let range = match draft.start {
        Some(_) => draft.range,
        None => LineRange { start: draft.at, end: draft.at, ..draft.range },
    };
    let mut files = review.pages.values().flat_map(|pages| pages.files());
    let file = files.find(|file| file.path() == draft.path);
    let lines = file.map(|file| patch::quote(&file.diff, range)).unwrap_or_default();
    // A suggestion replaces new lines, so the removed ones are not part of it.
    let kept = lines.iter().filter(|line| !line.starts_with('-'));
    let kept: Vec<&str> = kept.map(|line| &line[1..]).collect();
    let name = match kept.len() {
        // GitLab counts back from the commented line.
        count @ 1.. if gitlab => format!("suggestion:-{}+0", count - 1),
        _ => "suggestion".to_owned(),
    };
    let before = if draft.text.text.trim().is_empty() { "" } else { "\n" };
    draft.text.insert(&format!("{before}```{name}\n{}\n```\n", kept.join("\n")));
    review.notes.draft = Some(draft);
}

pub fn remove_pending(app: &mut App, key: &Key, id: &str) {
    let Some(review) = find_mut(app, key) else { return };
    review.drafts.pending.retain(|comment| comment.id != id);
    review.annotate();
    drafts::save(app, key);
}

pub fn discard_pending(app: &mut App, key: &Key) {
    let Some(review) = find_mut(app, key) else { return };
    review.drafts.pending.clear();
    review.annotate();
    drafts::save(app, key);
}

/// Runs one command on a conversation at a time. `id` is what shows as busy.
fn command(
    app: &mut App,
    key: &Key,
    id: &str,
    method: &str,
    input: Value,
    done: impl FnOnce(&mut App, &mut Tx, &Key, Result<Value, String>) + Send + 'static,
) {
    let Some(review) = find_mut(app, key).filter(|review| review.notes.busy.is_none()) else {
        return;
    };
    review.notes.busy = Some(id.to_owned());
    ask(app, key, method, input, move |app, tx, key, answer| {
        if let Some(review) = find_mut(app, key) {
            review.notes.busy = None;
        }
        let worked = answer.is_ok();
        done(app, tx, key, answer);
        if worked {
            refresh_activity(app, key);
        }
    });
}

pub fn reply(app: &mut App, key: &Key, thread: &str) {
    let Some(text) = find(app, key).and_then(|review| review.notes.replies.get(thread)) else {
        return;
    };
    let body = text.text.trim().to_owned();
    if body.is_empty() {
        return;
    }
    let input = json!({ "threadId": thread, "body": body });
    let thread = thread.to_owned();
    command(
        app,
        key,
        &thread.clone(),
        "pullRequests.replyToThread",
        input,
        move |app, tx, key, answer| {
            match answer {
                Ok(_) => {
                    let Some(review) = find_mut(app, key) else { return };
                    // What was typed while it was on its way stays.
                    if review.notes.replies.get(&thread).is_some_and(|it| it.text.trim() == body) {
                        review.notes.replies.remove(&thread);
                    }
                    // The next read has the new comment, on whichever page it falls.
                    review.notes.more.remove(&thread);
                }
                Err(error) => failed(app, tx, "Reply could not be posted", &error),
            }
        },
    );
}

pub fn set_resolved(app: &mut App, key: &Key, thread: &str, resolved: bool) {
    let input = json!({ "threadId": thread, "resolved": resolved });
    let id = thread.to_owned();
    command(
        app,
        key,
        thread,
        "pullRequests.setThreadResolution",
        input,
        move |app, tx, key, answer| match answer {
            Ok(_) => {
                let Some(review) = find_mut(app, key) else { return };
                let mut threads = review.activity.review_threads.iter_mut();
                if let Some(thread) = threads.find(|thread| thread.id == id) {
                    thread.is_resolved = resolved;
                }
                review.annotate();
            }
            Err(error) => failed(app, tx, "The conversation could not be updated", &error),
        },
    );
}

pub fn save_edit(app: &mut App, key: &Key) {
    let Some((id, text)) = find(app, key).and_then(|review| review.notes.editing.as_ref()) else {
        return;
    };
    let (id, body) = (id.clone(), text.text.trim().to_owned());
    if body.is_empty() {
        return;
    }
    let input = json!({ "commentId": id, "kind": "review-comment", "body": body });
    command(
        app,
        key,
        &id.clone(),
        "pullRequests.updateComment",
        input,
        move |app, tx, key, answer| match answer {
            Ok(_) => {
                let Some(review) = find_mut(app, key) else { return };
                review.notes.editing = None;
                each_comment(review, &id, |comment| comment.body = body.clone());
            }
            Err(error) => failed(app, tx, "The comment could not be saved", &error),
        },
    );
}

fn each_comment(review: &mut Review, id: &str, change: impl Fn(&mut crate::model::Comment)) {
    let first = review.activity.review_threads.iter_mut().flat_map(|t| &mut t.comments);
    let more = review.notes.more.values_mut().flat_map(|more| &mut more.comments);
    first.chain(more).filter(|comment| comment.id == id).for_each(change);
}

pub fn react(app: &mut App, key: &Key, comment: &str, content: Emoji, reacted: bool) {
    let Some(review) = find_mut(app, key) else { return };
    let show = move |review: &mut Review, id: &str, reacted: bool| {
        each_comment(review, id, |comment| set_reaction(&mut comment.reactions, content, reacted));
    };
    show(review, comment, reacted);
    let input = json!({ "subjectId": comment, "content": content, "reacted": reacted });
    let id = comment.to_owned();
    ask(app, key, "pullRequests.setReaction", input, move |app, tx, key, answer| {
        let answer: Result<Value, String> = answer;
        match answer {
            Ok(_) => refresh_activity(app, key),
            Err(error) => {
                if let Some(review) = find_mut(app, key) {
                    show(review, &id, !reacted);
                }
                failed(app, tx, "The reaction could not be saved", &error);
            }
        }
    });
}

fn set_reaction(reactions: &mut Vec<Reaction>, content: Emoji, reacted: bool) {
    let at = reactions.iter().position(|reaction| reaction.content == content);
    match at {
        Some(at) if reactions[at].viewer_has_reacted != reacted => {
            let reaction = &mut reactions[at];
            reaction.viewer_has_reacted = reacted;
            reaction.count =
                if reacted { reaction.count + 1 } else { reaction.count.saturating_sub(1) };
            if reaction.count == 0 {
                reactions.remove(at);
            }
        }
        None if reacted => reactions.push(Reaction {
            content,
            count: 1,
            actors: Vec::new(),
            viewer_has_reacted: true,
        }),
        _ => {}
    }
}

/// Forgejo wants words with a request for changes.
pub fn needs_summary(review: &Review, verdict: Verdict) -> bool {
    verdict == Verdict::RequestChanges
        && review.detail.as_ref().is_some_and(|detail| detail.provider == "forgejo")
}

pub fn can_submit(review: &Review) -> bool {
    let has_text = !review.drafts.summary.text.trim().is_empty();
    !review.sending
        && match verdict(review) {
            verdict if needs_summary(review, verdict) => has_text,
            Verdict::Approve => true,
            _ => has_text || !review.drafts.pending.is_empty(),
        }
}

/// The chosen verdict, or the first allowed one once the choice no longer is.
pub fn verdict(review: &Review) -> Verdict {
    let allowed = review.verdicts();
    let chosen = review.drafts.verdict;
    if allowed.contains(&chosen) { chosen } else { allowed.first().copied().unwrap_or_default() }
}

pub fn submit(app: &mut App, key: &Key, popup: String) {
    let Some(review) = find_mut(app, key).filter(|review| can_submit(review)) else { return };
    let verdict = verdict(review);
    let summary = review.drafts.summary.text.clone();
    let sent: Vec<String> = review.drafts.pending.iter().map(|c| c.id.clone()).collect();
    let comments = review.drafts.pending.iter().map(|comment| {
        let mut comment = json!(comment);
        if let Some(fields) = comment.as_object_mut() {
            fields.remove("id");
        }
        comment
    });
    let comments: Vec<Value> = comments.collect();
    let input = json!({
        "expectedHeadSha": review.detail.as_ref().and_then(|detail| detail.head_sha.clone()),
        "verdict": verdict,
        "body": summary.trim(),
        "comments": comments,
    });
    review.sending = true;
    ask(app, key, "pullRequests.submitReview", input, move |app, tx, key, answer| {
        let answer: Result<Value, String> = answer;
        let Some(review) = find_mut(app, key) else { return };
        review.sending = false;
        match answer {
            Ok(_) => {
                // Anything written since stays for the next review.
                review.drafts.pending.retain(|comment| !sent.contains(&comment.id));
                if review.drafts.summary.text == summary {
                    review.drafts.summary = TextEdit::default();
                }
                review.annotate();
                drafts::save(app, key);
                close_popup(app, tx, &popup);
                let title = match verdict {
                    Verdict::RequestChanges => "Changes requested",
                    _ => "Review submitted",
                };
                let title = t(app, title, &[]);
                toast(app, tx, Toast::success(title));
                crate::load::refresh(app, tx, key);
            }
            Err(error) => {
                let said = t(
                    app,
                    "The host refused the review. Your draft is still here to try again.",
                    &[],
                );
                let error = if error.is_empty() { said } else { error };
                failed(app, tx, "The review could not be submitted", &error);
            }
        }
    });
}

pub fn post_comment(app: &mut App, key: &Key, popup: String) {
    let Some(review) = find_mut(app, key).filter(|review| !review.sending) else { return };
    let body = review.drafts.comment.text.trim().to_owned();
    if body.is_empty() {
        return;
    }
    review.sending = true;
    ask(app, key, "pullRequests.comment", json!({ "body": body }), move |app, tx, key, answer| {
        let answer: Result<Value, String> = answer;
        let Some(review) = find_mut(app, key) else { return };
        review.sending = false;
        match answer {
            Ok(_) => {
                if review.drafts.comment.text.trim() == body {
                    review.drafts.comment = TextEdit::default();
                }
                drafts::save(app, key);
                close_popup(app, tx, &popup);
                refresh_activity(app, key);
            }
            Err(error) => failed(app, tx, "Could not post the comment", &error),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reaction_joins_and_leaves_the_count() {
        let mut reactions = Vec::new();
        set_reaction(&mut reactions, Emoji::Heart, true);
        set_reaction(&mut reactions, Emoji::Heart, true);
        assert_eq!((reactions[0].count, reactions[0].viewer_has_reacted), (1, true));
        reactions[0].count = 3;
        set_reaction(&mut reactions, Emoji::Heart, false);
        assert_eq!((reactions[0].count, reactions[0].viewer_has_reacted), (2, false));
        reactions[0].count = 0;
        set_reaction(&mut reactions, Emoji::Heart, true);
        set_reaction(&mut reactions, Emoji::Heart, false);
        assert!(reactions.is_empty());
    }
}
