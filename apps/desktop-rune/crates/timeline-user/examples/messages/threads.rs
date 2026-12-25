//! The threads, as a server would send them.

use serde_json::{Value, json};

const AT: &str = "2026-12-25T01:36:05.215Z";

struct Script<'a> {
    thread: &'a str,
    files: &'a [Value],
    items: Vec<Value>,
    runs: Vec<Value>,
    checkpoints: Vec<Value>,
}

impl Script<'_> {
    fn say(&mut self, status: &str, more: Value) {
        let at = self.items.len();
        let mut item = json!({
            "id": format!("item-{at}"), "threadId": self.thread, "runId": format!("run-{}", self.runs.len()),
            "ordinal": at, "type": "user_message", "status": status, "messageId": format!("message-{at}"),
            "createdBy": "user", "creationSource": "web", "inputIntent": "turn_start", "text": "",
            "startedAt": AT, "completedAt": AT, "updatedAt": AT,
        });
        for (name, value) in more.as_object().expect("an object") {
            item[name] = value.clone();
        }
        self.items.push(item);
    }

    fn ask(&mut self, more: Value) {
        let number = self.runs.len() + 1;
        if number == 1 {
            self.checkpoint(0);
        }
        self.runs.push(json!({
            "id": format!("run-{number}"), "threadId": self.thread, "ordinal": number,
            "providerInstanceId": "claudeAgent", "userMessageId": format!("message-{}", self.items.len()),
            "status": "completed", "requestedAt": AT, "startedAt": AT, "completedAt": AT,
        }));
        self.checkpoint(number);
        self.say("completed", more);
    }

    fn checkpoint(&mut self, number: usize) {
        self.checkpoints.push(json!({
            "id": format!("checkpoint-{number}"), "scopeId": "scope", "status": "ready", "files": [],
            "ordinalWithinScope": number, "appRunOrdinal": number, "capturedAt": AT,
        }));
    }

    fn reply(&mut self, text: &str) {
        self.say("completed", json!({ "type": "assistant_message", "text": text }));
    }

    fn file(&self, name: &str) -> Value {
        let file = self
            .files
            .iter()
            .find(|file| file["name"].as_str().is_some_and(|it| it.contains(name)));
        file.unwrap_or_else(|| panic!("no {name} in FILES")).clone()
    }

    fn all(&self, names: &[&str]) -> Vec<Value> {
        names.iter().map(|name| self.file(name)).collect()
    }
}

pub fn shell() -> Value {
    let thread = |id: &str, title: &str| {
        json!({ "id": id, "projectId": "atlas", "title": title, "createdAt": AT, "updatedAt": AT,
            "providerInstanceId": "claudeAgent",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" } })
    };
    json!({ "kind": "snapshot", "snapshot": { "snapshotSequence": 1,
        "projects": [{ "id": "atlas", "title": "Atlas", "workspaceRoot": "/home/dev/atlas",
            "createdAt": AT, "updatedAt": AT }],
        "threads": [
            thread("text", "Faster search"), thread("media", "Screenshots"),
            thread("chips", "Context"), thread("others", "Senders"),
            thread("planner", "Plan the search rewrite"),
        ] } })
}

pub fn thread(name: &str, files: &[Value]) -> Value {
    let mut it = Script { thread: name, files, items: vec![], runs: vec![], checkpoints: vec![] };
    match name {
        "media" => media(&mut it),
        "chips" => chips(&mut it),
        "others" => others(&mut it),
        "empty" => {}
        _ => words(&mut it),
    }
    let rows: Vec<_> = it
        .items
        .iter()
        .map(|item| json!({ "item": item, "visibility": "local", "sourceThreadId": name }))
        .collect();
    json!({
        "thread": { "id": name, "projectId": "atlas", "title": "Faster search", "createdAt": AT, "updatedAt": AT,
            "providerInstanceId": "claudeAgent", "activeProviderThreadId": "provider-thread",
            "worktreePath": "/home/dev/atlas",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" } },
        "providerThreads": [{ "id": "provider-thread", "threadId": name, "providerInstanceId": "claudeAgent",
            "providerSessionId": "session", "status": "idle", "createdAt": AT, "updatedAt": AT }],
        "runs": it.runs, "messages": [], "turnItems": it.items, "visibleTurnItems": rows,
        "checkpointScopes": [{ "id": "scope", "threadId": name, "kind": "root", "cwd": "/home/dev/atlas" }],
        "checkpoints": it.checkpoints, "updatedAt": AT,
    })
}

fn words(it: &mut Script) {
    it.ask(json!({ "text": "Why does the first search after startup take so long?" }));
    it.reply("The walker visits every folder before it answers.");
    it.ask(json!({ "text": "Please make it **fast**:\n\n- read `src/search/walk.ts` first\n- see https://example.com/search\n\n```ts\nconst skip = new Set(ignored);\n```" }));
    it.say(
        "completed",
        json!({ "text": "Also keep the old behaviour behind a flag.", "inputIntent": "steer" }),
    );
    it.say("completed", json!({ "text": "And one more thing.", "inputIntent": "steer" }));
    it.reply("Done.");
    it.ask(json!({ "text": (1..40).map(|line| format!("{line}. A long list of things that should be checked before the release goes out.")).collect::<Vec<_>>().join("\n") }));
    it.reply("All checked.");
    it.say("pending", json!({ "text": "Stop after the first failure.", "inputIntent": "steer" }));
    it.reply("Working.");
    it.say(
        "cancelled",
        json!({ "text": "Never mind.", "inputIntent": "promoted_queued_to_steer" }),
    );
    it.reply("Stopped.");
    it.say("failed", json!({ "text": "Try again?", "freshContext": true }));
}

fn media(it: &mut Script) {
    it.ask(json!({ "text": "This is how it looks now.", "attachments": it.all(&["dashboard"]) }));
    it.reply("Thanks.");
    it.ask(json!({ "attachments": it.all(&["settings-page", "phone", "hills", "logo", "recording.webm"]) }));
    it.reply("Five files.");
    it.ask(json!({ "attachments": it.all(&["phone", "hills"]) }));
    it.reply("Two pictures.");
    it.ask(json!({ "text": "Here are the numbers.", "attachments": it.all(&["timings", "build.log", "archive"]) }));
    it.reply("A voice message next.");
    it.ask(json!({ "attachments": it.all(&["8000ms", "chime.wav"]) }));
    it.reply("And one that is gone.");
    it.ask(json!({ "attachments": [{ "type": "image", "id": "missing", "name": "gone.png", "mimeType": "image/png", "sizeBytes": 10 }] }));
}

fn chips(it: &mut Script) {
    let link =
        |label: &str, kind: &str, id: &str| format!("[{label}](t3-context://v1/{kind}/{id})");
    let shot = it.file("dashboard");
    let base = |kind: &str, id: &str, label: &str, more: Value| {
        let mut record = json!({ "version": 1, "contextId": id, "kind": kind, "label": label });
        for (name, value) in more.as_object().expect("an object") {
            record[name] = value.clone();
        }
        record
    };
    let records = vec![
        base("mention", "m1", "walk.ts", json!({ "path": "src/search/walk.ts" })),
        base("skill", "s1", "code-review", json!({ "name": "code-review" })),
        base(
            "terminal",
            "t1",
            "Terminal 1",
            json!({ "terminalId": "t", "terminalLabel": "Terminal 1",
            "lineStart": 12, "lineEnd": 14, "text": "$ bun test search\n 41 pass\n 1 fail" }),
        ),
        base(
            "element",
            "e1",
            "SearchBox",
            json!({ "pageUrl": "http://localhost:3000", "pageTitle": "Atlas",
            "tagName": "input", "selector": "main > form > input", "htmlPreview": "<input type=\"search\">",
            "componentName": "SearchBox", "source": { "fileName": "src/SearchBox.tsx", "lineNumber": 8 } }),
        ),
        base(
            "preview-annotation",
            "a1",
            "Atlas",
            json!({ "annotationId": "a", "pageUrl": "http://localhost:3000",
            "pageTitle": "Atlas", "comment": "This should be wider.", "targetSummary": "1 element",
            "styleChanges": [{ "targetId": "x", "selector": "input", "property": "width", "previousValue": "200px", "value": "320px" }],
            "elements": [], "elementIds": [], "regionCount": 1, "strokeCount": 2, "screenshotContextId": "i1" }),
        ),
        base(
            "review-comment",
            "r1",
            "walk.ts",
            json!({ "sectionId": "turn:1", "sectionTitle": "Turn 1",
            "filePath": "src/search/walk.ts", "startIndex": 0, "endIndex": 1, "rangeLabel": "+14 to +15",
            "text": "Can this be a set?", "diff": "@@ -14,1 +14,2 @@\n-const skip = [];\n+const skip = new Set(ignored);\n+queue.push(root);", "fenceLanguage": "diff" }),
        ),
        base(
            "review-comment",
            "q1",
            "index.ts",
            json!({ "sectionId": "file:src/index.ts", "sectionTitle": "File excerpt",
            "filePath": "src/search/index.ts", "startIndex": 11, "endIndex": 13, "rangeLabel": "L12 to L14",
            "text": "", "diff": "export function search(query: string) {\n  return index.lookup(query);\n}", "fenceLanguage": "ts" }),
        ),
        base(
            "review-comment",
            "p1",
            "#42",
            json!({ "sectionId": "pull-request:42", "sectionTitle": "Pull request",
            "filePath": "", "startIndex": 0, "endIndex": 0, "rangeLabel": "", "text": "", "diff": "", "fenceLanguage": "",
            "pullRequest": { "number": 42, "title": "Index files in the background", "url": "https://github.com/acme/atlas/pull/42",
                "headBranch": "index", "baseBranch": "main", "state": "open", "isDraft": false } }),
        ),
        base(
            "thread",
            "h1",
            "Old title",
            json!({ "environmentId": "scene", "threadId": "planner", "title": "Old title" }),
        ),
        base(
            "image",
            "i1",
            "dashboard.png",
            json!({ "attachmentId": shot["id"], "name": "dashboard.png" }),
        ),
    ];
    let text = format!(
        "Look at {} and run {} on it. The tests say {}, and {} is too narrow, see {}.\n\nAbout {}: {} does this already, planned in {}. Compare {} with {}, then run $code-review again, for $5.",
        link("walk.ts", "mention", "m1"),
        link("code-review", "skill", "s1"),
        link("Terminal 1 L12-14", "terminal", "t1"),
        link("SearchBox", "element", "e1"),
        link("Atlas", "preview-annotation", "a1"),
        link("walk.ts", "review-comment", "r1"),
        link("#42", "review-comment", "p1"),
        link("Old title", "thread", "h1"),
        link("dashboard.png", "image", "i1"),
        link("lost", "mention", "gone"),
    );
    it.ask(json!({ "text": text, "attachments": [shot], "context": { "version": 1, "records": records } }));
    it.reply("On it.");
    it.ask(
        json!({ "text": format!("{}\n\nWhat calls this?", link("index.ts", "review-comment", "q1")),
        "context": { "version": 1, "records": records } }),
    );
    it.reply("Only the palette.");
}

fn others(it: &mut Script) {
    let long = "## Findings\n\nThe walker reads ignored folders.\n\n1. Skip them early\n2. Cache the list\n\n```ts\nconst skip = new Set(ignored);\n```";
    it.ask(json!({ "text": long, "createdBy": "agent", "creationSource": "agent", "senderThreadId": "planner" }));
    it.reply("Taking it from there.");
    it.ask(json!({ "text": "Check the nightly numbers and report anything slower than yesterday.", "createdBy": "agent",
        "creationSource": "agent", "scheduledTaskId": "nightly" }));
    it.reply("Nothing is slower.");
    it.ask(json!({ "text": "Continue where you stopped.", "createdBy": "agent", "creationSource": "server" }));
    it.reply("Continuing.");
    it.ask(json!({ "text": "x", "attachments": it.all(&["hills", "phone", "timings"]),
        "context": { "version": 1, "records": [], "guest": { "name": "Sam", "text": "Could the button be **green**?" } } }));
    it.reply("Sure.");
    it.ask(json!({ "text": "First of two." }));
    it.ask(json!({ "text": "Second of two, sent right after." }));
}
