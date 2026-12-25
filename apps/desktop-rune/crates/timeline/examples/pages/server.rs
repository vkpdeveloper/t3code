//! A made-up server: the socket the app talks to, and the files of its pages. It writes down what
//! the pages report and prints it.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

use serde_json::{Value, json};
use t3_rpc::Client;
use t3_store::Timestamp;
use tungstenite::{Message, WebSocket};

const MINUTE: i64 = 60_000;

/// What the pages say about themselves, by what they checked.
static CHECKS: Mutex<BTreeMap<String, bool>> = Mutex::new(BTreeMap::new());
/// Requests no page should have been able to make.
static LEAKS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn check(name: &str, ok: bool) {
    let mut checks = CHECKS.lock().expect("the checks");
    let all = checks.get(name).copied().unwrap_or(true) && ok;
    if checks.insert(name.to_owned(), all) != Some(all) {
        println!("{}  {name}", if all { "ok  " } else { "FAIL" });
    }
}

/// Prints what was expected and never reported.
pub fn finish(expected: &[&str]) {
    for name in expected {
        if !CHECKS.lock().expect("the checks").contains_key(*name) {
            println!("MISSING  {name}");
        }
    }
    let leaks = LEAKS.lock().expect("the leaks");
    println!(
        "{}  nothing else reached a server {leaks:?}",
        if leaks.is_empty() { "ok  " } else { "FAIL" }
    );
}

pub fn start() -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!("ws://{}/ws?wsTicket=t", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("the client");
        let _ = talk(tungstenite::accept(stream).expect("a socket"));
    });
    Client::connect(&url, |_| {}).expect("a connection")
}

/// Serves the pages, and a second port that only has secrets.
pub fn files() -> String {
    let own = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let other = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = |listener: &TcpListener| listener.local_addr().expect("its address").port();
    let (own_port, other_port) = (port(&own), port(&other));
    std::thread::spawn(move || {
        for stream in other.incoming().flatten() {
            serve(stream, |path| {
                LEAKS.lock().expect("the leaks").push(format!("other port {path}"));
                None
            });
        }
    });
    std::thread::spawn(move || {
        for stream in own.incoming().flatten() {
            std::thread::spawn(move || {
                serve(stream, |path| file(path, own_port, other_port));
            });
        }
    });
    format!("http://127.0.0.1:{own_port}")
}

fn file(path: &str, own: u16, other: u16) -> Option<String> {
    let Some(asset) = path.strip_prefix("/api/assets/") else {
        if path != "/favicon.ico" {
            LEAKS.lock().expect("the leaks").push(path.to_owned());
        }
        return None;
    };
    if let Some(report) = asset.strip_prefix("check?") {
        let (result, name) = report.split_once('=')?;
        check(&spaced(name), result == "ok");
        return Some(String::new());
    }
    let (name, _) = asset.split_once('?').unwrap_or((asset, ""));
    let (page, document) = name.split_once('/')?;
    match page {
        "chart" => Some(include_str!("chart.html").replace("OTHER", &other.to_string())),
        "map" => {
            let map = include_str!("map.html").replace("OWN", &own.to_string());
            Some(format!("<!doctype html>{}{map}", bootstrap(document)))
        }
        _ => None,
    }
}

/// The script the server puts before a tool app's own, taken from the code that does it.
fn bootstrap(document: &str) -> String {
    const SOURCE: &str = include_str!("../../../../../../packages/shared/src/mcpApp.ts");
    let start = SOURCE.find("<script>(function(){\nvar host").expect("the script");
    let end = SOURCE[start..].find("</script>`;").expect("its end") + start;
    let script = &SOURCE[start..end];
    let proof = script.find("proof:${").expect("the proof");
    let after = script[proof..].find("},\"*\"").expect("what follows") + proof;
    let kind = "${JSON.stringify(MCP_APP_DOCUMENT_MESSAGE)}";
    let head = script[..proof].replace(kind, "\"t3-mcp-app-document\"");
    format!("{head}proof:\"proof-{document}\"{}</script>", &script[after..])
}

fn spaced(name: &str) -> String {
    name.split(['&', ' '])
        .next()
        .unwrap_or_default()
        .replace("%20", " ")
        .replace("%3A", ":")
        .replace("%2C", ",")
}

fn serve(mut stream: TcpStream, answer: impl FnOnce(&str) -> Option<String>) {
    let mut request = [0; 8192];
    let read = stream.read(&mut request).unwrap_or_default();
    let head = String::from_utf8_lossy(&request[..read]).into_owned();
    let Some(path) = head.split(' ').nth(1) else { return };
    let (status, body) = match answer(path) {
        Some(body) => ("200 OK", body),
        None => ("404 Not Found", String::new()),
    };
    let reply = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
         content-security-policy: sandbox allow-scripts allow-forms\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
}

fn talk(mut socket: WebSocket<TcpStream>) -> Result<(), tungstenite::Error> {
    loop {
        let Message::Text(text) = socket.read()? else { continue };
        let request: Value = serde_json::from_str(&text).unwrap_or_default();
        if request["_tag"] == "Ping" {
            socket.send(Message::text(r#"{"_tag":"Pong"}"#))?;
        }
        if request["_tag"] != "Request" {
            continue;
        }
        let (id, method) = (&request["id"], request["tag"].as_str().unwrap_or_default());
        let follows = method.to_lowercase().contains("subscribe");
        let reply = match answer(method, &request["payload"]) {
            Some(values) if follows => {
                json!({ "_tag": "Chunk", "requestId": id, "values": values })
            }
            Some(value) => json!({ "_tag": "Exit", "requestId": id,
                "exit": { "_tag": "Success", "value": value } }),
            None if follows => continue,
            None => json!({ "_tag": "Exit", "requestId": id,
                "exit": { "_tag": "Failure", "cause": [{ "_tag": "Fail",
                    "error": { "message": format!("This scene has no {method}.") } }] } }),
        };
        socket.send(Message::text(reply.to_string()))?;
    }
}

fn answer(method: &str, payload: &Value) -> Option<Value> {
    let now = Timestamp::now();
    let said = |words: &str| json!({ "content": [{ "type": "text", "text": words }] });
    Some(match method {
        "orchestration.subscribeShell" => json!([{
            "kind": "thread.updated", "location": "active", "sequence": 2, "thread": shell(now),
        }]),
        "orchestration.subscribeThread" => json!([{
            "kind": "snapshot", "snapshotSequence": 1, "projection": projection(now),
        }]),
        "assets.createUrl" => {
            let resource = &payload["resource"];
            let page = resource["attachmentId"].as_str()?.split('-').next()?;
            let document = resource["mcpAppDocumentId"].as_str();
            let mut reply = json!({
                "relativeUrl": format!("/api/assets/{page}/{}", document.unwrap_or("page")),
                "expiresAt": now.plus(60 * MINUTE).0,
            });
            // An older server says nothing about the document.
            if let Some(document) = document.filter(|_| resource["attachmentId"] != "map-old") {
                reply["mcpAppDocumentProof"] = format!("proof-{document}").into();
            }
            reply
        }
        "mcpApps.toolInfo" => json!({
            "callable": true, "readOnly": payload["name"] != "save_place", "title": "Save a place",
            "tool": { "name": payload["name"], "inputSchema": { "type": "object" } },
        }),
        "mcpApps.callTool" => match payload["name"].as_str()? {
            "check" => {
                let about = &payload["arguments"];
                check(about["name"].as_str()?, about["ok"] == true);
                said("written down")
            }
            "find" => said("Kaffa, Fuglen and Tim Wendelboe"),
            name => {
                println!("the app ran {name} with {}", payload["arguments"]);
                said("saved")
            }
        },
        "mcpApps.readResource" => {
            json!({ "contents": [{ "uri": payload["uri"], "text": "body {}" }] })
        }
        "mcpApps.updateModelContext" => json!({}),
        "orchestration.dispatchCommand" => {
            println!("the app sent {}", payload);
            json!({ "sequence": 3 })
        }
        _ => return None,
    })
}

fn shell(now: Timestamp) -> Value {
    json!({
        "id": "pages", "projectId": "atlas", "title": "Cafes in Oslo", "createdBy": "user",
        "creationSource": "web", "status": "completed", "latestRunId": "run-1",
        "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
        "runtimeMode": "full-access", "interactionMode": "default",
        "createdAt": now.plus(-60 * MINUTE), "updatedAt": now, "latestRunCompletedAt": now,
    })
}

fn projection(now: Timestamp) -> Value {
    let html = |id: &str, title: &str| {
        (
            id.to_owned(),
            json!({
                "type": "dynamic_tool", "toolName": "mcp__t3-code__html_render", "input": {},
                "output": { "htmlRender": { "attachmentId": id, "title": title, "height": 300 } },
            }),
        )
    };
    let map = |id: &str| {
        (
            id.to_owned(),
            json!({
                "type": "dynamic_tool", "toolName": "mcp__maps__show_map", "input": { "city": "Oslo" },
                "output": {
                    "content": [{ "type": "text", "text": "3 cafes" }],
                    "result": { "content": [{ "type": "text", "text": "3 cafes" }] },
                    "t3McpApp": { "attachmentId": id, "server": "Maps", "tool": "show_map",
                        "resourceUri": "ui://maps/show", "prefersBorder": true },
                },
            }),
        )
    };
    let words = |id: &str, kind: &str, text: &str| {
        (
            id.to_owned(),
            json!({ "type": kind, "messageId": id, "text": text, "streaming": false,
            "inputIntent": "turn_start", "createdBy": "user", "creationSource": "web", "attachments": [] }),
        )
    };
    let mut items = vec![
        words("asked", "user_message", "How busy were the cafes this week, and where are they?"),
        words("lead", "assistant_message", "Here is the week, and a map of the three cafes."),
        html("chart-1", "Visits this week"),
        map("map-1"),
        words(
            "close",
            "assistant_message",
            "Friday was the busiest day. Drag the map to look around.",
        ),
    ];
    let count = crate::show();
    if count == "many" {
        items.extend((2..12).map(|at| html(&format!("chart-{at}"), &format!("Week {at}"))));
    }
    if count == "old" {
        items.push(map("map-old"));
    }
    let items: Vec<Value> = items
        .into_iter()
        .enumerate()
        .map(|(ordinal, (id, mut item))| {
            let more = json!({
                "id": id, "threadId": "pages", "ordinal": ordinal, "runId": "run-1",
                "status": "completed", "startedAt": now.plus(-5 * MINUTE),
                "completedAt": now.plus(-4 * MINUTE), "updatedAt": now.plus(-4 * MINUTE),
            });
            if let (Some(item), Value::Object(more)) = (item.as_object_mut(), more) {
                item.extend(more);
            }
            item
        })
        .collect();
    let row =
        |item: &Value| json!({ "item": item, "visibility": "local", "sourceThreadId": "pages" });
    json!({
        "thread": shell(now), "updatedAt": now, "turnItems": items, "messages": [],
        "visibleTurnItems": items.iter().map(row).collect::<Vec<_>>(), "subagents": [], "plans": [],
        "runs": [{
            "id": "run-1", "threadId": "pages", "ordinal": 1, "status": "completed",
            "providerInstanceId": "claudeAgent",
            "modelSelection": { "instanceId": "claudeAgent", "model": "claude-sonnet-4-5" },
            "requestedAt": now.plus(-6 * MINUTE), "startedAt": now.plus(-5 * MINUTE),
            "completedAt": now.plus(-MINUTE),
        }],
    })
}
