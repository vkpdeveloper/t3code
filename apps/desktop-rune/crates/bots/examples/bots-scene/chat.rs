//! The threads behind the bots, with everything a chat can show.

use serde_json::{Value, json};

use crate::{DAY, HOUR, MINUTE, from_now};

fn model() -> Value {
    json!({ "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" })
}

fn row(id: &str, title: &str, more: Value) -> Value {
    let mut row = json!({
        "id": id, "projectId": format!("{id}-home"), "title": title,
        "createdBy": "user", "creationSource": "web",
        "modelSelection": model(), "runtimeMode": "full-access", "interactionMode": "default",
        "createdAt": from_now(-9 * DAY), "updatedAt": from_now(-MINUTE), "status": "completed",
        "latestRunId": "r6", "latestRunStartedAt": from_now(-4 * MINUTE),
        "latestRunCompletedAt": from_now(-MINUTE), "lastVisitedAt": from_now(0), "itemCount": 12,
    });
    if let (Some(row), Value::Object(more)) = (row.as_object_mut(), more) {
        row.extend(more);
    }
    row
}

/// The bots' threads, on top of those the store's fixtures have.
pub fn shell() -> Value {
    let update = |sequence: u64, thread: Value| {
        json!({ "kind": "thread.updated", "sequence": sequence, "location": "active",
            "thread": thread })
    };
    let work = |since: i64| {
        json!({ "status": "running", "activeRunId": "r6", "activityRunStatus": "running",
            "activityRunStartedAt": from_now(-since), "latestRunCompletedAt": null })
    };
    let mut scout = work(9 * MINUTE);
    scout["pendingRuntimeRequest"] = json!({ "id": "approval", "kind": "command",
        "createdAt": from_now(-7 * MINUTE), "blocking": true });
    json!([
        update(2, row("bolt-chat", "Bolt", work(4 * MINUTE))),
        update(3, row("asking-chat", "Scout", scout)),
        update(4, row("miso-chat", "Miso", json!({ "latestRunId": null }))),
        update(5, row("piper-chat", "Piper", json!({ "lastVisitedAt": from_now(-HOUR) }))),
    ])
}

struct Script {
    thread: &'static str,
    items: Vec<Value>,
    runs: Vec<Value>,
}

impl Script {
    fn item(&mut self, run: &str, ago: i64, kind: &str, status: &str, more: Value) {
        let mut item = json!({
            "id": format!("item-{}", self.items.len()), "threadId": self.thread, "runId": run,
            "ordinal": self.items.len(), "type": kind, "status": status,
            "startedAt": from_now(-ago), "updatedAt": from_now(-ago),
            "completedAt": (status == "completed").then(|| from_now(-ago)),
        });
        if let (Some(item), Value::Object(more)) = (item.as_object_mut(), more) {
            item.extend(more);
        }
        self.items.push(item);
    }

    fn run(&mut self, id: &str, ago: i64, status: &str) {
        self.runs.push(json!({
            "id": id, "threadId": self.thread, "ordinal": self.runs.len() + 1,
            "providerInstanceId": "claudeAgent", "modelSelection": model(), "status": status,
            "requestedAt": from_now(-ago), "startedAt": from_now(-ago),
            "completedAt": (status != "running").then(|| from_now(-ago + 2 * MINUTE)),
        }));
    }

    fn ask(&mut self, run: &str, ago: i64, text: &str, more: Value) {
        let mut body = json!({ "messageId": format!("said-{}", self.items.len()),
            "createdBy": "user", "creationSource": "web", "inputIntent": "turn_start",
            "text": text });
        if let (Some(body), Value::Object(more)) = (body.as_object_mut(), more) {
            body.extend(more);
        }
        self.item(run, ago, "user_message", "completed", body);
    }

    fn say(&mut self, run: &str, ago: i64, text: &str) {
        let body = json!({ "messageId": format!("said-{}", self.items.len()), "text": text,
            "phase": "final_answer" });
        self.item(run, ago, "assistant_message", "completed", body);
    }
}

pub fn thread(id: &str) -> Option<Value> {
    let (thread, title) = match id {
        "bolt-chat" => ("bolt-chat", "Bolt"),
        "miso-chat" => ("miso-chat", "Miso"),
        "piper-chat" => ("piper-chat", "Piper"),
        "asking-chat" => ("asking-chat", "Scout"),
        _ => return None,
    };
    let mut it = Script { thread, items: Vec::new(), runs: Vec::new() };
    let requests = match thread {
        "bolt-chat" => bolt(&mut it),
        "asking-chat" => scout(&mut it),
        _ => json!([]),
    };
    let rows: Vec<_> = it
        .items
        .iter()
        .map(|item| json!({ "item": item, "visibility": "local", "sourceThreadId": thread }))
        .collect();
    let messages: Vec<Value> = Vec::new();
    Some(json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": {
        "updatedAt": from_now(0), "visibleTurnItems": rows, "turnItems": it.items,
        "messages": messages, "runs": it.runs, "runtimeRequests": requests,
        "thread": row(thread, title, json!({ "providerInstanceId": "claudeAgent" })),
    } }))
}

fn bolt(it: &mut Script) -> Value {
    it.run("r1", 2 * DAY, "completed");
    it.ask("r1", 2 * DAY, "Hey Bolt, keep an eye on the nightly build for me?", json!({}));
    it.say(
        "r1",
        2 * DAY - MINUTE,
        "On it. I will check it every morning at 8 and only write when something breaks.",
    );
    it.run("r2", DAY, "completed");
    it.say("r2", DAY, "The build failed last night.\n\n- `search/index.test.ts` timed out twice\n- The other **412 tests** passed\n\nIt looks like the runner was slow, not the code.");
    it.ask("r2", DAY - 3 * MINUTE, "Thanks!", json!({}));
    it.ask("r2", DAY - 3 * MINUTE + 9_000, "Can you try it once more?", json!({}));
    it.say("r2", DAY - 6 * MINUTE, "Passed on the second try, in 4 min 12 s.");
    it.run("r3", 3 * HOUR, "completed");
    it.ask("r3", 3 * HOUR, "Here is what I see on my side. The badge is cut off when the name is long.", json!({
        "attachments": [
            { "type": "image", "id": "shot", "name": "badge.png", "mimeType": "image/png", "sizeBytes": 184_320 },
            { "type": "file", "id": "log", "name": "build-output.log", "mimeType": "text/plain", "sizeBytes": 20_480 },
        ],
    }));
    it.item(
        "r3",
        3 * HOUR - MINUTE,
        "command_execution",
        "completed",
        json!({
        "input": "bun test badge", "output": "12 pass", "exitCode": 0 }),
    );
    it.say("r3", 3 * HOUR - 2 * MINUTE, "Found it: the label had no room to shrink. I opened a pull request with the fix, see [#218](https://github.com/acme/atlas/pull/218).");
    it.run("r6", 4 * MINUTE, "running");
    it.ask("r6", 4 * MINUTE, "[Passed on the second try, in 4 min 12 s.](t3-context://v1/response/response_said-6) Is that slower than last week?", json!({
        "context": { "version": 1, "records": [{ "version": 1, "kind": "response",
            "contextId": "response_said-6", "label": "Passed", "itemId": "item-5",
            "citation": { "text": "Passed on the second try, in 4 min 12 s." } }] },
    }));
    it.item("r6", 3 * MINUTE, "web_search", "running", json!({ "patterns": ["build times"] }));
    json!([])
}

fn scout(it: &mut Script) -> Value {
    it.run("r1", 9 * MINUTE, "running");
    it.ask("r1", 9 * MINUTE, "Clean up the old sessions on the server.", json!({}));
    it.say("r1", 8 * MINUTE, "There are 1,204 of them. I need two answers before I start.");
    it.item(
        "r1",
        7 * MINUTE,
        "approval_request",
        "waiting",
        json!({
        "requestId": "approval", "requestKind": "command",
        "prompt": "bun run sessions:prune --older-than 30d" }),
    );
    it.item(
        "r1",
        7 * MINUTE,
        "user_input_request",
        "waiting",
        json!({
        "requestId": "questions", "questions": [{
            "id": "keep", "header": "Keep", "question": "Which sessions should stay?",
            "options": [
                { "label": "Pinned ones", "description": "38 sessions" },
                { "label": "None", "description": "Everything older than 30 days goes" } ] }] }),
    );
    let request = |id: &str, kind: &str| {
        json!({ "id": id, "nodeId": "node", "kind": kind, "status": "pending",
            "createdAt": from_now(-7 * MINUTE),
            "responseCapability": { "type": "live", "supportsFeedback": true } })
    };
    json!([request("approval", "command"), request("questions", "user_input")])
}
