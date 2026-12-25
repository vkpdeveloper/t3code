//! What the server says about the bots themselves.

use serde_json::{Value, json};

use crate::{DAY, HOME, HOUR, MINUTE, from_now};

fn bot(id: &str, name: &str, pet: &str, thread: &str, more: Value) -> Value {
    let mut bot = json!({
        "id": id, "name": name, "pet": pet, "instructions": "Watch the nightly build and tell me what broke.",
        "antiJobs": "Never push to main.", "threadId": thread, "projectId": "atlas",
        "folder": format!("/home/dev/bots/{id}"),
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
        "routineModelSelection": null, "dailyRunCap": null, "paused": false, "muted": false,
        "rememberWholeConversation": false, "watchAll": "off", "voice": { "preset": "warm" },
        "morningBrief": null, "quietHours": null, "reasoningLimit": "high",
        "createdAt": from_now(-20 * DAY), "updatedAt": from_now(-HOUR),
        "recentRuns": [], "sessions": [], "pendingOks": 0, "runsToday": 0,
    });
    if let (Some(bot), Value::Object(more)) = (bot.as_object_mut(), more) {
        bot.extend(more);
    }
    bot
}

fn bots() -> Value {
    let session = |thread: &str, title: &str, watching: bool, goal: Option<&str>| {
        json!({ "threadId": thread, "projectId": "atlas", "title": title,
            "startedAt": from_now(-5 * HOUR), "watching": watching, "goal": goal,
            "startedByBot": !watching, "followUpsToday": 2 })
    };
    json!([
        bot(
            "bolt",
            "Bolt",
            "dog",
            "bolt-chat",
            json!({
                "dailyRunCap": 20, "runsToday": 6, "pendingOks": u32::from(std::env::var_os("WORKING").is_none()),
                "quietHours": { "from": "22:00", "to": "07:00", "timeZone": "Europe/Berlin" },
                "morningBrief": { "time": "08:30", "timeZone": "Europe/Berlin" },
                "sessions": [
                    session("long", "Make search instant on large workspaces", true, Some("Until the pull request is merged and the largest workspace answers in under 20 ms.")),
                    session("asking", "Move sessions to signed cookies", false, None),
                ],
                "lastReply": { "text": "Found it: the label had no room to shrink.", "at": from_now(-3 * HOUR) },
                "recentRuns": [
                    { "runId": "r9", "trigger": "routine", "outcome": "failed", "at": from_now(-20 * MINUTE),
                      "failure": { "reason": "usage_limit", "message": "Usage limit reached", "about": "Nightly build",
                        "resetsAt": from_now(2 * HOUR), "retryable": true } },
                ],
            })
        ),
        bot(
            "scout",
            "Scout",
            "cat",
            "asking-chat",
            json!({
                "pendingOks": 0, "lastReply": { "text": "There are 1,204 of them. I need two answers before I start.", "at": from_now(-8 * MINUTE) },
            })
        ),
        bot("piper", "Piper", "cat", "piper-chat", json!({})),
        bot(
            "miso",
            "Miso, who writes the release notes",
            "parrot",
            "miso-chat",
            json!({
                "paused": true, "muted": true,
            })
        ),
    ])
}

pub fn answer(method: &str, payload: &Value) -> Option<Value> {
    let bolt = payload["botId"] == "bolt" || payload["threadId"] == "bolt-chat";
    let only = |list: Value| if bolt { list } else { json!([]) };
    Some(match method {
        "bots.subscribe" if std::env::var_os("NO_BOTS").is_some() => json!({ "bots": [] }),
        "bots.subscribe" => json!({ "bots": bots() }),
        "bots.subscribeLive" => json!({ "bots": [], "sessions": [
            { "threadId": "long", "activity": "running" } ] }),
        "bots.subscribeReactions" => json!([]),
        "bots.subscribeHiddenRuns" => json!({ "whole": [], "prompts": [] }),
        "bots.subscribeMessageReactions" => json!({ "reactions": only(json!([
            { "messageId": "said-0", "emoji": "👍", "by": "bot" },
            { "messageId": "said-2", "emoji": "❤️", "by": "user" },
            { "messageId": "said-2", "emoji": "🔥", "by": "user" },
        ])) }),
        "bots.subscribeOkCards" => json!({ "cards": only(json!([
            { "id": "card-0", "title": "Check the nightly build", "status": "approved",
              "routine": { "prompt": "Look at last night's build and say what broke.", "timeOfDay": "08:00", "weekdays": [1, 2, 3, 4, 5] },
              "createdAt": from_now(-2 * DAY + 2 * MINUTE), "answeredAt": from_now(-2 * DAY + 3 * MINUTE) },
            { "id": "card-1", "title": "Merge #218", "detail": "Every check passed and nobody asked for changes.",
              "link": "https://github.com/acme/atlas/pull/218", "status": "pending", "createdAt": from_now(-3 * MINUTE) },
        ])) }),
        "botPets.subscribeJobs" => json!({ "jobs": [
            { "id": "job", "kind": "learn-state", "petId": "dog", "label": "Backflip", "status": "generating",
              "progress": { "done": 1, "total": 3 }, "startedAt": from_now(-MINUTE), "updatedAt": from_now(0) } ] }),
        "botPets.list" => json!({ "custom": [], "overlays": [] }),
        "scheduledTasks.subscribe" => json!({ "timeZone": "Europe/Berlin", "tasks": [
            task("nightly", "Nightly build", json!({ "type": "fixed_time", "timeOfDay": "08:00", "weekdays": [1, 2, 3, 4, 5] }), "ok", true),
            task("inbox", "Look through new issues", json!({ "type": "interval", "everyMs": 2 * HOUR }), "failed", true),
            task("tidy", "Tidy old branches", json!({ "type": "fixed_time", "timeOfDay": "18:00" }), "never", false),
        ] }),
        "bots.activityList" => json!({ "entries": only(json!([
            run("a", "routine", "failed", 20 * MINUTE, Some("Usage limit reached")),
            run("b", "routine", "stayed_quiet", 2 * HOUR, None),
            run("c", "routine", "stayed_quiet", 4 * HOUR, None),
            run("d", "session", "acted", 5 * HOUR, None),
            run("r2", "brief", "replied", DAY, None),
        ])) }),
        "bots.artifactsList" => {
            json!({ "root": "/home/dev/bots/bolt", "truncated": false, "entries": only(json!([
            file("reports", "directory", 0),
            file("reports/builds.md", "file", 8_412),
            file("notes.txt", "file", 310),
        ])) })
        }
        "bots.memoryList" => json!({ "notes": only(json!([
            { "id": "m1", "text": "Prefers short messages, no greetings." },
            { "id": "m2", "text": "The slow runner is called rack-2. A timeout there usually passes on a second try." },
        ])) }),
        "bots.skillsList" => json!({ "skills": only(json!([
            { "name": "read-build-log", "description": "Finds the first real error in a long build log.",
              "path": "/home/dev/bots/bolt/skills/read-build-log/SKILL.md", "uses": 14 },
        ])) }),
        "botSecrets.list" => json!({ "secrets": only(json!([
            { "name": "BUILD_TOKEN", "updatedAt": from_now(-3 * DAY) },
        ])) }),
        _ => return None,
    })
}

fn task(id: &str, title: &str, schedule: Value, last: &str, enabled: bool) -> Value {
    json!({ "id": id, "title": title, "prompt": "Look at it and say what broke.", "enabled": enabled,
        "schedule": schedule, "threadId": "bolt-chat", "projectId": "atlas", "environmentId": HOME,
        "createdAt": from_now(-9 * DAY), "nextRunAt": from_now(5 * HOUR), "lastRunAt": from_now(-20 * MINUTE),
        "lastRunStatus": last })
}

fn run(id: &str, trigger: &str, outcome: &str, ago: i64, reason: Option<&str>) -> Value {
    json!({ "id": id, "trigger": trigger, "outcome": outcome, "startedAt": from_now(-ago),
        "finishedAt": from_now(-ago + MINUTE), "reason": reason, "runId": id })
}

fn file(path: &str, kind: &str, size: u64) -> Value {
    json!({ "path": path, "absolutePath": format!("/home/dev/bots/bolt/{path}"), "kind": kind,
        "sizeBytes": size, "modifiedAt": from_now(-DAY) })
}
