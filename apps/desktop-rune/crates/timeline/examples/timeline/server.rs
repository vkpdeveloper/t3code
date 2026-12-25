//! Sends one thread of 5000 items on a loopback port, then streams the reply it is writing.

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

const NOW: &str = "2026-12-25T09:41:05.215Z";
const ITEMS: usize = 5000;
const PAGE: usize = 200;

pub const WORDS: [&str; 12] = [
    " reading",
    " the index",
    " once, then",
    " `src/search/walk.ts`",
    " again.",
    " It holds",
    " **90,000 files**",
    " in memory,",
    " which is",
    " what we",
    " expected.\n\n",
    "Next,",
];

const ANSWER: &str = "Folders that Git ignores are now skipped **before** they are read, so the \
first search no longer waits for `node_modules`.\n\n- The walker keeps a set of ignored paths.\n\
- The index is written once per workspace.\n\nThe largest workspace went from 6.4 s to 11 ms.";

pub fn start(thread: &str) -> String {
    let thread = thread.to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        while let Ok(message) = socket.read() {
            let Message::Text(frame) = message else { continue };
            let request: Value = serde_json::from_str(&frame).expect("JSON");
            if request["payload"]["threadId"] == *thread {
                follow(&mut socket, &request, &thread);
                return;
            }
        }
    });
    url
}

/// Sends older pages over HTTP, a moment late, as a real server would.
pub fn start_history(thread: &str) -> String {
    let thread = thread.to_owned();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("http://{}", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let (rows, _) = items(&thread);
        for stream in listener.incoming() {
            let mut stream = stream.expect("the app connects");
            let lines = BufReader::new(stream.try_clone().expect("a socket")).lines();
            let head: Vec<_> =
                lines.map_while(Result::ok).take_while(|line| !line.is_empty()).collect();
            let cursor = head[0].split_once("cursor=").expect("a cursor").1;
            let digits: String = cursor.chars().take_while(char::is_ascii_digit).collect();
            let end: usize = digits.parse().expect("a number");
            let start = end.saturating_sub(PAGE);
            std::thread::sleep(Duration::from_millis(300));
            let body = json!({
                "items": rows[start..end], "messages": [],
                "hasMoreHistory": start > 0, "nextCursor": start.to_string(),
            })
            .to_string();
            let length = body.len();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
            );
        }
    });
    url
}

fn follow(socket: &mut WebSocket<TcpStream>, request: &Value, thread: &str) {
    let mut send = |value: Value| {
        let chunk = json!({ "_tag": "Chunk", "requestId": request["id"], "values": [value] });
        socket.send(Message::text(chunk.to_string())).is_ok()
    };
    let (rows, runs) = if thread == "empty" { (Vec::new(), Vec::new()) } else { items(thread) };
    let writes = !rows.is_empty();
    let older = std::env::var("OLDER").is_ok();
    let start = if older { rows.len() - PAGE } else { 0 };
    let rows = &rows[start..];
    send(json!({ "kind": "snapshot", "snapshotSequence": 2, "hasMoreHistory": older,
        "historyCursor": start.to_string(), "projection": {
        "thread": { "id": thread, "projectId": "atlas", "title": "Work",
            "createdAt": NOW, "updatedAt": NOW },
        "runs": runs, "messages": [], "turnItems": [], "visibleTurnItems": rows,
        "updatedAt": NOW } }));
    let grows = std::env::var("GROW").is_ok();
    let mut offset = 0;
    for at in 0.. {
        std::thread::sleep(Duration::from_millis(16));
        if grows {
            if at % 60 == 0 && !send(new_command(thread, 3 + at)) {
                return;
            }
            continue;
        }
        let word = WORDS[at % WORDS.len()];
        let delta = json!({
            "kind": "text-delta", "sequence": 3 + at, "target": "turn-item", "id": "writing",
            "offset": offset, "chunk": word, "occurredAt": NOW,
        });
        offset += word.len();
        if writes && !send(delta) {
            return;
        }
    }
}

fn new_command(thread: &str, sequence: usize) -> Value {
    let id = format!("new-{sequence}");
    json!({ "kind": "event", "sequence": sequence, "event": {
        "id": id, "threadId": thread, "type": "turn-item.updated", "occurredAt": NOW,
        "payload": {
            "id": id, "threadId": thread, "runId": format!("run-{}", ITEMS / 10 - 1),
            "ordinal": ITEMS + sequence, "type": "assistant_message", "status": "completed",
            "startedAt": NOW, "completedAt": NOW, "updatedAt": NOW,
            "messageId": id, "phase": "commentary", "streaming": false,
            "text": format!("Update {sequence}: the index is ready."),
        } } })
}

/// Turns of ten items, `CHAT=1` for only messages, so that nothing folds away.
fn items(thread: &str) -> (Vec<Value>, Vec<Value>) {
    let chat = std::env::var("CHAT").is_ok();
    let (mut rows, mut runs) = (Vec::new(), Vec::new());
    let mut push = |id: String, run: &str, kind: &str, more: Value| {
        let mut item = json!({
            "id": id, "threadId": thread, "runId": run, "ordinal": rows.len(), "type": kind,
            "status": "completed", "startedAt": NOW, "completedAt": NOW, "updatedAt": NOW,
        });
        let fields = item.as_object_mut().expect("an object");
        fields.extend(more.as_object().expect("an object").clone());
        rows.push(json!({ "visibility": "local", "sourceThreadId": thread, "item": item }));
    };
    let per_turn = if chat { 2 } else { 10 };
    let turns = ITEMS / per_turn;
    for turn in 0..turns {
        let run = format!("run-{turn}");
        let last = turn + 1 == turns;
        push(
            format!("asked-{turn}"),
            &run,
            "user_message",
            json!({
                "messageId": format!("asked-{turn}"), "createdBy": "user", "creationSource": "web",
                "inputIntent": "turn_start",
                "text": format!("Question {turn}: why does the first search take so long?"),
            }),
        );
        for step in 0..per_turn - 2 {
            push(
                format!("step-{turn}-{step}"),
                &run,
                "command_execution",
                json!({
                    "input": format!("rg -n \"walk\" src/{step}"), "output": "src/walk.ts:14\n",
                    "exitCode": 0,
                }),
            );
        }
        push(
            if last { "writing".into() } else { format!("said-{turn}") },
            &run,
            "assistant_message",
            json!({
                "messageId": format!("said-{turn}"), "phase": "final_answer", "streaming": last,
                "status": if last { "running" } else { "completed" },
                "text": if last { "" } else { ANSWER },
            }),
        );
        runs.push(json!({
            "id": run, "threadId": thread, "ordinal": turn, "providerInstanceId": "claudeAgent",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
            "userMessageId": format!("asked-{turn}"),
            "status": if last { "running" } else { "completed" },
            "requestedAt": NOW, "startedAt": NOW, "completedAt": (!last).then_some(NOW),
        }));
    }
    (rows, runs)
}
