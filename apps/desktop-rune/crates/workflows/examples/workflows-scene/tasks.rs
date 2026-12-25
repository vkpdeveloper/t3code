//! A Plane workspace with two projects, one of them linked.

use std::sync::Mutex;

use serde_json::{Value, json};

use crate::{DAY, HOUR, from_now, pictures};

/// Every binding by its project once one is made, and the moves made.
static BOUND: Mutex<Option<Value>> = Mutex::new(None);
static MOVED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// Every edit to a task by its key, and what was said on them.
static EDITS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
static SAID: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn states() -> Value {
    json!([
        { "category": "open", "name": "Backlog", "color": "#a3a3a3" },
        { "category": "open", "name": "Todo", "color": "#3a3a3a" },
        { "category": "open", "name": "In Progress", "color": "#f59e0b" },
        { "category": "open", "name": "In Review" },
        { "category": "closed", "name": "Done", "color": "#16a34a", "closeReason": "completed" },
        { "category": "closed", "name": "Cancelled", "closeReason": "not_planned" },
    ])
}

fn task(number: u32, title: &str, state: &str, more: Value) -> Value {
    let moved = MOVED.lock().unwrap();
    let key = number.to_string();
    let state = moved.iter().rev().find(|(at, _)| *at == key).map_or(state, |(_, to)| to);
    let states = states();
    let state = states.as_array().unwrap().iter().find(|it| it["name"] == state).unwrap();
    let mut task = json!({ "tracker": "plane", "host": "plane.so", "scope": "web", "key": key,
        "displayKey": format!("WEB-{number}"), "title": title,
        "url": format!("https://app.plane.so/acme/browse/WEB-{number}"), "state": state,
        "createdAt": from_now(-9 * DAY), "updatedAt": from_now(-HOUR), "commentCount": 1,
        "projectId": "atlas", "projectTitle": "atlas", "labels": [], "assignees": [] });
    let more = more.as_object().unwrap().clone();
    task.as_object_mut().unwrap().extend(more);
    for (_, edit) in EDITS.lock().unwrap().iter().filter(|(at, _)| *at == key) {
        task.as_object_mut().unwrap().extend(edit.as_object().unwrap().clone());
    }
    task
}

const PEOPLE: [&str; 5] = ["Mara Lind", "Oskar Brandt", "Priya N", "Tom", "Uma"];

fn person(name: &str) -> Value {
    let login = name.to_lowercase();
    let picture = pictures::person(&login.replace(' ', "-").replace("uma", "nobody"));
    json!({ "login": login, "name": name, "avatarUrl": picture })
}

fn labels() -> Value {
    json!([{ "name": "search", "color": "#3b82f6" }, { "name": "keyboard", "color": "#a855f7" },
        { "name": "customer request from the summer survey", "color": "#ef4444" },
        { "name": "bug", "color": "#ef4444" }])
}

fn tasks() -> Vec<Value> {
    let people = |names: &[&str]| -> Value { names.iter().map(|name| person(name)).collect() };
    let mut all = vec![
        task(41, "Offline drafts survive a restart", "Backlog", json!({ "priority": "low" })),
        task(48, "Import a saved view from its link", "Backlog", json!({})),
        task(
            52,
            "Search keeps its place when a result is opened and closed again, and the arrow keys carry on from there instead of starting over at the top of the list",
            "Todo",
            json!({ "priority": "high", "startDate": "2026-12-28", "dueDate": "2027-01-06",
                "labels": [{ "name": "search", "color": "#3b82f6" }, { "name": "keyboard", "color": "#a855f7" }, { "name": "customer request from the summer survey", "color": "#ef4444" }],
                "assignees": people(&["Mara Lind", "Oskar Brandt", "Priya N", "Tom", "Uma"]) }),
        ),
        task(
            57,
            "Exports time out over 10,000 rows",
            "In Progress",
            json!({ "priority": "urgent", "dueDate": "2026-12-30",
                "labels": [{ "name": "bug", "color": "#ef4444" }], "assignees": people(&["Mara Lind"]) }),
        ),
        task(
            58,
            "Show the plan's limits before checkout",
            "In Progress",
            json!({ "priority": "medium", "startDate": "2026-12-21", "dueDate": "2026-12-29" }),
        ),
        task(60, "Dark theme for invoices", "In Review", json!({ "assignees": people(&["Tom"]) })),
        task(33, "Rename a workspace", "Done", json!({})),
        task(35, "Keep the sidebar's width between sessions", "Done", json!({})),
        task(29, "Second currency on receipts", "Cancelled", json!({})),
    ];
    all.extend(
        (100..290).map(|n| task(n, &format!("Follow-up {n} from the audit"), "Backlog", json!({}))),
    );
    all
}

pub fn answer(environment: &str, method: &str, payload: &Value) -> Option<Value> {
    Some(match method {
        "issueTrackers.list" => {
            let scopes = json!([{ "key": "web", "name": "Web app" }, { "key": "ops", "name": "Operations" }]);
            let account = |name: &str, account: Value| {
                json!({ "tracker": "plane", "displayName": "Plane", "host": "plane.so",
                    "connected": !account.is_null(), "account": account, "detail": null,
                    "workspace": name, "scopes": scopes })
            };
            let nobody = std::env::var("SCENE").is_ok_and(|scene| scene == "tasks-connect");
            let first = json!({ "atlas": { "tracker": "plane", "scope": "web" } });
            let bound = BOUND.lock().unwrap().get_or_insert(first).clone();
            let mine = environment == "fixtures" && !nobody;
            let who = if mine { json!("mara@acme.test") } else { Value::Null };
            let bindings = if mine { bound } else { json!({}) };
            json!({ "trackers": [account("acme", who)], "bindings": bindings })
        }
        "issueTrackers.bindProject" => {
            eprintln!("bind {payload}");
            let mut bound = BOUND.lock().unwrap();
            let bound = bound.as_mut().unwrap().as_object_mut().unwrap();
            let project = payload["projectId"].as_str().unwrap();
            match &payload["binding"] {
                Value::Null => drop(bound.remove(project)),
                binding => drop(bound.insert(project.into(), binding.clone())),
            }
            Value::Null
        }
        "issues.list" => {
            let mine = payload.get("involvement").is_some();
            let shown = |task: &Value| {
                task["state"]["category"] == payload["state"]
                    && task["scope"] == payload["from"]["scope"]
                    && (!mine || task["assignees"].to_string().contains("mara"))
            };
            let entries: Vec<_> = tasks().into_iter().filter(shown).collect();
            let more = if payload["state"] == "closed" {
                json!({ "plane.so web": "2" })
            } else {
                json!({})
            };
            json!({ "trackers": [], "entries": entries, "errors": [], "nextCursors": more })
        }
        "issues.candidates" => {
            let people: Vec<_> = PEOPLE.iter().map(|name| person(name)).collect();
            json!({ "labels": labels(), "assignees": people, "states": states() })
        }
        "issues.update" => {
            eprintln!("update {payload}");
            let mut edit = json!({});
            for field in ["title", "body"] {
                if payload[field].is_string() {
                    edit[field] = payload[field].clone();
                }
            }
            let named = |all: Value, by: &str, wanted: &Value| -> Value {
                let picked = |it: &Value| wanted.as_array().unwrap().contains(&it[by]);
                all.as_array().unwrap().iter().filter(|it| picked(it)).cloned().collect()
            };
            if payload["labels"].is_array() {
                edit["labels"] = named(labels(), "name", &payload["labels"]);
            }
            if payload["assignees"].is_array() {
                let people = PEOPLE.iter().map(|name| person(name)).collect();
                edit["assignees"] = named(people, "login", &payload["assignees"]);
            }
            EDITS.lock().unwrap().push((payload["key"].as_str()?.to_owned(), edit));
            Value::Null
        }
        "issues.comment" => {
            eprintln!("comment {payload}");
            let mut said = SAID.lock().unwrap();
            let id = format!("said-{}", said.len());
            said.push(json!({ "id": id, "author": person("Mara Lind"), "body": payload["body"],
                "createdAt": from_now(0), "viewerCanEdit": true }));
            Value::Null
        }
        "issues.setState" => {
            eprintln!("move {payload}");
            let text = |name: &str| payload[name].as_str().unwrap().to_owned();
            MOVED.lock().unwrap().push((text("key"), text("state")));
            Value::Null
        }
        "issues.detail" => {
            let mut task = tasks().into_iter().find(|task| task["key"] == payload["key"])?;
            let can = json!({ "create": true, "edit": true, "comment": true, "labels": true,
                "assignees": true, "setState": true });
            let mut comments = vec![json!({ "id": "c1", "author": person("Oskar Brandt"),
                "body": "Two customers hit this **today**.", "createdAt": from_now(-3 * HOUR) })];
            comments.extend(SAID.lock().unwrap().iter().cloned());
            let mut more = json!({
                "writable": true, "capabilities": can, "viewerPermissions": can,
                "states": states(), "author": person("Priya N"),
                "body": "Large exports stop after 60 seconds.\n\n- Stream the rows\n- Keep the header first\n\n```ts\nconst rows = stream(query)\n```",
                "comments": comments,
            });
            if task["body"].is_string() {
                more["body"] = task["body"].clone();
            }
            task.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            task
        }
        _ => return None,
    })
}
