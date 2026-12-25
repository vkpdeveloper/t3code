//! What the stand-in server knows. The conversation itself comes from the store's fixtures; this
//! adds what the card reads beside it. `SCENE=busy` puts many of everything on the thread.

use serde_json::{Value, json};
use t3_prefs::now_ms;
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const GIB: u64 = 1 << 30;

fn at(offset: i64) -> Value {
    serde_json::to_value(Timestamp::now().plus(offset)).expect("a time")
}

fn is_busy() -> bool {
    std::env::var("SCENE").is_ok_and(|scene| scene == "busy")
}

/// The values of a stream or the answer to a call.
pub fn to(method: &str, payload: &Value) -> Option<Value> {
    Some(match method {
        "subscribeServerConfig" => json!([{ "type": "snapshot", "config": config() }]),
        "orchestration.subscribeShell" if is_busy() => shell(),
        "orchestration.subscribeThread" if is_busy() && payload["threadId"] == "long" => agents(),
        "subscribeVcsStatus" => json!([vcs(payload["cwd"].as_str().unwrap_or_default())]),
        "subscribeDiscoveredLocalServers" => json!([{ "servers": servers() }]),
        "scheduledTasks.subscribe" => json!([{ "tasks": tasks() }]),
        "server.getHostResources" => json!({
            "cpuUtilization": 0.42, "cpuCount": 16,
            "availableMemoryBytes": 21 * GIB, "totalMemoryBytes": 64 * GIB,
            "diskFreeBytes": 61 * GIB, "diskTotalBytes": 954 * GIB,
        }),
        "workspace.taskFolder" => json!({ "taskFolder": is_busy().then(task_folder) }),
        "workspace.listFolders" => json!({ "folders": [
            { "path": "/home/dev/atlas-infra", "name": "atlas-infra", "state": "ready" },
            { "path": "/home/dev/atlas-ios", "name": "atlas-ios", "state": "ready" },
        ] }),
        "pullRequests.detail" => pull(payload["number"].as_u64()?),
        "pullRequests.checks" => {
            json!({ "state": "open", "checks": checks(payload["number"].as_u64()?) })
        }
        "issues.detail" => json!({
            "title": "Search misses files in new folders",
            "state": { "category": "open", "name": "Open", "closeReason": null },
            "assignees": [{ "login": "mira", "name": "Mira Holt" }], "commentCount": 4,
        }),
        "orchestration.getThreadTitles" => json!({}),
        _ => return None,
    })
}

fn config() -> Value {
    json!({
        "environment": { "capabilities": {
            "pullRequestChecks": true, "issues": true, "localServerStop": true,
            "pullRequests": true, "scheduledTasks": true,
        } },
        "settings": {},
        "keybindings": [],
        "availableEditors": ["vscode", "zed", "cursor", "file-manager"],
        "hostPressure": { "cpu": "none", "memory": "none", "disk": "none", "io": "none" },
        "providers": [{
            "instanceId": "claudeAgent", "driver": "claudeAgent", "enabled": true, "installed": true,
            "status": "ready", "models": [],
            "usageLimits": { "windows": [
                { "id": "five_hour", "kind": "session", "label": "5h", "usedPercent": 74.0,
                  "resetsAt": at(2 * HOUR), "windowDurationMins": 300 },
                { "id": "seven_day", "kind": "weekly", "label": "Weekly", "usedPercent": 38.0,
                  "resetsAt": at(80 * HOUR), "windowDurationMins": 10_080 },
                { "id": "seven_day_sonnet", "kind": "weekly", "label": "Weekly Sonnet",
                  "usedPercent": 91.0, "resetsAt": at(80 * HOUR), "windowDurationMins": 10_080 },
            ] },
        }],
    })
}

fn vcs(cwd: &str) -> Value {
    let (insertions, deletions, files) =
        if cwd.ends_with("search") { (412, 96, 14) } else { (18, 3, 2) };
    json!({
        "_tag": "snapshot",
        "local": {
            "isRepo": true, "refName": "feat/search",
            "workingTree": { "insertions": 12, "deletions": 4, "files": [], "fileCount": 2 },
            "branchChanges": { "baseRef": "main", "insertions": insertions,
                "deletions": deletions, "files": [], "fileCount": files },
        },
        "remote": { "pr": null },
    })
}

fn servers() -> Value {
    json!([
        { "host": "localhost", "port": 5173, "url": "http://localhost:5173", "processName": "vite",
          "pid": 4242, "terminal": { "threadId": "long", "terminalId": "1" } },
        { "host": "localhost", "port": 8787, "url": "http://localhost:8787", "processName": "bun",
          "pid": 4243, "agent": { "threadId": "long" } },
    ])
}

fn tasks() -> Value {
    json!([
        { "id": "watch", "projectId": "atlas", "prompt": "Compare the latest benchmark results.",
          "workspaceStrategy": { "type": "root" },
          "modelSelection": { "instanceId": "replay", "model": "replay" },
          "runtimeMode": "full-access", "interactionMode": "default",
          "title": "Check the benchmark numbers", "enabled": true, "threadId": "long",
          "schedule": { "type": "interval", "everyMs": 30 * MINUTE },
          "nextRunAt": at(12 * MINUTE), "lastRunStatus": "succeeded" },
        { "id": "report", "projectId": "atlas", "prompt": "Summarize the search results.",
          "workspaceStrategy": { "type": "root" },
          "modelSelection": { "instanceId": "replay", "model": "replay" },
          "runtimeMode": "full-access", "interactionMode": "default",
          "title": "Write the weekly search report", "enabled": false,
          "threadId": "long", "nextRunAt": null, "lastRunStatus": "failed",
          "schedule": { "type": "fixed_time", "timeOfDay": "09:00", "weekdays": [1] } },
    ])
}

fn task_folder() -> Value {
    json!({
        "root": "/home/dev/.worktrees/atlas", "projectRoot": "/home/dev/atlas",
        "repositories": [
            { "repositoryPath": "/home/dev/atlas", "worktreePath": "/home/dev/.worktrees/atlas/search", "name": "atlas" },
            { "repositoryPath": "/home/dev/atlas-docs", "worktreePath": "/home/dev/.worktrees/atlas/docs", "name": "atlas-docs" },
        ],
    })
}

fn checks(number: u64) -> Value {
    let status = |name: &str, status: &str, words: &str| json!({ "name": name, "status": status, "description": words, "url": "https://example.com" });
    let lint = if number == 219 { "failure" } else { "success" };
    let test = if number == 218 { "pending" } else { "success" };
    json!([
        status("Lint", lint, "Took 41 s"),
        status("Test (linux)", test, "Running for 3 min"),
        status("Test (mac)", "success", "Took 4 min"),
        status("Typecheck", "success", "Took 58 s"),
        status("Preview", "skipped", "Nothing to deploy"),
    ])
}

fn pull(number: u64) -> Value {
    json!({
        "title": title(number), "state": "open", "isDraft": number == 220,
        "mergeability": if number == 220 { "conflicting" } else { "mergeable" },
        "additions": 412, "deletions": 96, "changedFiles": 14,
        "headBranch": format!("feat/{number}"), "baseBranch": "main", "headSha": "abc123",
        "checks": checks(number),
        "capabilities": { "actions": ["merge", "ready"], "mergeMethods": ["squash", "merge"] },
        "viewerPermissions": { "actions": ["merge", "ready"] },
    })
}

fn title(number: u64) -> &'static str {
    match number {
        219 => "Rank results by recent use",
        220 => "Show matches while typing",
        _ => "Index files in the background",
    }
}

fn shell() -> Value {
    let link = |number: u64, base: &str, checks: &str| {
        json!({
            "host": "github.com", "repository": "acme/atlas", "number": number,
            "url": format!("https://github.com/acme/atlas/pull/{number}"), "source": "created",
            "linkedAt": at(-HOUR),
            "snapshot": { "state": "open", "title": title(number), "isDraft": number == 220,
                "headBranch": format!("feat/{number}"), "baseBranch": base, "checksState": checks,
                "syncedAt": at(0), "additions": 40, "deletions": 9, "changedFiles": 3 },
        })
    };
    let issue = |key: &str, title: &str| {
        json!({
            "tracker": "github", "host": "github.com", "scope": "acme/atlas", "key": key,
            "projectId": "atlas", "url": format!("https://github.com/acme/atlas/issues/{key}"),
            "source": "user", "linkedAt": at(-HOUR), "displayKey": format!("#{key}"), "title": title,
        })
    };
    let child = |id: &str, title: &str, relationship: &str, status: &str| {
        json!({ "kind": "thread.updated", "location": "active", "thread": {
            "id": id, "projectId": "atlas", "title": title, "status": status, "createdBy": "agent",
            "creationSource": "mcp", "runtimeMode": "full-access", "interactionMode": "default",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
            "createdAt": at(-HOUR), "updatedAt": at(-HOUR),
            "lineage": { "parentThreadId": "long", "rootThreadId": "long", "sideChat": relationship == "side",
                "relationshipToParent": if relationship == "side" { "fork" } else { relationship } },
        } })
    };
    let mut events = vec![
        json!({ "kind": "thread.patched", "location": "active", "threadId": "long", "patch": {
            "pullRequests": [link(218, "main", "pending"), link(219, "feat/218", "failure"), link(220, "feat/219", "success")],
            "issues": [issue("31", "Search misses files in new folders"), issue("44", "Search is slow on network drives")],
        } }),
        child("side-1", "Why does the watcher skip symlinks?", "side", "completed"),
        child("side-2", "Which editors use trigram indexes", "side", "completed"),
        child("flow-thread", "Review the index", "subagent", "running"),
    ];
    events.extend((1..=9).map(|n| {
        child(
            &format!("old-{n}"),
            &format!("Read module {n} of the search code"),
            "subagent",
            "completed",
        )
    }));
    number(events)
}

fn agents() -> Value {
    let agent = |id: &str, status: &str, more: Value| {
        let mut agent = json!({
            "id": id, "threadId": "long", "status": status, "origin": "app_owned",
            "driver": "claudeAgent", "providerInstanceId": "claudeAgent", "prompt": "",
            "startedAt": at(-40 * MINUTE), "updatedAt": at(-20 * MINUTE),
        });
        agent
            .as_object_mut()
            .expect("an object")
            .extend(more.as_object().expect("an object").clone());
        json!({ "kind": "event", "event": { "id": id, "threadId": "long",
            "type": "subagent.updated", "occurredAt": at(0), "payload": agent } })
    };
    let member = |index: u32, label: &str, state: &str, phase: u32| {
        json!({ "index": index, "label": label, "state": state, "phaseIndex": phase,
            "startedAt": now_ms() - 3 * MINUTE,
            "completedAt": (state == "completed").then(|| now_ms() - MINUTE) })
    };
    let mut events = vec![agent(
        "flow",
        "running",
        json!({
            "origin": "provider_native", "title": "Review the index",
        "childThreadId": "flow-thread", "runId": "run-1", "startedAt": at(-3 * MINUTE),
            "workflow": {
                "name": "Review the index",
                "phases": [{ "index": 0, "title": "Read" }, { "index": 1, "title": "Verify" }],
                "agents": [
                    member(0, "Read the walker", "completed", 0), member(1, "Read the ranking", "completed", 0),
                    member(2, "Verify memory use", "running", 1), member(3, "Verify ordering", "queued", 1),
                ],
            },
        }),
    )];
    events.extend((1..=9).map(|n| {
        let status = if n == 4 { "failed" } else { "completed" };
        agent(&format!("sub-{n}"), status, json!({
            "childThreadId": format!("old-{n}"), "completedAt": at(-(20 + n) * MINUTE),
            "title": format!("Read module {n} of the search code"), "result": "Nothing unusual here.",
        }))
    }));
    number(events)
}

fn number(mut events: Vec<Value>) -> Value {
    for (index, event) in events.iter_mut().enumerate() {
        event["sequence"] = (index + 2).into();
    }
    events.into()
}
