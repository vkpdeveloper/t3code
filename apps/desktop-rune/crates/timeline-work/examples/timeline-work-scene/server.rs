//! The calls a thread's work items make, answered on a loopback port.

use std::net::{TcpListener, TcpStream};
use std::time::Duration;

use serde_json::{Value, json};
use tungstenite::{Message, WebSocket};

const NOW: &str = "2026-12-25T09:41:05.215Z";
const DONE: &str = "2026-12-25T09:41:17.615Z";
const ROOT: &str = "/home/dev/.worktrees/atlas/search";

pub fn start(show: String) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let url = format!("ws://{}/ws", listener.local_addr().expect("an address"));
    std::thread::spawn(move || {
        let stream = listener.accept().expect("the app connects").0;
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        while let Ok(message) = socket.read() {
            let Message::Text(frame) = message else { continue };
            let request: Value = serde_json::from_str(&frame).expect("JSON");
            if request["_tag"] == "Request" {
                answer(&mut socket, &request, &show);
            }
        }
    });
    url
}

fn answer(socket: &mut WebSocket<TcpStream>, request: &Value, show: &str) {
    let (id, input) = (&request["id"], &request["payload"]);
    let mut send = |message: Value| {
        let _ = socket.send(Message::text(message.to_string()));
    };
    let chunk = |value: Value| json!({ "_tag": "Chunk", "requestId": id, "values": [value] });
    match request["tag"].as_str().unwrap_or_default() {
        "subscribeServerConfig" => send(chunk(json!({
            "version": 1, "type": "snapshot",
            "config": {
                "settings": {}, "keybindings": [],
                "environment": { "capabilities": { "commandOutputStreaming": true } },
            },
        }))),
        "orchestration.subscribeThread" => {
            let mut items: Vec<_> = items().into_iter().filter(|it| wanted(it, show)).collect();
            // As the server does: an edit's text only comes when asked for.
            for item in items.iter_mut().filter(|item| item["status"] != "failed") {
                item.as_object_mut().expect("an object").remove("diffStr");
            }
            let rows: Vec<_> = items
                .into_iter()
                .map(
                    |item| json!({ "visibility": "local", "sourceThreadId": "long", "item": item }),
                )
                .collect();
            send(chunk(json!({ "kind": "snapshot", "snapshotSequence": 2, "projection": {
                "thread": { "id": "long", "projectId": "atlas", "title": "Work",
                    "createdAt": NOW, "updatedAt": NOW },
                "runs": [], "messages": [], "turnItems": [], "visibleTurnItems": rows,
                "updatedAt": NOW } })));
        }
        "orchestration.getTurnItem" => {
            let item = items().into_iter().find(|it| it["id"] == input["itemId"]).unwrap();
            let exit = json!({ "_tag": "Success", "value": { "item": item } });
            send(json!({ "_tag": "Exit", "requestId": id, "exit": exit }));
        }
        "orchestration.subscribeCommandOutput" if input["itemId"] == "held" => send(chunk(json!({
            "kind": "replace", "text": log(0..900), "truncated": true, "running": false,
            "savedOutputPath": "/home/dev/.logs/build.log",
        }))),
        "orchestration.subscribeCommandOutput" => {
            let frame = |kind: &str, text: String| json!({ "kind": kind, "text": text, "truncated": false, "running": true });
            send(chunk(frame("replace", log(0..4))));
            for at in 4..14 {
                std::thread::sleep(Duration::from_millis(80));
                send(chunk(frame("append", log(at..at + 1))));
            }
        }
        _ => {}
    }
}

/// The live group is a run at work: a thought, some finished steps and a running command.
fn wanted(item: &Value, show: &str) -> bool {
    let id = item["id"].as_str().unwrap_or_default();
    match show {
        "live" => ["thought", "read", "search", "edit", "running"].contains(&id),
        "group" => id != "running" && id != "thinking",
        _ => true,
    }
}

fn log(lines: std::ops::Range<usize>) -> String {
    let line = |at: usize| match at % 6 {
        0 => format!(
            "\u{1b}[32m✓\u{1b}[0m src/search/index.test.ts \u{1b}[2m({at} tests)\u{1b}[0m\n"
        ),
        3 => {
            format!("\u{1b}[33mwarn\u{1b}[0m  chunk {at} is \u{1b}[1mlarger than 500 kB\u{1b}[0m\n")
        }
        5 => format!(
            "\u{1b}[31m✗\u{1b}[0m src/search/watch.test.ts \u{1b}[36m> closes on exit\u{1b}[0m\n"
        ),
        _ => format!("  indexed {} files in packages/client-runtime/src/state\n", at * 131),
    };
    lines.map(line).collect()
}

fn item(id: &str, kind: &str, status: &str, more: Value) -> Value {
    let mut item = json!({
        "id": id, "threadId": "long", "runId": "run", "type": kind, "status": status,
        "startedAt": NOW, "updatedAt": DONE,
        "completedAt": if status == "running" { Value::Null } else { DONE.into() },
    });
    let fields = more.as_object().expect("an object").clone();
    item.as_object_mut().expect("an object").extend(fields);
    item
}

fn items() -> Vec<Value> {
    let long_diff: String =
        (0..400).map(|at| format!("+  export const step{at} = {at};\n")).collect();
    let mut items = vec![
        item(
            "thought",
            "reasoning",
            "completed",
            json!({ "streaming": false,
            "text": "**Checking the index**\n\nThe index is rebuilt on every query, so the cost is in `readdir`. Caching it by workspace root should be enough, as long as the watcher clears it." }),
        ),
        item(
            "command",
            "command_execution",
            "completed",
            json!({
            "input": "bun test src/search --coverage", "output": log(0..14), "exitCode": 0 }),
        ),
        item(
            "failed",
            "command_execution",
            "failed",
            json!({
            "input": "bun run typecheck && bun run lint --max-warnings 0 \\\n  --ext .ts,.tsx \\\n  --cache \\\n  src/search \\\n  src/files \\\n  src/index",
            "output": "src/search/watch.ts(14,7): \u{1b}[31merror\u{1b}[0m TS2322: Type 'string' is not assignable to type 'number'.\n",
            "exitCode": 2 }),
        ),
        item(
            "held",
            "command_execution",
            "completed",
            json!({
            "input": "bun run build", "outputOmitted": true, "exitCode": 0 }),
        ),
        item(
            "quiet",
            "command_execution",
            "completed",
            json!({
            "input": "mkdir -p src/search/cache", "output": "", "exitCode": 0 }),
        ),
        item(
            "read",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "Read",
            "input": { "file_path": format!("{ROOT}/src/search/index.ts"), "offset": 11, "limit": 4 },
            "output": "    11\tconst cache = new Map<string, Index>();\n    12\t\n    13\texport function search(query: string) {\n    14\t  return load().find(query.trim());" }),
        ),
        item(
            "search",
            "file_search",
            "completed",
            json!({ "pattern": "readdir|walk", "results": [
            { "fileName": format!("{ROOT}/src/search/index.ts"), "line": 41, "preview": "  for (const entry of await readdir(root)) {" },
            { "fileName": format!("{ROOT}/src/search/index.ts"), "line": 58, "preview": "    await walk(join(root, entry.name));" },
            { "fileName": format!("{ROOT}/src/files/list.ts"), "line": 7, "preview": "import { readdir } from \"node:fs/promises\";" },
        ] }),
        ),
        item(
            "edit",
            "file_change",
            "completed",
            json!({
            "fileName": format!("{ROOT}/src/search/index.ts"), "additions": 4, "deletions": 2,
            "diffStr": "@@ -10,6 +10,8 @@\n import { readdir } from \"node:fs/promises\";\n \n-const index = await build(root);\n-export const search = (query: string) => index.find(query);\n+const indexes = new Map<string, Promise<Index>>();\n+\n+export const search = async (query: string) =>\n+  (await load(root)).find(query);\n \n export type Index = ReturnType<typeof build>;\n" }),
        ),
        item(
            "written",
            "file_change",
            "completed",
            json!({
            "fileName": format!("{ROOT}/src/search/steps.ts"), "additions": 400, "deletions": 0,
            "operation": "create",
            "diffStr": format!("--- /dev/null\n+++ b/src/search/steps.ts\n@@ -0,0 +1,400 @@\n{long_diff}") }),
        ),
        item(
            "refused",
            "file_change",
            "failed",
            json!({
            "fileName": format!("{ROOT}/src/search/watch.ts"), "operation": "update",
            "diffStr": "String to replace not found in file." }),
        ),
        item(
            "web",
            "web_search",
            "completed",
            json!({ "patterns": ["node fs watch recursive linux"], "results": [
            { "title": "File system | Node.js Documentation", "url": "https://nodejs.org/api/fs.html", "snippet": "Watch for changes on filename, where filename is either a file or a directory." },
            { "title": "fs.watch recursive on Linux", "url": "https://github.com/nodejs/node/pull/45098" },
        ] }),
        ),
        item(
            "fetch",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "WebFetch",
            "input": { "url": "https://nodejs.org/api/fs.html", "prompt": "Is recursive watching supported on Linux?" },
            "output": "Recursive watching works on Linux since Node 20." }),
        ),
        item(
            "mcp",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "mcp__tracker__read_issue",
            "title": "Read issue", "input": { "number": 184, "include": ["comments"] },
            "output": { "title": "Search is slow on large workspaces", "state": "open", "labels": ["performance"] } }),
        ),
        item(
            "browser",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "mcp__t3-code__preview_navigate",
            "input": { "url": "http://localhost:5173/search" }, "output": { "ok": true } }),
        ),
        item(
            "device",
            "dynamic_tool",
            "failed",
            json!({ "toolName": "mcp__t3-code__device_open",
            "input": { "deviceId": "Pixel 9" }, "output": "No device called Pixel 9 is running." }),
        ),
        item(
            "unknown",
            "dynamic_tool",
            "completed",
            json!({ "toolName": "rebalance_shards",
            "input": { "shards": 4 }, "output": "ok" }),
        ),
        item(
            "running",
            "command_execution",
            "running",
            json!({ "input": "bun run bench search --memory" }),
        ),
        item(
            "thinking",
            "reasoning",
            "running",
            json!({ "streaming": true,
            "text": "The benchmark is still warming up, so I will wait for the second pass." }),
        ),
    ];
    for (at, item) in items.iter_mut().enumerate() {
        item["ordinal"] = at.into();
    }
    items
}
