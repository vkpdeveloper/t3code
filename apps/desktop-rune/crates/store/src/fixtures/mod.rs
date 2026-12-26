//! Made-up projects and threads for examples and tests, never for the app itself. They go in
//! through the same decoding as the server's own data.
//!
//! ```ignore
//! let shown = t3_store::fixtures::fill(app); // after t3_store::register(app)
//! let detail = app.get::<Store>().detail(&shown.long).unwrap();
//! ```

mod conversation;

use rune::Tx;
use serde_json::{Map, Value, json};
use t3_core::{App, ThreadRef};

use crate::detail::DetailEvent;
use crate::shell::ShellEvent;
use crate::wire::{Id, Timestamp, utf16_len};
use crate::{DetailChanged, Store};

pub const ENVIRONMENT: &str = "fixtures";

/// The threads worth opening. Both are open already, so [`Store::detail`] has them; every other
/// thread is only a row.
pub struct Fixtures {
    /// The project of both threads.
    pub project: Id,
    /// Hundreds of rows of every kind. Its last run is at work and streaming, with a task list,
    /// a subagent and two queued messages.
    pub long: ThreadRef,
    /// Stopped at an approval and a set of questions.
    pub asking: ThreadRef,
}

/// Fills the store with four projects and some twenty threads in every state a row can have.
/// Needs no server. Commands on them fail with "not connected".
pub fn fill(app: &mut App) -> Fixtures {
    let now = Timestamp::now();
    let store = app.get_mut::<Store>();
    let shell = store.environments.entry(ENVIRONMENT.into()).or_default();
    let snapshot = json!({
        "kind": "snapshot",
        "snapshot": { "snapshotSequence": 1, "projects": projects(now), "threads": threads(now) },
    });
    if let Some(event) = ShellEvent::read(snapshot) {
        shell.apply([event]);
    }
    let reference =
        |thread: &str| ThreadRef { environment: ENVIRONMENT.into(), thread: thread.into() };
    let shown =
        Fixtures { project: "atlas".into(), long: reference("long"), asking: reference("asking") };
    for (thread, projection) in
        [(&shown.long, conversation::long(now)), (&shown.asking, conversation::asking(now))]
    {
        let open = store.details.entry(thread.clone()).or_default();
        open.keep_open();
        let snapshot =
            json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": projection });
        if let Some(event) = DetailEvent::read(snapshot) {
            open.detail.apply(event);
        }
    }
    shown
}

/// Closes a request of the asking thread, as its answer would.
pub fn resolve(app: &mut App, tx: &mut Tx, thread: &ThreadRef, request: &str) {
    let Some(open) = app.get_mut::<Store>().details.get_mut(thread) else { return };
    for it in open.detail.requests.iter_mut().filter(|it| &*it.id == request) {
        it.status = "resolved".into();
    }
    open.detail.revision = crate::next_revision();
    app.emit(tx, DetailChanged(thread.clone()));
}

/// Adds text to the reply the long thread is writing, as the server's stream would.
pub fn stream_text(app: &mut App, tx: &mut Tx, thread: &ThreadRef, chunk: &str) {
    let Some(open) = app.get_mut::<Store>().details.get_mut(thread) else { return };
    let writing = open.detail.items().rev().find(|item| item.is_streaming());
    let Some((id, text)) = writing.and_then(|item| Some((item.id.clone(), item.text()?))) else {
        return;
    };
    let delta = json!({
        "kind": "text-delta",
        "sequence": open.detail.sequence() + 1,
        "target": "turn-item",
        "id": id,
        "offset": utf16_len(text),
        "chunk": chunk,
        "occurredAt": Timestamp::now(),
    });
    if let Some(delta) = DetailEvent::read(delta) {
        open.detail.apply(delta);
        app.emit(tx, DetailChanged(thread.clone()));
    }
}

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn model(instance: &str, model: &str) -> Value {
    json!({ "instanceId": instance, "model": model })
}

fn projects(now: Timestamp) -> Value {
    let project = |id: &str, title: &str, age: i64, more: Value| {
        let base = json!({
            "id": id,
            "title": title,
            "workspaceRoot": format!("/home/dev/{id}"),
            "createdAt": now.plus(-age),
            "updatedAt": now.plus(-HOUR),
        });
        with(base, more)
    };
    let repository = |name: &str| {
        json!({
            "canonicalKey": format!("github.com/acme/{name}"),
            "webUrl": format!("https://github.com/acme/{name}"),
            "displayName": format!("acme/{name}"),
            "provider": "github",
            "owner": "acme",
            "name": name,
        })
    };
    let script = |id: &str, name: &str, command: &str, icon: &str| json!({ "id": id, "name": name, "command": command, "icon": icon, "runOnWorktreeCreate": id == "setup" });
    json!([
        project(
            "atlas",
            "atlas",
            90 * DAY,
            json!({
                "repositoryIdentity": repository("atlas"),
                "pinnedAt": now.plus(-30 * DAY),
                "defaultModelSelection": model("claudeAgent", "claude-sonnet-4-5"),
                "scripts": [
                    script("dev", "Dev", "bun run dev", "play"),
                    script("test", "Test", "bun test", "test"),
                    script("setup", "Setup", "bun install", "configure"),
                ],
            })
        ),
        project(
            "harbor",
            "harbor",
            60 * DAY,
            json!({
                "repositoryIdentity": repository("harbor"),
                "projectIcon": { "kind": "emoji", "emoji": "⚓" },
                "trackedFolders": [{ "path": "/home/dev/harbor-docs", "name": "harbor-docs" }],
            })
        ),
        project(
            "field-notes",
            "Field notes",
            20 * DAY,
            json!({
                "hasCustomTitle": true,
                "projectIcon": { "kind": "monogram", "text": "FN", "color": "teal" },
            })
        ),
        project("old-site", "old-site", 400 * DAY, json!({ "archivedAt": now.plus(-100 * DAY) })),
    ])
}

fn with(mut base: Value, more: Value) -> Value {
    if let (Value::Object(base), Value::Object(more)) = (&mut base, more) {
        base.extend(more);
    }
    base
}

/// A thread whose last run ended `ago` and has been seen, with `more` on top.
fn thread(now: Timestamp, project: &str, id: &str, title: &str, ago: i64, more: Value) -> Value {
    let base = json!({
        "id": id,
        "projectId": project,
        "title": title,
        "createdBy": "user",
        "creationSource": "web",
        "modelSelection": model("claudeAgent", "claude-sonnet-4-5"),
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "createdAt": now.plus(-ago - 3 * HOUR),
        "updatedAt": now.plus(-ago),
        "status": "completed",
        "latestRunId": format!("{id}-run"),
        "latestRunRequestedAt": now.plus(-ago - 6 * MINUTE),
        "latestRunStartedAt": now.plus(-ago - 6 * MINUTE),
        "latestRunCompletedAt": now.plus(-ago),
        "latestUserMessageAt": now.plus(-ago - 6 * MINUTE),
        "lastVisitedAt": now.plus(-ago + MINUTE),
        "itemCount": 24,
    });
    with(base, more)
}

fn running(now: Timestamp, id: &str, since: i64) -> Map<String, Value> {
    let run = json!({
        "status": "running",
        "activeRunId": format!("{id}-run"),
        "activityRunStatus": "running",
        "activityRunStartedAt": now.plus(-since),
        "latestRunStartedAt": now.plus(-since),
        "latestRunCompletedAt": null,
    });
    run.as_object().cloned().unwrap_or_default()
}

fn threads(now: Timestamp) -> Value {
    let thread = |project: &str, id: &str, title: &str, ago: i64, more: Value| {
        thread(now, project, id, title, ago, more)
    };
    let at_work = |id: &str, since: i64, more: Value| with(running(now, id, since).into(), more);
    let link = |number: u64, title: &str, state: &str, checks: &str, draft: bool| {
        json!({
            "host": "github.com",
            "repository": "acme/atlas",
            "number": number,
            "url": format!("https://github.com/acme/atlas/pull/{number}"),
            "source": "created",
            "linkedAt": now.plus(-DAY),
            "snapshot": {
                "state": state,
                "title": title,
                "headBranch": "feat/search",
                "baseBranch": "main",
                "isDraft": draft,
                "syncedAt": now,
                "additions": 412,
                "deletions": 96,
                "changedFiles": 14,
                "checksState": checks,
            },
        })
    };
    let request = |kind: &str| json!({ "id": "request", "kind": kind, "createdAt": now.plus(-2 * MINUTE), "blocking": true });
    let group = json!({ "id": "release", "name": "Release 4.2" });
    json!([
        thread(
            "atlas",
            "long",
            "Make search instant on large workspaces",
            0,
            at_work(
                "long",
                4 * MINUTE,
                json!({
                    "branch": "feat/search",
                    "worktreePath": "/home/dev/.worktrees/atlas/search",
                    "pinnedAt": now.plus(-DAY),
                    "pinOrderKey": "a0",
                    "pullRequests": [link(218, "Index files in the background", "open", "pending", false)],
                    "runningSubagentCount": 1,
                    "itemCount": 420,
                })
            )
        ),
        thread(
            "atlas",
            "asking",
            "Move sessions to signed cookies",
            MINUTE,
            at_work(
                "asking",
                9 * MINUTE,
                json!({
                    "runtimeMode": "approval-required",
                    "branch": "feat/cookies",
                    "pendingRuntimeRequest": request("command"),
                })
            )
        ),
        thread(
            "atlas",
            "question",
            "Pick a queue for background jobs",
            3 * MINUTE,
            at_work(
                "question",
                5 * MINUTE,
                json!({
                    "interactionMode": "plan",
                    "pendingRuntimeRequest": request("user_input"),
                })
            )
        ),
        thread(
            "atlas",
            "unread",
            "Fix the flaky upload test",
            12 * MINUTE,
            json!({
                "lastVisitedAt": now.plus(-HOUR),
                "branch": "fix/upload-test",
                "pullRequests": [link(221, "Wait for the upload to settle", "open", "success", true)],
            })
        ),
        thread(
            "atlas",
            "failed",
            "Upgrade the bundler",
            40 * MINUTE,
            json!({
                "status": "failed",
                "lastVisitedAt": now.plus(-HOUR),
                "lastError": "The provider closed the connection.",
                "lastErrorClass": "transport_error",
            })
        ),
        thread(
            "atlas",
            "limited",
            "Write the migration guide",
            HOUR,
            json!({
                "status": "failed",
                "lastVisitedAt": now.plus(-2 * HOUR),
                "lastError": "You have reached your usage limit.",
                "lastErrorClass": "usage_limit",
                "usageLimitResetAt": now.plus(2 * HOUR),
            })
        ),
        thread(
            "atlas",
            "background",
            "Watch the deploy",
            5 * MINUTE,
            json!({
                "pendingBackgroundTasks": [{
                    "kind": "command", "taskId": "deploy", "description": "Deploy to staging",
                    "command": "bun run deploy --watch", "awaited": true,
                }],
            })
        ),
        thread(
            "atlas",
            "merged",
            "Cache avatars on disk",
            5 * HOUR,
            json!({
                "pullRequests": [link(207, "Cache avatars on disk", "merged", "success", false)],
                "group": group,
            })
        ),
        thread(
            "atlas",
            "grouped",
            "Draft the release notes for 4.2, covering every change since the last minor",
            6 * HOUR,
            json!({ "group": group })
        ),
        thread(
            "atlas",
            "agent",
            "Benchmark the tokenizer",
            0,
            at_work(
                "agent",
                2 * MINUTE,
                json!({
                    "createdBy": "agent",
                    "creationSource": "mcp",
                    "lineage": { "parentThreadId": "long", "relationshipToParent": "subagent", "rootThreadId": "long" },
                })
            )
        ),
        thread(
            "atlas",
            "fork",
            "Make search instant on large workspaces (fork)",
            2 * HOUR,
            json!({
                "lineage": { "parentThreadId": "long", "relationshipToParent": "fork", "rootThreadId": "long" },
                "forkedFrom": { "type": "run", "threadId": "long", "runId": "run-40" },
            })
        ),
        thread(
            "atlas",
            "settled",
            "Remove the old settings page",
            2 * DAY,
            json!({
                "settledOverride": "settled", "settledAt": now.plus(-2 * DAY),
            })
        ),
        thread(
            "atlas",
            "settled-too",
            "Rename the CLI flags",
            3 * DAY,
            json!({
                "settledOverride": "settled", "settledAt": now.plus(-3 * DAY),
            })
        ),
        thread(
            "harbor",
            "preparing",
            "Add a dark theme",
            0,
            json!({
                "status": "preparing",
                "activityRunStatus": "preparing",
                "activeRunId": "preparing-run",
                "latestRunCompletedAt": null,
                "worktreePath": "/home/dev/.worktrees/harbor/dark",
            })
        ),
        thread(
            "harbor",
            "waiting",
            "Review every open pull request",
            MINUTE,
            at_work(
                "waiting",
                11 * MINUTE,
                json!({
                    "blockedOnThreadWait": true,
                    "modelSelection": model("codex", "gpt-5-codex"),
                })
            )
        ),
        thread(
            "harbor",
            "snoozed",
            "Delete the feature flag after the rollout",
            DAY,
            json!({
                "snoozedAt": now.plus(-DAY), "snoozedUntil": now.plus(2 * DAY),
            })
        ),
        thread(
            "harbor",
            "woke",
            "Check the error rate",
            2 * DAY,
            json!({
                "snoozedAt": now.plus(-2 * DAY), "snoozedUntil": now.plus(-10 * MINUTE),
            })
        ),
        thread(
            "harbor",
            "plan",
            "Plan the billing rewrite",
            8 * HOUR,
            json!({
                "interactionMode": "plan", "hasActionableProposedPlan": true,
            })
        ),
        thread(
            "field-notes",
            "issue",
            "Dates are a day off in Lisbon",
            26 * HOUR,
            json!({
                "issues": [{
                    "tracker": "github", "host": "github.com", "scope": "acme/field-notes", "key": "31",
                    "projectId": "field-notes", "url": "https://github.com/acme/field-notes/issues/31",
                    "source": "manual", "linkedAt": now.plus(-DAY), "displayKey": "#31",
                    "title": "Dates are a day off in Lisbon",
                }],
                "tags": ["bug"],
            })
        ),
        thread(
            "field-notes",
            "new",
            "New thread",
            0,
            json!({
                "status": "idle", "latestRunId": null, "latestRunRequestedAt": null,
                "latestRunStartedAt": null, "latestRunCompletedAt": null, "latestUserMessageAt": null,
                "lastVisitedAt": null, "itemCount": 0,
            })
        ),
    ])
}
