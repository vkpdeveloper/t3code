use serde_json::{Value, json};

use crate::{DAY, HOUR, MINUTE, from_now};

pub fn answer(environment: &str, method: &str, payload: &Value) -> Option<Value> {
    Some(match method {
        "scheduledTasks.subscribe" if environment == "rack" => {
            json!({ "tasks": [], "timeZone": "Asia/Kolkata" })
        }
        "scheduledTasks.subscribe" => json!({ "tasks": tasks(), "timeZone": "America/New_York" }),
        "scheduledTasks.setEnabled" | "scheduledTasks.runNow" => json!({}),
        "scheduledTasks.listWebhookDeliveries" => json!({ "deliveries": deliveries() }),
        "scheduledTasks.getWebhookDelivery" => {
            let deliveries = deliveries();
            let all = deliveries.as_array()?;
            let found = all.iter().find(|delivery| delivery["id"] == payload["deliveryId"])?;
            json!({ "delivery": found })
        }
        "vcs.listRefs" => json!({ "refs": [
            { "name": "main", "isDefault": true, "current": true, "isRemote": false } ] }),
        _ => return None,
    })
}

fn task(id: &str, title: &str, prompt: &str, more: Value) -> Value {
    let mut task = json!({
        "id": id, "title": title, "prompt": prompt, "enabled": true, "projectId": "atlas",
        "threadId": null, "sendMode": "queue", "threadMode": "new_thread",
        "workspaceStrategy": { "type": "worktree", "baseRef": "main", "startFromOrigin": true },
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
        "runtimeMode": "full-access", "interactionMode": "default", "nextRunAt": null,
        "lastRunAt": null, "lastRunStatus": "never", "lastRunError": null, "runCount": 0,
        "createdAt": from_now(-DAY), "updatedAt": from_now(-DAY),
    });
    if let (Some(task), Value::Object(more)) = (task.as_object_mut(), more) {
        task.extend(more);
    }
    task
}

fn tasks() -> Value {
    json!([
        task(
            "triage",
            "Triage new issues",
            "Label and summarize issues opened since yesterday, then post the summary in the team thread.",
            json!({ "schedule": { "type": "fixed_time", "timeOfDay": "09:30", "weekdays": [1, 2, 3, 4, 5] },
                "nextRunAt": from_now(5 * HOUR), "lastRunStatus": "succeeded", "lastRunAt": from_now(-19 * HOUR),
                "threadMode": "continue", "threadId": "long" })
        ),
        task(
            "flaky",
            "Watch flaky tests",
            "Rerun the flaky suite and report tests that failed twice.",
            json!({ "schedule": { "type": "interval", "everyMs": 6 * HOUR },
                "nextRunAt": from_now(24 * MINUTE), "lastRunStatus": "running", "lastRunAt": from_now(-MINUTE) })
        ),
        task(
            "deps",
            "Nightly dependency check",
            "Update outdated dependencies and open a PR if tests pass.",
            json!({ "schedule": { "type": "fixed_time", "timeOfDay": "02:00", "weekdays": [] },
                "nextRunAt": from_now(40 * MINUTE), "lastRunStatus": "failed", "lastRunAt": from_now(-9 * HOUR),
                "lastRunError": "The worktree could not be created: branch t3/deps already exists in /home/dev/atlas and is checked out elsewhere." })
        ),
        task(
            "deploys",
            "Check each deploy",
            "Look at the deploy of {{body.sha}} and report errors.",
            json!({ "schedule": { "type": "webhook", "signature": { "header": "x-hub-signature-256", "prefix": "sha256=", "encoding": "hex" },
                    "maxDeliveryAgeMinutes": 30,
                    "filters": [{ "path": "body.action", "op": "equals", "value": "completed" },
                        { "path": "body.branch", "op": "in", "value": ["main", "release"] }],
                    "dedupe": { "replayKey": "{{headers.x-delivery}}" } },
                "webhook": { "path": "/hooks/tasks/4f9c2b", "url": null, "hasSecret": true },
                "lastRunStatus": "succeeded" })
        ),
        task(
            "release",
            "Draft the release notes",
            "Collect merged pull requests since the last tag.",
            json!({ "enabled": false, "schedule": { "type": "once", "runAt": from_now(3 * DAY) } })
        ),
    ])
}

fn deliveries() -> Value {
    let delivery = |id: &str, age: i64, outcome: &str, error: Value, missing: Value| {
        json!({ "id": id, "taskId": "deploys", "receivedAt": from_now(-age), "method": "POST",
            "contentType": "application/json", "bodyBytes": 212, "outcome": outcome,
            "signatureVerified": outcome != "rejected_signature", "missingFields": missing,
            "error": error, "query": "source=ci",
            "headers": { "content-type": "application/json", "x-delivery": id },
            "body": "{\n  \"action\": \"completed\",\n  \"sha\": \"9f1c3e7\",\n  \"branch\": \"main\"\n}",
            "bodyTruncated": false,
            "renderedPrompt": if outcome == "accepted" { json!("Look at the deploy of 9f1c3e7 and report errors.") } else { Value::Null } })
    };
    json!([
        delivery("d1", 4 * MINUTE, "accepted", Value::Null, json!([])),
        delivery("d2", 50 * MINUTE, "accepted", Value::Null, json!(["body.sha"])),
        delivery(
            "d3",
            2 * HOUR,
            "filtered",
            json!("body.action was \"requested\", not \"completed\"."),
            json!([])
        ),
        delivery(
            "d4",
            5 * HOUR,
            "rejected_signature",
            json!("The signature does not match."),
            json!([])
        ),
        delivery("d5", 26 * HOUR, "duplicate", Value::Null, json!([])),
    ])
}
