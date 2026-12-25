//! Sets a worktree up on a loopback port, step by step, and stops when it is told to.
//! `SETUP=failed` ends in trouble, and `SETUP=behind` lets the agent start before the script ends.

use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use t3_store::Timestamp;
use tungstenite::{Message, WebSocket};

const LINES: [&str; 7] = [
    "$ pnpm install --frozen-lockfile",
    "Lockfile is up to date, resolution step is skipped",
    "Progress: resolved 1, reused 0, downloaded 0, added 0",
    "Packages: +1482",
    "Progress: resolved 1482, reused 1461, downloaded 0, added 812",
    "Progress: resolved 1482, reused 1482, downloaded 0, added 1482, done",
    "Done in 6.4s using pnpm v10.12.1",
];

pub fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        stream.set_read_timeout(Some(Duration::from_millis(100))).expect("a timeout");
        serve(&mut tungstenite::accept(stream).expect("a WebSocket"));
    });
    url
}

fn serve(socket: &mut WebSocket<TcpStream>) {
    let began = Timestamp::now();
    let (mut follower, mut reader, mut cancelled) = (None, None, false);
    let mut sequence = 0;
    loop {
        if let Ok(Message::Text(frame)) = socket.read() {
            let request: Value = serde_json::from_str(&frame).expect("JSON");
            match request["tag"].as_str() {
                Some("subscribeWorktreeSetup") => follower = Some(request["id"].clone()),
                Some("orchestration.subscribeThread") => {
                    let id = request["payload"]["threadId"].clone();
                    let status = if how() == "behind" { "running" } else { "preparing" };
                    send(socket, &request["id"], thread(began, &id, status));
                    reader = Some((request["id"].clone(), id));
                }
                Some("worktreeSetup.cancel") => {
                    cancelled = true;
                    let exit = json!({ "_tag": "Success", "value": { "cancelled": true } });
                    let exit = json!({ "_tag": "Exit", "requestId": request["id"], "exit": exit });
                    let _ = socket.send(Message::text(exit.to_string()));
                }
                _ => {}
            }
        }
        let Some(follower) = &follower else { continue };
        sequence += 1;
        let snapshot = snapshot(began, sequence, cancelled);
        let phase = snapshot["phase"].as_str().expect("a phase").to_owned();
        send(socket, follower, snapshot);
        if phase != "running" {
            if let Some((request, id)) = &reader {
                send(socket, request, thread(began, id, &phase));
            }
            break;
        }
    }
    while socket.read().is_ok() || socket.can_read() {}
}

fn send(socket: &mut WebSocket<TcpStream>, id: &Value, value: Value) {
    let chunk = json!({ "_tag": "Chunk", "requestId": id, "values": [value] });
    let _ = socket.send(Message::text(chunk.to_string()));
}

fn how() -> String {
    std::env::var("SETUP").unwrap_or_default()
}

fn thread(began: Timestamp, id: &Value, status: &str) -> Value {
    let started = (status == "running").then_some(began);
    let is_over = matches!(status, "failed" | "cancelled");
    let asked = json!({
        "id": "asked", "threadId": id, "runId": "run-1", "ordinal": 0, "type": "user_message",
        "status": "completed", "startedAt": began, "completedAt": began, "updatedAt": began,
        "messageId": "asked", "createdBy": "user", "creationSource": "web",
        "inputIntent": "turn_start", "text": "Make the first search fast, in a worktree of its own.",
    });
    json!({ "kind": "snapshot", "snapshotSequence": if is_over { 3 } else { 2 }, "hasMoreHistory": false, "projection": {
        "thread": { "id": id, "projectId": "atlas", "title": "Work",
            "createdAt": began, "updatedAt": began },
        "runs": [{ "id": "run-1", "threadId": id, "ordinal": 0, "userMessageId": "asked",
            "status": status, "requestedAt": began, "startedAt": started,
            "completedAt": is_over.then(Timestamp::now) }],
        "messages": [], "turnItems": [],
        "visibleTurnItems": [{ "visibility": "local", "sourceThreadId": id, "item": asked }],
        "updatedAt": began } })
}

fn snapshot(began: Timestamp, sequence: usize, cancelled: bool) -> Value {
    let now = Timestamp::now();
    let spent = now.0 - began.0;
    let at = |ms: i64| began.plus(ms);
    let fails = how() == "failed" && spent > 3500;
    let step = |id: &str, from: i64, to: i64, more: Value| {
        let status = match spent {
            spent if spent < from => "pending",
            spent if spent < to => "running",
            _ => "done",
        };
        let mut step = json!({ "id": id, "status": status, "tail": [],
            "startedAt": (spent >= from).then(|| at(from)),
            "endedAt": (spent >= to).then(|| at(to)) });
        let more = more.as_object().expect("an object").clone();
        step.as_object_mut().expect("an object").extend(more);
        step
    };
    let said = usize::try_from((spent - 1500) / 400).unwrap_or(0).min(LINES.len());
    let mut script = json!({ "tail": LINES[said.saturating_sub(4)..said] });
    if fails {
        script = json!({ "status": "failed", "detail": "exit 1", "endedAt": at(3500), "tail": [
            "Lockfile is up to date, resolution step is skipped",
            "ERR_PNPM_NO_MATCHING_VERSION  No matching version found for rune-kit@^9.0.0",
            "This error happened while installing a direct dependency of /work/atlas",
            "The latest release of rune-kit is \"0.0.1\"." ] });
    }
    let behind = how() == "behind";
    let phase = if cancelled {
        "cancelled"
    } else if fails {
        "failed"
    } else {
        "running"
    };
    json!({
        "threadId": "empty", "attemptId": "a", "sequence": sequence, "phase": phase,
        "startedAt": began, "endedAt": (phase != "running").then_some(now),
        "branch": "t3/fast-first-search", "baseRef": "origin/main",
        "worktreePath": "/home/studio/.t3/worktrees/atlas/fast-first-search",
        "setupScript": { "name": "Install packages", "command": "pnpm install --frozen-lockfile",
            "terminalId": "setup" },
        "error": fails.then_some("The setup script ended with exit code 1."),
        "stages": [
            step("check-project", -300, 0, json!({})),
            step("fetch", 0, 600, json!({ "detail": "origin/main at 39b63c2" })),
            step("checkout", 600, 1500, json!({ "percent": ((spent - 600) / 9).clamp(0, 100) })),
            step("submodules", 1500, 1500, json!({ "status": if spent < 1500 { "pending" } else { "skipped" },
                "detail": (spent >= 1500).then_some("none"), "startedAt": null, "endedAt": null })),
            step("setup-script", 1500, 60_000, script),
            step("agent", if behind { 0 } else { 60_000 }, if behind { 0 } else { 61_000 }, json!({})),
        ],
    })
}
