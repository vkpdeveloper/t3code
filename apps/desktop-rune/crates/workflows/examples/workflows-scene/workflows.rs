//! Runs in every state, one question of each shape, and the files that define them.

use serde_json::{Value, json};

use crate::{DAY, HOUR, MINUTE, from_now};

pub fn answer(environment: &str, method: &str, payload: &Value) -> Option<Value> {
    match method {
        "workflows.subscribe" if environment == "rack" => {
            Some(json!({ "workflows": [], "runs": [], "questions": [], "definition": null }))
        }
        "workflows.subscribe" => Some(list()),
        "workflows.get" => detail(payload["runId"].as_str().unwrap_or_default()),
        "workflows.answer" | "workflows.cancel" | "workflows.resume" => Some(Value::Null),
        "workflows.getDefinition" => Some(folder()),
        "workflows.saveDefinition" => Some(json!({ "changed": false, "problems": [
            { "message": "Cannot find name 'brieff'.", "line": 9 }] })),
        "workflows.deleteDefinition" => Some(json!({ "changed": true, "problems": [] })),
        _ => None,
    }
}

fn run(id: &str, workflow: &str, title: &str, status: &str, started: i64, more: Value) -> Value {
    let ended = !["running", "waiting", "paused"].contains(&status);
    let mut run = json!({
        "runId": id, "workflow": workflow, "version": 1, "title": title, "status": status,
        "detail": null, "result": null, "pauses": 0, "retired": false, "resumesAt": null,
        "parentRunId": null, "parentStep": null, "tags": [],
        "startedAt": from_now(-started), "updatedAt": from_now(-started / 2),
        "endedAt": ended.then(|| from_now(-started / 2)),
    });
    merge(&mut run, more);
    run
}

fn merge(into: &mut Value, more: Value) {
    if let (Some(into), Value::Object(more)) = (into.as_object_mut(), more) {
        into.extend(more);
    }
}

fn pull(number: u32, title: &str, state: Option<&str>) -> Value {
    json!({ "kind": "pullRequest", "key": number.to_string(), "address": { "number": number }, "title": title,
        "url": format!("https://github.com/acme/studio/pull/{number}"), "state": state,
        "steps": ["review", "fix-findings"] })
}

fn issue(key: &str, title: &str) -> Value {
    json!({ "kind": "issue", "key": key, "address": { "key": key }, "title": title,
        "url": format!("https://github.com/acme/studio/issues/{key}"), "state": "open", "steps": [] })
}

fn runs() -> Vec<Value> {
    vec![
        run(
            "review",
            "review-pr",
            "Review #482: Keep drafts when a tab closes",
            "waiting",
            14 * MINUTE,
            json!({ "detail": "agent fix-findings", "subject": pull(482, "Keep drafts when a tab closes", None),
                "progress": { "done": 4, "step": { "name": "fix-findings", "startedAt": from_now(-3 * MINUTE) } } }),
        ),
        run(
            "release",
            "release",
            "Release 0.9.2",
            "waiting",
            50 * MINUTE,
            json!({ "detail": "ask ship" }),
        ),
        run(
            "build",
            "build-apps",
            "Build 0.9.2 for every platform",
            "completed",
            45 * MINUTE,
            json!({ "parentRunId": "release", "parentStep": "build", "result": { "installers": 6 } }),
        ),
        run(
            "triage",
            "triage-issues",
            "Triage #479: Crash when the socket drops",
            "waiting",
            3 * HOUR,
            json!({ "detail": "ask duplicate", "subject": issue("479", "Crash when the socket drops") }),
        ),
        run(
            "nightly",
            "nightly-checks",
            "Nightly checks",
            "paused",
            6 * HOUR,
            json!({ "detail": "The test server did not start within 60 seconds.", "resumesAt": from_now(12 * MINUTE) }),
        ),
        run(
            "digest",
            "weekly-digest",
            "Digest for week 51",
            "completed",
            DAY,
            json!({ "result": { "posted": "#releases", "summary": "18 changes, 3 of them need a note in the release post" } }),
        ),
        run(
            "sweep",
            "sweep-branches",
            "Sweep merged branches",
            "stopped",
            2 * DAY,
            json!({ "detail": "Nothing to sweep: no branch is older than 30 days." }),
        ),
        run(
            "skip",
            "review-pr",
            "Review #470: Bump the linter",
            "skipped",
            3 * DAY,
            json!({ "detail": "Only a version bump." }),
        ),
    ]
}

fn questions() -> Vec<Value> {
    let asked = |run: &str, name: &str, kind: &str, ago: i64, request: Value| {
        json!({ "runId": run, "name": name, "kind": kind, "askedAt": from_now(-ago),
            "thread": null, "request": request })
    };
    vec![
        asked(
            "release",
            "ship",
            "ship",
            20 * MINUTE,
            json!({
            "title": "Ship 0.9.2 to everyone?",
            "data": { "body": "All six installers are built and signed. **Two things changed** since the last release:\n\n- drafts survive a closed tab\n- the socket reconnects after sleep\n\nThe nightly checks are still paused." },
            "choices": ["Ship it", "Hold back"],
            "choiceDetails": [
                { "value": "Ship it", "description": "Publishes the release and posts the notes." },
                { "value": "Hold back", "description": "Keeps the build and stops the run.", "requireReason": true }],
            "links": [{ "label": "Build log", "url": "https://ci.test/runs/1204" }] }),
        ),
        asked(
            "triage",
            "duplicate",
            "triage",
            2 * HOUR,
            json!({
            "title": "Is this the same crash as #441?", "data": { "body": "Both stop in `reconnect()` with a closed socket." },
            "choices": ["Same crash", "New one", "Not sure"] }),
        ),
    ]
}

fn list() -> Value {
    let kind = |kind: &str, label: &str| json!({ "kind": kind, "label": label });
    json!({
        "workflows": [
            { "name": "release", "asks": [kind("ship", "Ship")] },
            { "name": "triage-issues", "asks": [kind("triage", "Triage")] },
            { "name": "review-pr", "asks": [] }, { "name": "nightly-checks", "asks": [] }],
        "runs": runs(), "questions": questions(),
        "definition": { "revision": 1, "problem": null },
    })
}

fn step(name: &str, kind: &str, from: i64, took: Option<i64>, more: Value) -> Value {
    let mut step = json!({ "name": name, "kind": kind, "attempts": 1, "detail": null,
        "status": if took.is_some() { "completed" } else { "running" },
        "threadId": null, "environmentId": null, "result": null, "said": null,
        "startedAt": from_now(-from), "endedAt": took.map(|took| from_now(took - from)) });
    merge(&mut step, more);
    step
}

const REPLY: &str = "I read the change and the tests around it. The draft is saved **before** the tab closes, so the race from last week is gone.\n\nTwo things need a fix:\n\n1. `saveDraft` swallows a full disk, so the person never learns the text is lost.\n2. The new test waits on a timer. Waiting on the write itself would make it steady.\n\nEverything else reads well, and the naming matches the rest of the module.";

fn steps(id: &str) -> Vec<Value> {
    match id {
        "review" => vec![
            step(
                "read-pull-request",
                "step",
                14 * MINUTE,
                Some(600),
                json!({ "result": { "files": 7 } }),
            ),
            step("find-owner", "step", 14 * MINUTE - 700, Some(200), json!({})),
            step(
                "review",
                "agent",
                13 * MINUTE,
                Some(6 * MINUTE),
                json!({ "threadId": "long",
                "result": { "text": REPLY, "findings": 2 }, "said": REPLY }),
            ),
            step(
                "check-types",
                "step",
                13 * MINUTE,
                Some(4 * MINUTE),
                json!({ "result": "No type errors" }),
            ),
            step("wait-for-ci", "wait", 6 * MINUTE, Some(3 * MINUTE), json!({})),
            step("fix-findings", "agent", 3 * MINUTE, None, json!({ "threadId": "asking" })),
        ],
        "release" => vec![
            step(
                "read-changes",
                "step",
                50 * MINUTE,
                Some(900),
                json!({ "result": { "changes": 18 } }),
            ),
            step(
                "write-notes",
                "agent",
                49 * MINUTE,
                Some(4 * MINUTE),
                json!({ "threadId": "long",
                "said": "The notes lead with drafts that survive a closed tab.", "result": "The notes lead with drafts that survive a closed tab." }),
            ),
            step(
                "build",
                "wait",
                45 * MINUTE,
                Some(22 * MINUTE),
                json!({ "result": { "installers": 6 } }),
            ),
            step("ship", "ask", 20 * MINUTE, None, json!({})),
        ],
        "triage" => vec![
            step(
                "look-for-duplicates",
                "agent",
                3 * HOUR,
                Some(5 * MINUTE),
                json!({ "threadId": "long",
                "said": "#441 stops in the same place.", "result": "#441 stops in the same place." }),
            ),
            step("duplicate", "ask", 2 * HOUR, None, json!({})),
        ],
        "nightly" => vec![
            step(
                "update-checkout",
                "step",
                6 * HOUR,
                Some(8_000),
                json!({ "result": "main at 41c0f2e" }),
            ),
            step(
                "start-server",
                "step",
                6 * HOUR - 9_000,
                Some(3 * MINUTE),
                json!({ "status": "failed", "attempts": 3,
                "detail": "The test server did not start within 60 seconds." }),
            ),
        ],
        "digest" => vec![
            step("collect", "step", DAY, Some(40_000), json!({ "result": { "changes": 18 } })),
            step(
                "write",
                "agent",
                DAY - 40_000,
                Some(5 * MINUTE),
                json!({ "threadId": "long", "said": "Written.", "result": "Written." }),
            ),
            step(
                "approve",
                "ask",
                DAY - 6 * MINUTE,
                Some(HOUR),
                json!({ "result": { "choice": "Post it", "reason": "reads well", "by": null } }),
            ),
        ],
        "build" => vec![step(
            "installers",
            "step",
            45 * MINUTE,
            Some(21 * MINUTE),
            json!({ "result": { "installers": 6 } }),
        )],
        _ => Vec::new(),
    }
}

fn detail(id: &str) -> Option<Value> {
    let run = runs().into_iter().find(|run| run["runId"] == id)?;
    let of = |key: &str, all: Vec<Value>| {
        all.into_iter().filter(|one| one[key] == id).collect::<Vec<_>>()
    };
    let references = match id {
        "review" => vec![
            pull(482, "Keep drafts when a tab closes", Some("open")),
            issue("466", "Drafts are lost when a tab closes"),
        ],
        _ => Vec::new(),
    };
    Some(json!({ "run": run, "steps": steps(id), "references": references,
        "questions": of("runId", questions()), "children": of("parentRunId", runs()) }))
}

fn folder() -> Value {
    let source = "const { workflow, step, agent, ask, stop } = T3;\n\n// Reads a pull request, fixes what it finds and says so.\nworkflow(\n  \"review-pr\",\n  { version: 1, payload: Schema.Struct({ number: Schema.Number }) },\n  Effect.fn(function* ({ number }) {\n    const pull = yield* step(\"read-pull-request\", () => read(number));\n    const found = yield* agent(\"review\", { brief: `Review ${pull.title}` });\n    if (found.findings === 0) return yield* stop(\"Nothing to fix.\");\n  }),\n);\n";
    json!({ "directory": "/srv/studio/workflows", "single": false, "problems": [], "files": [
        { "name": "release.ts", "source": source, "workflows": ["release", "build-apps"], "problems": [] },
        { "name": "review-pr.ts", "source": source, "workflows": ["review-pr"], "problems": [] },
        { "name": "nightly.ts", "source": source, "workflows": [], "problems": [{ "message": "Cannot find name 'servr'.", "line": 8 }] }] })
}
