//! The two open threads, as the server would send them.

use serde_json::{Value, json};

use super::{HOUR, MINUTE, model, with};
use crate::wire::Timestamp;

/// Collects a thread's rows in order, a little later each time.
struct Script {
    thread: &'static str,
    run: String,
    run_count: i64,
    at: Timestamp,
    items: Vec<Value>,
    messages: Vec<Value>,
    runs: Vec<Value>,
}

impl Script {
    fn new(thread: &'static str, start: Timestamp) -> Self {
        let run = String::new();
        let (items, messages, runs) = (Vec::new(), Vec::new(), Vec::new());
        Self { thread, run, run_count: 0, at: start, items, messages, runs }
    }

    fn item(&mut self, kind: &str, status: &str, more: Value) -> String {
        let id = format!("{}-item-{}", self.thread, self.items.len());
        let started = self.at;
        self.at = self.at.plus(3_400);
        let ended = matches!(status, "completed" | "failed" | "cancelled");
        let base = json!({
            "id": id,
            "threadId": self.thread,
            "runId": self.run,
            "ordinal": self.items.len(),
            "type": kind,
            "status": status,
            "startedAt": started,
            "completedAt": ended.then_some(self.at),
            "updatedAt": self.at,
        });
        self.items.push(with(base, more));
        id
    }

    /// Starts a run with a message from the user.
    fn ask(&mut self, text: &str, status: &str, more: Value) {
        self.run_count += 1;
        self.run = format!("run-{}", self.run_count);
        let message = format!("{}-asked", self.run);
        let queued = status == "queued";
        self.runs.push(json!({
            "id": self.run,
            "threadId": self.thread,
            "ordinal": self.run_count,
            "providerInstanceId": "claudeAgent",
            "modelSelection": model("claudeAgent", "claude-sonnet-4-5"),
            "userMessageId": message,
            "status": status,
            "queuePosition": queued.then_some(self.run_count),
            "requestedAt": self.at,
            "startedAt": (!queued).then_some(self.at),
        }));
        self.messages.push(json!({
            "id": message,
            "threadId": self.thread,
            "runId": self.run,
            "role": "user",
            "text": text,
            "createdBy": "user",
            "creationSource": "web",
            "createdAt": self.at,
            "updatedAt": self.at,
        }));
        let body = json!({
            "messageId": message,
            "createdBy": "user",
            "creationSource": "web",
            "inputIntent": if queued { "queued_turn" } else { "turn_start" },
            "text": text,
        });
        self.item("user_message", "completed", with(body, more));
    }

    fn say(&mut self, text: &str, phase: &str) {
        let id = format!("{}-said-{}", self.run, self.items.len());
        let body = json!({ "messageId": id, "text": text, "phase": phase });
        self.item("assistant_message", "completed", body);
    }

    fn think(&mut self, text: &str) {
        self.item("reasoning", "completed", json!({ "text": text }));
    }

    fn command(&mut self, input: &str, output: &str, exit: i64) {
        let status = if exit == 0 { "completed" } else { "failed" };
        let body = json!({ "input": input, "output": output, "exitCode": exit });
        self.item("command_execution", status, body);
    }

    fn edit(&mut self, file: &str, old: &str, new: &str) {
        let count = |text: &str| text.lines().count();
        self.item(
            "file_change",
            "completed",
            json!({
                "fileName": file,
                "additions": count(new),
                "deletions": count(old),
                "oldStr": old,
                "newStr": new,
                "operation": "update",
            }),
        );
    }

    /// Ends the run, leaving a checkpoint with the files it changed.
    fn finish(&mut self, files: &[(&str, u64, u64)], checkpoints: &mut Vec<Value>) {
        let id = format!("{}-checkpoint", self.run);
        let file = |(path, additions, deletions): &(&str, u64, u64)| json!({ "path": path, "kind": "modified", "additions": additions, "deletions": deletions });
        let files: Vec<_> = files.iter().map(file).collect();
        if !files.is_empty() {
            self.item(
                "checkpoint",
                "completed",
                json!({
                    "checkpointId": id, "scopeId": "scope", "files": files,
                }),
            );
            checkpoints.push(json!({
                "id": id, "scopeId": "scope", "runId": self.run, "status": "ready",
                "ordinalWithinScope": checkpoints.len(), "files": files, "capturedAt": self.at,
            }));
        }
        if let Some(run) = self.runs.last_mut() {
            run["completedAt"] = json!(self.at);
            if !files.is_empty() {
                run["checkpointId"] = json!(id);
            }
        }
        self.at = self.at.plus(MINUTE);
    }

    fn into_projection(self, more: Value) -> Value {
        // The server sends a queued message's item, but no row for it.
        let is_row = |item: &&Value| item["inputIntent"] != "queued_turn";
        let row = |item: &Value| json!({ "item": item, "visibility": "local", "sourceThreadId": self.thread });
        let rows: Vec<_> = self.items.iter().filter(is_row).map(row).collect();
        let base = json!({
            "updatedAt": self.at,
            "visibleTurnItems": rows,
            "turnItems": self.items,
            "messages": self.messages,
            "runs": self.runs,
        });
        with(base, more)
    }
}

fn settings(now: Timestamp, id: &str, title: &str, more: Value) -> Value {
    let base = json!({
        "id": id,
        "projectId": "atlas",
        "title": title,
        "createdBy": "user",
        "creationSource": "web",
        "providerInstanceId": "claudeAgent",
        "modelSelection": model("claudeAgent", "claude-sonnet-4-5"),
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "activeProviderThreadId": "provider-thread",
        "lineage": { "rootThreadId": id },
        "createdAt": now.plus(-9 * HOUR),
        "updatedAt": now,
    });
    with(base, more)
}

const ASKS: [&str; 5] = [
    "Why does the first search after startup take so long?",
    "Can you add a test for paths with spaces?",
    "Rename `scan` to `walk` everywhere.",
    "The index still misses files in nested workspaces. Please look into it.",
    "Show me how much memory this uses on the big repository.",
];

const SUMMARY: &str = r#"Search now reads from an index that is built once and kept up to date.

## What changed

- The index lives in `src/search/index.ts` and is filled **in the background**.
- A file watcher updates it, so nothing is scanned twice.
- Results are ranked by *how recently* you opened the file.

| Workspace | Before | After |
| --- | ---: | ---: |
| 2,000 files | 180 ms | 3 ms |
| 90,000 files | 6.4 s | 11 ms |

```ts
export function search(index: Index, query: string): Match[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  return index.lookup(terms).sort((a, b) => b.score - a.score);
}
```

> The first build still takes about two seconds on the largest workspace.

1. Run `bun test search` to check it.
2. See the [design notes](https://example.com/search) for the details."#;

pub(super) fn long(now: Timestamp) -> Value {
    let mut it = Script::new("long", now.plus(-8 * HOUR));
    let mut checkpoints = Vec::new();
    for turn in 0..40 {
        it.ask(ASKS[turn % ASKS.len()], "completed", json!({}));
        it.think("The walker visits every folder before it answers. Let me see what it skips.");
        it.command("rg -n \"walk\\(\" src", "src/search/walk.ts:14:export function walk(\n", 0);
        if turn % 2 == 0 {
            it.item("file_search", "completed", json!({
                "pattern": "**/*.test.ts",
                "results": [
                    { "fileName": "src/search/walk.test.ts" },
                    { "fileName": "src/search/rank.test.ts", "line": 8, "preview": "test(\"ranks\", () => {" },
                ],
            }));
        }
        let changed = turn % 3 != 0;
        if changed {
            it.edit(
                "src/search/walk.ts",
                "const skip = [];\n",
                "const skip = new Set(ignored);\nqueue.push(root);\n",
            );
        }
        it.say("Folders that Git ignores are now skipped before they are read, so the first search no longer waits for `node_modules`.", "final_answer");
        let files: &[_] = if changed { &[("src/search/walk.ts", 2, 1)] } else { &[] };
        it.finish(files, &mut checkpoints);
    }
    varied(&mut it, &mut checkpoints);

    it.at = now.plus(-4 * MINUTE);
    it.ask(
        "Now measure it on the largest workspace, and keep an eye on memory.",
        "running",
        json!({
            "attachments": [{
                "type": "image", "id": "attachment", "name": "profile.png", "mimeType": "image/png",
                "sizeBytes": 184_320,
            }],
        }),
    );
    let steps = json!([
        { "id": "step-1", "text": "Generate a workspace with 90,000 files", "status": "completed" },
        { "id": "step-2", "text": "Measure the first and second search", "status": "running" },
        { "id": "step-3", "text": "Compare memory before and after", "status": "pending" },
    ]);
    it.item("todo_list", "running", json!({ "planId": "todo", "steps": steps }));
    it.command("bun run scripts/generate.ts --files 90000", "Wrote 90,000 files in 4.1 s\n", 0);
    let subagent = json!({
        "origin": "app_owned",
        "driver": "claude",
        "providerInstanceId": "claudeAgent",
        "childThreadId": "agent",
        "prompt": "Benchmark the tokenizer on its own and report the slowest inputs.",
        "progress": "Running the third of five inputs",
    });
    it.item(
        "subagent",
        "running",
        with(
            subagent.clone(),
            json!({ "subagentId": "subagent", "title": "Benchmark the tokenizer" }),
        ),
    );
    let started = it.at;
    it.item("command_execution", "running", json!({
        "input": "bun run bench search --memory", "output": "warming up...\nfirst search: 11.2 ms\n",
    }));
    it.item(
        "assistant_message",
        "running",
        json!({
            "messageId": "writing", "phase": "commentary", "streaming": true,
            "text": "The first search is down to 11 ms. Memory is next: I am",
        }),
    );
    let (run, at) = (it.run.clone(), it.at);
    it.ask("Then update the changelog.", "queued", json!({}));
    it.ask("And open a pull request once the checks pass.", "queued", json!({}));
    (it.run, it.at) = (run.clone(), at);

    let subagent = with(
        subagent,
        json!({
            "id": "subagent", "threadId": "long", "runId": run, "status": "running",
            "title": "Benchmark the tokenizer", "startedAt": started, "updatedAt": at,
        }),
    );
    let thread = settings(
        now,
        "long",
        "Make search instant on large workspaces",
        json!({
            "branch": "feat/search", "worktreePath": "/home/dev/.worktrees/atlas/search",
        }),
    );
    it.into_projection(json!({
        "thread": thread,
        "subagents": [subagent],
        "plans": [{ "id": "todo", "kind": "todo_list", "runId": run, "status": "active", "steps": steps }],
        "checkpointScopes": [{ "id": "scope", "kind": "root_run", "cwd": "/home/dev/.worktrees/atlas/search" }],
        "checkpoints": checkpoints,
        "providerSessions": [{
            "id": "session", "driver": "claude", "providerInstanceId": "claudeAgent", "status": "running",
        }],
        "providerThreads": [{
            "id": "provider-thread", "driver": "claude", "providerInstanceId": "claudeAgent",
            "appThreadId": "long", "status": "active",
            "contextUsage": { "usedTokens": 124_500, "maxTokens": 200_000, "inputTokens": 123_300, "cachedInputTokens": 104_000, "outputTokens": 1_200, "compactsAutomatically": true, "autoCompactThreshold": 167_000 },
        }],
    }))
}

/// Runs that between them have every other kind of row.
fn varied(it: &mut Script, checkpoints: &mut Vec<Value>) {
    it.ask(
        "Build a proper index so search is instant. Look at how other editors do it first.",
        "completed",
        json!({}),
    );
    it.think("An inverted index over path segments would answer most queries without touching the disk.\n\nThe watcher already reports changes, so it can keep the index fresh.");
    it.item("web_search", "completed", json!({
        "patterns": ["trigram index file search editor"],
        "results": [
            { "title": "How trigram indexes work", "url": "https://example.com/trigrams", "snippet": "Split every name into groups of three letters." },
            { "title": "Fast fuzzy finding", "url": "https://example.com/fuzzy" },
        ],
    }));
    it.item("proposed_plan", "completed", json!({
        "planId": "plan",
        "markdown": "# Instant search\n\n1. Build the index in the background\n2. Update it from the watcher\n3. Rank by recent use",
    }));
    it.item(
        "user_input_request",
        "completed",
        json!({
            "requestId": "answered",
            "questions": [{
                "id": "size", "header": "Size", "question": "How large may the index grow?",
                "options": [
                    { "label": "50 MB", "description": "Fits every workspace seen so far" },
                    { "label": "No limit", "description": "Never drops a file" },
                ],
            }],
            "questionAnswer": { "size": "50 MB" },
        }),
    );
    it.edit(
        "src/search/index.ts",
        "export function search(root: string, query: string) {\n  return walk(root).filter((path) => path.includes(query));\n}\n",
        "export function search(index: Index, query: string): Match[] {\n  const terms = query.toLowerCase().split(/\\s+/).filter(Boolean);\n  return index.lookup(terms).sort((a, b) => b.score - a.score);\n}\n",
    );
    it.command(
        "bun test search",
        "search/index.test.ts:\n(fail) keeps a renamed file [3.10ms]\n  Expected: \"b.ts\"\n  Received: \"a.ts\"\n\n 11 pass\n 1 fail\n",
        1,
    );
    it.say(
        "One test fails: a renamed file keeps its old name in the index. I will handle renames.",
        "commentary",
    );
    it.edit(
        "src/search/watch.ts",
        "",
        "case \"rename\":\n  index.remove(event.from);\n  index.add(event.to);\n  break;\n",
    );
    it.command(
        "bun test search",
        "\n 12 pass\n 0 fail\nRan 12 tests across 3 files. [214.00ms]\n",
        0,
    );
    it.item("dynamic_tool", "completed", json!({
        "title": "Read issue", "toolName": "mcp__tracker__read_issue", "input": { "number": 184 },
        "output": { "title": "Search is slow on large workspaces", "state": "open" },
    }));
    it.item("approval_request", "completed", json!({
        "requestId": "allowed", "requestKind": "command", "prompt": "git push origin feat/search",
    }));
    it.say(SUMMARY, "final_answer");
    it.finish(
        &[
            ("src/search/index.ts", 128, 41),
            ("src/search/watch.ts", 24, 0),
            ("src/search/index.test.ts", 96, 3),
        ],
        checkpoints,
    );

    it.ask("Try it with the experimental parser.", "interrupted", json!({}));
    it.command("bun add parser@next", "error: parser@next failed to resolve\n", 1);
    it.item("run_interrupt_request", "completed", json!({ "message": "Stop requested" }));
    it.item("run_interrupt_result", "completed", json!({ "message": "Stopped" }));
    it.finish(&[], checkpoints);

    it.ask("Go back to the stable one, then summarize where we are.", "failed", json!({}));
    it.item("error", "failed", json!({
        "failure": { "class": "transport_error", "message": "The provider closed the connection.", "retryable": true },
        "retry": { "attempt": 2, "maxAttempts": 5, "retryDelayMs": 4000 },
    }));
    it.item(
        "compaction",
        "completed",
        json!({ "driver": "claude", "beforeTokenCount": 181_000, "afterTokenCount": 22_400 }),
    );
    it.item(
        "system_notice",
        "completed",
        json!({ "message": "The model changed for the next message.", "level": "info" }),
    );
    it.item("notification", "completed", json!({
        "source": { "kind": "command" }, "outcome": "completed", "summary": "Background command finished", "detail": "bun run build",
    }));
    it.item(
        "thread_created",
        "completed",
        json!({ "targetThreadId": "fork", "targetModel": "claude-sonnet-4-5" }),
    );
    it.item(
        "hologram",
        "completed",
        json!({ "title": "A kind this build does not know", "projector": 3 }),
    );
    it.finish(&[], checkpoints);
}

pub(super) fn asking(now: Timestamp) -> Value {
    let mut it = Script::new("asking", now.plus(-9 * MINUTE));
    it.ask("Move sessions from local storage to signed cookies.", "running", json!({}));
    it.think("Signing needs a secret, and existing sessions have to survive the change.");
    it.edit(
        "src/auth/session.ts",
        "localStorage.setItem(\"session\", token);\n",
        "setCookie(response, \"session\", sign(token), { httpOnly: true });\n",
    );
    it.say("The cookie code is in place. I need two things before I go on.", "commentary");
    let asked = it.at;
    it.item("approval_request", "waiting", json!({
        "requestId": "approval", "requestKind": "command",
        "prompt": "bun run migrate:sessions --database production", "reason": "Rewrites every stored session.",
    }));
    it.item("user_input_request", "waiting", json!({
        "requestId": "questions",
        "questions": [
            {
                "id": "lifetime", "header": "Lifetime", "question": "How long should a session last?",
                "options": [
                    { "label": "7 days", "description": "Asks people to sign in weekly" },
                    { "label": "30 days", "description": "What the app does today" },
                ],
            },
            {
                "id": "places", "header": "Scope", "question": "Which apps should share the session?",
                "options": [
                    { "label": "Web", "description": "app.example.com" },
                    { "label": "Admin", "description": "admin.example.com" },
                    { "label": "Docs", "description": "docs.example.com" },
                ],
                "multiSelect": true,
            },
        ],
    }));
    let request = |id: &str, kind: &str| {
        json!({
            "id": id, "nodeId": "node", "kind": kind, "status": "pending", "createdAt": asked,
            "responseCapability": { "type": "live", "supportsFeedback": true },
        })
    };
    let requests = json!([request("approval", "command"), request("questions", "user_input")]);
    let thread = settings(
        now,
        "asking",
        "Move sessions to signed cookies",
        json!({
            "branch": "feat/cookies", "runtimeMode": "approval-required",
        }),
    );
    it.into_projection(json!({ "thread": thread, "runtimeRequests": requests }))
}
