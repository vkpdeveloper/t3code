//! Where a thread sits in the sidebar, what it is called and what it is linked to.

use rune::Tx;
use serde_json::json;
use t3_core::{App, ThreadRef};

use super::{dispatch, dispatch_shown, some, then_archive};
use crate::model::{
    IssueLink, LinkedPullRequest, PullRequestLink, RequestKind, Status, Thread, ThreadGroup,
};
use crate::wire::{Id, Timestamp};
use crate::{Done, Store};

pub fn rename(app: &mut App, tx: &mut Tx, thread: &ThreadRef, title: &str, done: impl Done) {
    let shown = title.to_owned();
    let change = move |thread: &mut Thread, _, _| thread.title.clone_from(&shown);
    let fields = json!({ "title": title });
    dispatch_shown(app, tx, thread, "thread.metadata.update", fields, change, done);
}

/// Has the server write a new title. [`Thread::title_regeneration`] is set meanwhile.
pub fn regenerate_title(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let fields = json!({ "regenerateTitle": true });
    dispatch(app, tx, thread, "thread.metadata.update", fields, done);
}

/// Hides the thread from every list. It must be idle ([`Thread::can_archive`]).
pub fn archive(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    // The server refuses while subagents are at work, so it stays until accepted.
    let change = |thread: &mut Thread, now, accepted| {
        if accepted || thread.running_subagent_count.unwrap_or(0) == 0 {
            thread.archived_at = Some(now);
        }
    };
    let done = then_archive(thread, done);
    dispatch_shown(app, tx, thread, "thread.archive", json!({}), change, done);
}

pub fn unarchive(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let done = then_archive(thread, done);
    dispatch(app, tx, thread, "thread.unarchive", json!({}), done);
}

pub fn delete_thread(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let change = |thread: &mut Thread, now, _| thread.archived_at = Some(now);
    let done = then_archive(thread, done);
    dispatch_shown(app, tx, thread, "thread.delete", json!({}), change, done);
}

/// Deletes a thread only if nothing was ever done in it.
pub fn delete_if_unused(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    dispatch(app, tx, thread, "thread.delete", json!({ "onlyIfUnused": true }), done);
}

/// Marks the thread as done with.
pub fn settle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    dispatch_shown(app, tx, thread, "thread.settle", json!({}), show_settled, done);
}

fn show_settled(thread: &mut Thread, now: Timestamp, accepted: bool) {
    // The server may refuse a thread with work or a question in progress.
    if !accepted && (thread.pending_runtime_request.is_some() || thread.status.is_active()) {
        return;
    }
    thread.pending_runtime_request = None;
    thread.settled_at = thread.settled_at.filter(|_| thread.is_settled()).or(Some(now));
    thread.settled_override = Some("settled".into());
    thread.last_result_at = None;
    if thread.active_order_key.take().is_some() {
        thread.unsettled_at = None;
    }
    thread.active_order_at = None;
    (thread.pinned_at, thread.pin_order_key) = (None, None);
    (thread.snoozed_at, thread.snoozed_until) = (None, None);
}

pub fn unsettle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let change = |thread: &mut Thread, now, _| {
        if thread.settled_override.as_deref() != Some("active") {
            thread.unsettled_at = Some(now);
        }
        thread.settled_override = Some("active".into());
        thread.settled_at = None;
    };
    dispatch_shown(app, tx, thread, "thread.unsettle", json!({ "reason": "user" }), change, done);
}

/// Whether the server may settle the thread by itself.
pub fn set_auto_settle(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    enabled: bool,
    done: impl Done,
) {
    let change = move |thread: &mut Thread, now, _| {
        let since = thread.auto_settle_disabled_at.or(Some(now));
        thread.auto_settle_disabled_at = since.filter(|_| !enabled);
    };
    let fields = json!({ "enabled": enabled });
    dispatch_shown(app, tx, thread, "thread.auto-settle.set", fields, change, done);
}

/// Hides the thread until a time, or until it needs the user. Check [`crate::Shell::can_snooze`].
pub fn snooze(app: &mut App, tx: &mut Tx, thread: &ThreadRef, until: Timestamp, done: impl Done) {
    let change = move |thread: &mut Thread, now: Timestamp, accepted: bool| {
        let request = thread.pending_runtime_request.as_ref();
        let refused = request.is_some_and(|request| request.kind != RequestKind::UserInput)
            || matches!(thread.status, Status::Preparing | Status::Queued | Status::Starting);
        if (accepted || !refused) && until > now {
            (thread.snoozed_until, thread.snoozed_at) = (Some(until), Some(now));
        }
    };
    let fields = json!({ "snoozedUntil": until });
    dispatch_shown(app, tx, thread, "thread.snooze", fields, change, done);
}

pub fn unsnooze(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let change = |thread: &mut Thread, _, _| {
        (thread.snoozed_until, thread.snoozed_at) = (None, None);
    };
    dispatch_shown(app, tx, thread, "thread.unsnooze", json!({ "reason": "user" }), change, done);
}

/// Pins the thread, at a place among the pinned ones when `order_key` is given.
pub fn pin(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    order_key: Option<&str>,
    done: impl Done,
) {
    let key = order_key.map(Id::from);
    let change = move |thread: &mut Thread, now, _| {
        if thread.pinned_at.is_none() {
            (thread.pinned_at, thread.pin_order_key) = (Some(now), key.clone());
        }
        if thread.is_settled() {
            thread.settled_override = Some("active".into());
            (thread.settled_at, thread.unsettled_at) = (None, Some(now));
        }
        (thread.snoozed_until, thread.snoozed_at) = (None, None);
    };
    let fields = some(json!({ "orderKey": order_key }));
    dispatch_shown(app, tx, thread, "thread.pin", fields, change, done);
}

pub fn unpin(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    let change = |thread: &mut Thread, _, _| {
        (thread.pinned_at, thread.pin_order_key) = (None, None);
    };
    dispatch_shown(app, tx, thread, "thread.unpin", json!({}), change, done);
}

/// Moves a pinned thread. Pinned threads sort by their keys, as text.
pub fn reorder_pinned(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    order_key: &str,
    done: impl Done,
) {
    let key = Id::from(order_key);
    let change = move |thread: &mut Thread, _, _| thread.pin_order_key = Some(key.clone());
    let fields = json!({ "orderKey": order_key });
    dispatch_shown(app, tx, thread, "thread.pin.reorder", fields, change, done);
}

/// Moves a thread in the active list, where those with a key sort by it, as text.
pub fn reorder_active(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    order_key: &str,
    done: impl Done,
) {
    let key = Id::from(order_key);
    let change = move |thread: &mut Thread, now, _| {
        (thread.active_order_key, thread.active_order_at) = (Some(key.clone()), Some(now));
    };
    let fields = json!({ "orderKey": order_key });
    dispatch_shown(app, tx, thread, "thread.active.reorder", fields, change, done);
}

/// Puts the thread in a group, or takes it out with None.
pub fn set_group(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    group: Option<ThreadGroup>,
    done: impl Done,
) {
    let fields = json!({ "group": group });
    let change = move |thread: &mut Thread, _, _| thread.group.clone_from(&group);
    dispatch_shown(app, tx, thread, "thread.group.set", fields, change, done);
}

pub fn set_tag(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    tag: &str,
    tagged: bool,
    done: impl Done,
) {
    let name = tag.to_owned();
    let change = move |thread: &mut Thread, _, _| {
        let has = thread.tags.contains(&name);
        match tagged {
            true if !has => thread.tags.push(name.clone()),
            false if has => thread.tags.retain(|held| *held != name),
            _ => {}
        }
    };
    let fields = json!({ "tag": tag, "tagged": tagged });
    dispatch_shown(app, tx, thread, "thread.tag.set", fields, change, done);
}

/// Records that the user is looking at the thread, which clears its unread mark. `opened` counts
/// it as an opening too, and `search` is what was typed to find it: both rank search results.
/// Call it when a thread opens and again when a run ends while it is on screen.
pub fn visit(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    opened: bool,
    search: Option<&str>,
    done: impl Done,
) {
    // A clock behind the server's must not leave the thread unread.
    let completed = app
        .get::<Store>()
        .thread(thread)
        .and_then(|it| it.result_at().or(it.latest_run_completed_at));
    let at = completed.max(Some(Timestamp::now()));
    let change = move |thread: &mut Thread, _, _| {
        thread.last_visited_at = thread.last_visited_at.max(at);
    };
    let fields = some(json!({
        "visitedAt": at,
        "opened": opened.then_some(true),
        "searchQuery": search,
    }));
    dispatch_shown(app, tx, thread, "thread.visit", fields, change, done);
}

/// The server refuses when no run has completed.
pub fn mark_unread(app: &mut App, tx: &mut Tx, thread: &ThreadRef, done: impl Done) {
    // As the server does it: seen just before the last report, and a snooze that is over
    // ends, or the row would say it woke again.
    let change = |thread: &mut Thread, now, _| {
        let Some(completed) = thread.result_at() else { return };
        thread.last_visited_at = Some(completed.plus(-1));
        if thread.snoozed_until.is_some_and(|until| until <= now) {
            (thread.snoozed_until, thread.snoozed_at) = (None, None);
        }
    };
    dispatch_shown(app, tx, thread, "thread.mark-unread", json!({}), change, done);
}

/// Links a pull request the user picked. Only the link's address fields are sent.
pub fn link_pull_request(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    link: &PullRequestLink,
    done: impl Done,
) {
    let fields = some(json!({
        "host": link.host,
        "repository": link.repository,
        "number": link.number,
        "url": link.url,
        "source": link.source,
        "repositoryWebUrl": link.repository_web_url,
    }));
    dispatch(app, tx, thread, "thread.pull-request.link", fields, done);
}

pub fn unlink_pull_request(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    link: &PullRequestLink,
    done: impl Done,
) {
    let fields = json!({ "host": link.host, "repository": link.repository, "number": link.number });
    dispatch(app, tx, thread, "thread.pull-request.unlink", fields, done);
}

/// Wakes the thread for a pull request's checks and comments, until `until`: `checks` or `merged`.
/// None stops that.
pub fn watch_pull_request(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    link: &PullRequestLink,
    until: Option<&str>,
    done: impl Done,
) {
    let fields = some(json!({
        "host": link.host,
        "repository": link.repository,
        "number": link.number,
        "watching": until.is_some(),
        "until": until,
    }));
    dispatch(app, tx, thread, "thread.pull-request.watch", fields, done);
}

/// Sets the one pull request whose branch the thread works on.
pub fn set_linked_pull_request(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    pull_request: Option<&LinkedPullRequest>,
    done: impl Done,
) {
    let fields = json!({ "linkedPullRequest": pull_request });
    dispatch(app, tx, thread, "thread.metadata.update", fields, done);
}

pub fn link_issue(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    issue: &IssueLink,
    done: impl Done,
) {
    let fields = json!({
        "tracker": issue.tracker,
        "host": issue.host,
        "scope": issue.scope,
        "key": issue.key,
        "projectId": issue.project_id,
        "url": issue.url,
        "displayKey": issue.display_key,
        "title": issue.title,
        "source": issue.source,
    });
    dispatch(app, tx, thread, "thread.issue.link", fields, done);
}

pub fn unlink_issue(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    issue: &IssueLink,
    done: impl Done,
) {
    let fields = json!({
        "tracker": issue.tracker,
        "host": issue.host,
        "scope": issue.scope,
        "key": issue.key,
    });
    dispatch(app, tx, thread, "thread.issue.unlink", fields, done);
}
