//! What the made-up server has: one thread with every kind of card, and one at its usage limit.

use serde_json::{Value, json};
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

pub fn answer(method: &str, payload: &Value) -> Option<Value> {
    let now = Timestamp::now();
    Some(match method {
        "orchestration.subscribeShell" => {
            let update = |thread: Value| json!({ "kind": "thread.updated", "location": "active", "thread": thread });
            let child = |id: &str, title: &str, status: &str| {
                let running = status == "running";
                shell(
                    now,
                    id,
                    title,
                    json!({
                        "status": status, "activeRunId": running.then_some("run-9"),
                        "latestRunStartedAt": now.plus(-3 * MINUTE),
                        "latestRunCompletedAt": (!running).then(|| now.plus(-MINUTE)),
                        "lineage": { "parentThreadId": "crew", "relationshipToParent": "subagent", "rootThreadId": "crew" },
                    }),
                )
            };
            let mut asking =
                child("asks", "Check the migration on a copy of production", "running");
            asking["pendingRuntimeRequest"] =
                json!({ "id": "r", "kind": "command", "createdAt": now, "blocking": true });
            // Each update needs a number of its own, or the store takes it for one it has.
            let mut updates = json!([
                update(shell(
                    now,
                    "crew",
                    "Ship the search index",
                    if crate::scene() == "panel" {
                        json!({ "status": "running", "activeRunId": "run-3" })
                    } else {
                        json!({ "status": "completed", "latestRunCompletedAt": now })
                    }
                )),
                update(child("bench", "Benchmark the tokenizer", "running")),
                update(child("notes", "Write the release notes", "completed")),
                update(asking),
                update(shell(
                    now,
                    "limit",
                    "Stopped by a limit",
                    json!({
                        "status": "failed", "latestRunId": "run-1", "latestRunCompletedAt": now.plus(-MINUTE),
                        "lastErrorClass": "usage_limit", "usageLimitResetAt": now.plus(3 * HOUR),
                    })
                )),
            ]);
            for (at, update) in updates.as_array_mut().into_iter().flatten().enumerate() {
                update["sequence"] = json!(at + 2);
            }
            updates
        }
        "orchestration.subscribeThread" => {
            let projection = match payload["threadId"].as_str()? {
                "review" => workflow(now),
                "moved" => projection(
                    now,
                    "moved",
                    vec![item(
                        now,
                        "move",
                        "user_message",
                        "completed",
                        json!({
                            "messageId": "thread:import:abc123:continue", "createdBy": "agent",
                            "creationSource": "mcp", "inputIntent": "turn_start",
                            "linkedSender": { "threadId": "crew", "environmentId": "fixtures", "title": "Ship the search index" },
                            "text": "Continue this conversation where it left off."
                        }),
                    )],
                    vec![],
                ),
                "crew" => projection(now, "crew", crew(now), agents(now)),
                "limit" => projection(
                    now,
                    "limit",
                    vec![item(
                        now,
                        "limited",
                        "error",
                        "failed",
                        json!({
                            "runId": "run-1",
                            "failure": { "class": "usage_limit", "message": "You have hit your limit.", "resetAt": now.plus(3 * HOUR) },
                        }),
                    )],
                    Vec::new(),
                ),
                _ => return None,
            };
            json!([{ "kind": "snapshot", "snapshotSequence": 1, "projection": projection }])
        }
        "assets.createUrl" => json!({
            "relativeUrl": "/picture.png", "expiresAt": now.plus(HOUR).0,
            "imageDimensions": { "width": 180, "height": 180 },
        }),
        "threadHandoff.options" => json!({ "options": [
            { "environmentId": "rack", "label": "build-rack", "projectId": null, "reason": "Pick a project",
              "projectSelectionRequired": true,
              "projectChoices": [{ "id": "p", "title": "atlas", "workspaceRoot": "/srv/atlas" }] },
            { "environmentId": "nas", "label": "nas", "projectId": null, "reason": "Claude is not installed" },
        ]}),
        _ => return None,
    })
}

fn with(mut base: Value, more: Value) -> Value {
    if let (Some(base), Value::Object(more)) = (base.as_object_mut(), more) {
        base.extend(more);
    }
    base
}

fn shell(now: Timestamp, id: &str, title: &str, more: Value) -> Value {
    let base = json!({
        "id": id, "projectId": "atlas", "title": title, "createdBy": "user", "creationSource": "web",
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
        "runtimeMode": "full-access", "interactionMode": "default",
        "createdAt": now.plus(-HOUR), "updatedAt": now, "latestRunId": "run-3",
    });
    with(base, more)
}

fn projection(now: Timestamp, thread: &str, items: Vec<Value>, agents: Vec<Value>) -> Value {
    let items: Vec<Value> = items
        .into_iter()
        .enumerate()
        .map(|(ordinal, item)| with(item, json!({ "threadId": thread, "ordinal": ordinal })))
        .collect();
    let rows: Vec<Value> = items
        .iter()
        .map(|item| json!({ "item": item, "visibility": "local", "sourceThreadId": thread }))
        .collect();
    let run = |ordinal: u32, instance: &str, model: &str, status: &str, more: Value| {
        with(
            json!({
                "id": format!("run-{ordinal}"), "threadId": thread, "ordinal": ordinal, "status": status,
                "providerInstanceId": instance, "modelSelection": { "instanceId": instance, "model": model },
                "requestedAt": now.plus(-HOUR), "startedAt": now.plus(-HOUR),
            }),
            more,
        )
    };
    json!({
        "thread": shell(now, thread, "Ship the search index", json!({ "worktreePath": "/home/dev/atlas" })),
        "updatedAt": now, "visibleTurnItems": rows, "turnItems": items, "messages": [],
        "subagents": agents,
        "plans": [{ "id": "plan", "kind": "proposed_plan", "runId": "run-1", "status": "active", "markdown": PLAN }],
        "runs": [
            run(1, "claudeAgent", "claude-sonnet-4-5", "completed", json!({})),
            run(2, "claudeAgent", "claude-opus-4-5", "failed", json!({ "workspacePreparation": { "type": "worktree" } })),
            run(3, "codex", "gpt-5.2-codex", if thread == "crew" { "completed" } else { "failed" }, json!({})),
        ],
    })
}

const PLAN: &str = "# Instant search\n\nKeep an index beside the workspace and update it as files change.\n\n1. Read the tree once, skipping ignored folders.\n2. Store trigrams in a small table.\n3. Search the table first, then the files it names.\n\n## Risks\n\nThe table can go stale when Git switches branches, so a checkout rebuilds what changed.";

fn item(now: Timestamp, id: &str, kind: &str, status: &str, more: Value) -> Value {
    let base = json!({
        "id": id, "runId": "run-1", "type": kind, "status": status,
        "startedAt": now.plus(-5 * MINUTE), "completedAt": now.plus(-4 * MINUTE), "updatedAt": now.plus(-4 * MINUTE),
    });
    with(base, more)
}

fn workflow(now: Timestamp) -> Value {
    let script = r#"export const meta = {
  name: "Review the index writer",
  phases: ["Find", "Check"],
}

export default async function review({ agent, parallel }) {
  const findings = await parallel([
    () => agent("Look for races in the index writer"),
    () => agent("Check for leaks"),
  ])

  for (const finding of findings) {
    await agent(`Verify: ${finding}`)
  }

  return findings
}"#;
    let message = item(
        now,
        "script",
        "user_message",
        "completed",
        json!({
            "messageId": "opening", "createdBy": "agent", "creationSource": "provider",
            "inputIntent": "turn_start", "text": script, "workflowScript": true,
        }),
    );
    let mut result = projection(now, "review", vec![message], vec![]);
    result["thread"]["creationSource"] = json!("provider");
    result["thread"]["lineage"] = json!({
        "parentThreadId": "crew", "relationshipToParent": "subagent", "rootThreadId": "crew"
    });
    result
}

fn crew(now: Timestamp) -> Vec<Value> {
    let it = |id: &str, kind: &str, status: &str, more: Value| item(now, id, kind, status, more);
    let report = json!({
        "kind": "missing_capability", "subject": "No tool to rename a branch",
        "expected": "A way to rename the branch of this thread.",
        "actual": "The tool list has create and delete only.",
        "workaround": "Used git from the terminal.",
        "trace": { "turns": 2, "truncated": true, "entries": [
            { "turn": 1, "type": "user", "length": 42 },
            { "turn": 1, "type": "tool", "tool": "Bash", "outcome": "completed", "durationMs": 1830 },
        ]},
    });
    let trace = json!({ "turns": 2, "textTurns": 2, "truncated": false, "entries": [
        { "turn": 1, "type": "user", "length": 42, "text": "Rename the branch to feat/search, please." },
        { "turn": 2, "type": "assistant", "length": 5, "text": "Done." },
    ]});
    vec![
        it(
            "plan",
            "proposed_plan",
            "completed",
            json!({ "planId": "plan", "title": "Instant search", "markdown": PLAN, "streaming": false }),
        ),
        it(
            "todo",
            "todo_list",
            "running",
            json!({ "planId": "todo", "explanation": "Search first, then the changelog.", "steps": [
                { "id": "1", "text": "Generate a workspace with 90,000 files", "status": "completed" },
                { "id": "2", "text": "Measure the first and second search", "status": "running" },
                { "id": "3", "text": "Compare memory before and after", "status": "pending" },
            ]}),
        ),
        it(
            "agent-1",
            "subagent",
            "running",
            json!({ "subagentId": "bench", "title": "Benchmark the tokenizer", "origin": "app_owned", "driver": "claudeAgent", "providerInstanceId": "claudeAgent", "childThreadId": "bench", "prompt": "Benchmark it" }),
        ),
        it(
            "agent-2",
            "subagent",
            "running",
            json!({ "subagentId": "asks", "origin": "app_owned", "driver": "claudeAgent", "providerInstanceId": "claudeAgent", "childThreadId": "asks", "prompt": "Check it" }),
        ),
        it(
            "agent-3",
            "subagent",
            "failed",
            json!({ "subagentId": "broken", "origin": "provider_native", "driver": "codex", "providerInstanceId": "codex", "prompt": "Port the parser" }),
        ),
        it(
            "agent-4",
            "subagent",
            "running",
            json!({ "subagentId": "review", "origin": "provider_native", "driver": "claudeAgent", "providerInstanceId": "claudeAgent", "prompt": "Review" }),
        ),
        it(
            "news-1",
            "notification",
            "completed",
            json!({ "source": { "kind": "subagent", "childThreadId": "notes" }, "outcome": "completed", "summary": "Release notes are written" }),
        ),
        it(
            "news-2",
            "notification",
            "failed",
            json!({ "source": { "kind": "command" }, "outcome": "failed", "summary": "Background command \"bun run bench --all\" failed with exit code 1", "detail": "error: no such file: bench/all.ts\n    at run (bench.ts:12)" }),
        ),
        it(
            "news-3",
            "notification",
            "completed",
            json!({ "source": { "kind": "monitor" }, "outcome": "completed", "summary": "Deploy finished" }),
        ),
        it(
            "handoff",
            "handoff",
            "completed",
            json!({ "runId": "run-3", "contextHandoffId": "h", "fromModelSelections": [{ "instanceId": "claudeAgent", "model": "claude-opus-4-5" }], "toProviderInstanceId": "codex", "strategy": "summary" }),
        ),
        it(
            "handoff-2",
            "handoff",
            "failed",
            json!({ "runId": "run-3", "contextHandoffId": "h", "fromProviderInstanceId": "claudeAgent", "toProviderInstanceId": "codex", "strategy": "summary" }),
        ),
        it(
            "fork-1",
            "fork",
            "completed",
            json!({ "source": { "type": "run", "threadId": "long", "runId": "r" }, "targetThreadId": "crew" }),
        ),
        it(
            "fork-2",
            "fork",
            "completed",
            json!({ "source": { "type": "node", "nodeId": "n" }, "targetThreadId": "fork" }),
        ),
        it(
            "created-1",
            "thread_created",
            "completed",
            json!({ "title": "Update the changelog for the new search", "targetThreadId": "notes" }),
        ),
        it("compact-1", "compaction", "running", json!({ "driver": "claudeAgent" })),
        it(
            "compact-2",
            "compaction",
            "completed",
            json!({ "driver": "claudeAgent", "beforeTokenCount": 181_000, "afterTokenCount": 22_400, "summary": "The index is built and measured. Memory is next." }),
        ),
        it(
            "compact-3",
            "compaction",
            "failed",
            json!({ "driver": "claudeAgent", "summary": "The provider closed the connection" }),
        ),
        it("stop", "run_interrupt_result", "completed", json!({ "message": "Stopped by user" })),
        it(
            "error-1",
            "error",
            "failed",
            json!({ "title": "Codex stopped", "failure": { "class": "provider_error", "message": "The process exited with code 137. It was probably killed because the machine ran out of memory while building the index for the whole workspace." } }),
        ),
        it(
            "error-2",
            "error",
            "completed",
            json!({ "failure": { "class": "transport_error", "message": "Connection reset by peer." }, "retry": { "attempt": 2, "maxAttempts": 5 } }),
        ),
        it(
            "error-3",
            "error",
            "running",
            json!({ "failure": { "class": "transport_error", "message": "Overloaded." }, "retry": { "attempt": 1, "maxAttempts": 5, "retryDelayMs": 4200 } }),
        ),
        it(
            "error-4",
            "error",
            "failed",
            json!({ "failure": { "class": "usage_limit", "message": "Limit", "resetAt": now.plus(3 * HOUR) } }),
        ),
        it(
            "error-5",
            "error",
            "failed",
            json!({ "runId": "run-2", "title": "Could not prepare the worktree", "failure": { "class": "provider_error", "code": "workspace_preparation_failed", "message": "The branch is already checked out elsewhere." } }),
        ),
        it(
            "error-6",
            "error",
            "failed",
            json!({ "failure": { "class": "permission_error", "message": "Google wants to know it is you.", "verificationUrl": "https://accounts.google.com/verify" } }),
        ),
        it(
            "notice-1",
            "system_notice",
            "completed",
            json!({ "message": "Claude Code updated to 2.1", "level": "info" }),
        ),
        it(
            "notice-2",
            "system_notice",
            "completed",
            json!({ "message": "The sandbox could not start, so commands run without it.", "level": "warning" }),
        ),
        it(
            "asked",
            "user_input_request",
            "completed",
            json!({
                "requestId": "q",
                "questions": [
                    { "id": "a", "header": "Size", "question": "How large may the index grow before it is trimmed?", "options": [{ "label": "50 MB" }, { "label": "200 MB" }] },
                    { "id": "b", "header": "Apps", "question": "Which apps should use it?", "options": [{ "label": "Web" }], "multiSelect": true },
                ],
                "questionAnswer": { "answers": { "a": "50 MB", "b": [] } },
                "answeredBy": { "environmentId": "fixtures", "threadId": "long", "title": "Lead" },
            }),
        ),
        it(
            "approved",
            "approval_request",
            "completed",
            json!({ "requestId": "p", "requestKind": "command", "prompt": "bun run migrate:sessions --database production", "reason": "Rewrites every stored session." }),
        ),
        it(
            "viewed",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "Read", "title": "Read profile.png", "viewedImagePath": "/home/dev/atlas/profile.png", "viewedImageDimensions": { "width": 180, "height": 180 }, "input": {} }),
        ),
        it(
            "shots",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "browser_screenshot", "input": {}, "output": { "content": [{ "type": "image", "mimeType": "image/png", "data": "" }, { "type": "image", "mimeType": "image/png", "data": "" }] } }),
        ),
        it(
            "app",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "mcp__charts__draw", "input": {}, "output": { "content": [{ "type": "text", "text": "Drew 3 series" }], "t3McpApp": { "attachmentId": "a", "server": "charts", "tool": "draw_chart", "resourceUri": "ui://charts/draw" } } }),
        ),
        it(
            "sent",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "mcp__t3-code__send_to_user", "input": { "message": "The first search now takes **11 ms**." } }),
        ),
        it("odd", "hologram", "completed", json!({ "projector": 3 })),
        it(
            "moved",
            "handoff_request",
            "completed",
            json!({ "handoffStatus": "accepted", "acceptedLabel": "build-rack" }),
        ),
        it(
            "reported",
            "feedback_request",
            "completed",
            json!({ "feedbackStatus": "sent", "preview": report }),
        ),
        it(
            "request-feedback",
            "feedback_request",
            "waiting",
            json!({ "feedbackStatus": "pending", "preview": report, "conversationTrace": trace }),
        ),
        it(
            "request-move",
            "handoff_request",
            "waiting",
            json!({ "handoffStatus": "pending", "environmentId": "rack" }),
        ),
    ]
}

fn agents(now: Timestamp) -> Vec<Value> {
    let agent = |id: &str, status: &str, more: Value| {
        with(
            json!({
                "id": id, "threadId": "crew", "runId": "run-3", "origin": "app_owned", "driver": "claudeAgent",
                "providerInstanceId": "claudeAgent", "status": status, "startedAt": now.plus(-3 * MINUTE),
                "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
                "completedAt": (status != "running").then(|| now.plus(-MINUTE)), "updatedAt": now.plus(-MINUTE),
            }),
            more,
        )
    };
    let member = |index: u32, phase: u32, label: &str, state: &str| {
        json!({
            "index": index, "label": label, "state": state, "childThreadId": (index == 0).then_some("bench"), "phaseIndex": phase, "model": "claude-haiku-4-5",
            "totalTokens": 18_200, "toolCalls": 7, "startedAt": now.plus(-2 * MINUTE).0,
            "completedAt": (state != "running").then(|| now.plus(-MINUTE).0), "durationMs": 61_000,
            "prompt": "Look for races in the index writer.", "result": (state == "completed").then_some("No races found."),
        })
    };
    vec![
        agent(
            "bench",
            "running",
            json!({ "childThreadId": "bench", "title": "Benchmark the tokenizer", "prompt": "Benchmark the tokenizer on its own and report the slowest inputs.", "progress": "Running the third of five inputs, the one with the very long lines that made it slow" }),
        ),
        agent(
            "asks",
            "running",
            json!({ "childThreadId": "asks", "prompt": "Check the migration on a copy of production." }),
        ),
        agent(
            "notes",
            "completed",
            json!({ "childThreadId": "notes", "title": "Write the release notes", "prompt": "Write them.", "result": "Added **three** entries to `CHANGELOG.md`." }),
        ),
        agent(
            "broken",
            "failed",
            json!({ "origin": "provider_native", "driver": "codex", "providerInstanceId": "codex", "modelSelection": null, "title": "/root/port_parser", "prompt": "Port the parser", "result": "The build failed: missing header zstd.h" }),
        ),
        agent(
            "review",
            "running",
            json!({ "origin": "provider_native", "childThreadId": "review", "title": "Review", "prompt": "Review the change", "workflow": {
                "name": "Review the index writer", "totalTokens": 91_000, "toolCalls": 31,
                "phases": [{ "index": 0, "title": "Find" }, { "index": 1, "title": "Check" }],
                "agents": [member(0, 0, "Races", "completed"), member(1, 0, "Leaks", "failed"), member(2, 1, "Confirm the leak in the writer", "running"), member(3, 1, "Style", "pending")],
            }}),
        ),
    ]
}
