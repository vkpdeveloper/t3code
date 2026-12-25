//! A stand-in for the thread's server. It answers for the threads itself and passes the rest on
//! to the throwaway server, where the files are.

use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::{Value, json};
use t3_core::session::Session;
use t3_rpc::Client;
use tungstenite::{Message, WebSocket};

use crate::threads;

pub type Error = Box<dyn std::error::Error + Send + Sync>;

pub struct Server {
    pub http_base: String,
    pub access_token: String,
    pub client: Client,
}

pub fn start() -> Result<Server, Error> {
    let session = Session::sign_in(&std::env::var("T3_URL")?, &std::env::var("T3_TOKEN")?)?;
    let real = session.connect(|_| {})?;
    let mut files = Vec::new();
    let mut names: Vec<_> =
        std::fs::read_dir(std::env::var("FILES")?)?.collect::<Result<_, _>>()?;
    names.sort_by_key(|entry| entry.file_name());
    for entry in names {
        files.push(upload(&session, &real, &entry.path())?);
    }
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("ws://{}/ws", listener.local_addr()?);
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let mut socket = tungstenite::accept(stream).expect("a WebSocket");
        let mut following = Value::Null;
        while let Ok(message) = socket.read() {
            let Message::Text(frame) = message else { continue };
            let request: Value = serde_json::from_str(&frame).expect("JSON");
            if request["_tag"] == "Request" {
                answer(&mut socket, &request, &files, &real, &mut following);
            }
        }
    });
    let client = Client::connect(&url, |_| {})?;
    Ok(Server { http_base: session.http_base, access_token: session.access_token, client })
}

fn ask(client: &Client, method: &str, payload: Value) -> Result<Value, Error> {
    let (tx, rx) = channel();
    client.call(method, payload, move |reply| drop(tx.send(reply)));
    rx.recv_timeout(Duration::from_secs(10))?.map_err(|error| format!("{method}: {error:?}").into())
}

fn upload(session: &Session, real: &Client, path: &Path) -> Result<Value, Error> {
    let bytes = std::fs::read(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mime = match path.extension().and_then(|it| it.to_str()).unwrap_or_default() {
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "csv" => "text/csv",
        "log" => "text/plain",
        _ => "application/octet-stream",
    };
    let kind = if mime.starts_with("image/") { "image" } else { "file" };
    let file = json!({ "type": kind, "name": name, "mimeType": mime, "sizeBytes": bytes.len() });
    let place = ask(real, "attachments.createUploadUrl", file.clone())?;
    let to = place["relativeUrl"].as_str().ok_or("no address")?;
    ureq::post(format!("{}{to}", session.http_base)).header("content-type", mime).send(&bytes)?;
    let mut file = file;
    file["id"] = place["attachmentId"].clone();
    Ok(file)
}

fn answer(
    socket: &mut WebSocket<TcpStream>,
    request: &Value,
    files: &[Value],
    real: &Client,
    following: &mut Value,
) {
    let (id, input) = (&request["id"], &request["payload"]);
    let mut send = |message: Value| drop(socket.send(Message::text(message.to_string())));
    let chunk = |value: Value| json!({ "_tag": "Chunk", "requestId": id, "values": [value] });
    let exit = |value: Value| json!({ "_tag": "Exit", "requestId": id, "exit": { "_tag": "Success", "value": value } });
    match request["tag"].as_str().unwrap_or_default() {
        "subscribeServerConfig" => send(chunk(json!({
            "version": 1, "type": "snapshot", "config": { "settings": {}, "keybindings": [],
                "providers": [{ "instanceId": "claudeAgent", "driver": "claudeAgent",
                    "skills": [{ "name": "code-review", "path": "", "enabled": true,
                        "displayName": "Code Review",
                        "shortDescription": "Reviews the current changes for bugs." }] }] },
        }))),
        "orchestration.subscribeShell" => send(chunk(threads::shell())),
        "orchestration.subscribeThread" => {
            *following = id.clone();
            let name = input["threadId"].as_str().unwrap_or_default();
            let snapshot = threads::thread(name, files);
            send(chunk(
                json!({ "kind": "snapshot", "snapshotSequence": 1, "projection": snapshot }),
            ));
        }
        "orchestration.dispatchCommand" => {
            eprintln!("Command: {input}");
            // Without an answer a message stays on its way.
            if std::env::var_os("SILENT").is_none() {
                send(exit(json!({ "sequence": 2 })));
            }
            if input["type"] == "checkpoint.rollback" {
                let mut snapshot = threads::thread("empty", files);
                snapshot["thread"]["id"] = input["threadId"].clone();
                let event =
                    json!({ "kind": "snapshot", "snapshotSequence": 3, "projection": snapshot });
                let id = following.clone();
                send(json!({ "_tag": "Chunk", "requestId": id, "values": [event] }));
            }
        }
        method @ "assets.createUrl" => match ask(real, method, input.clone()) {
            Ok(value) => send(exit(value)),
            Err(error) => {
                let failure =
                    json!([{ "_tag": "Fail", "error": { "message": error.to_string() } }]);
                let exit = json!({ "_tag": "Failure", "cause": failure });
                send(json!({ "_tag": "Exit", "requestId": id, "exit": exit }));
            }
        },
        method => eprintln!("Not answered: {method}"),
    }
}
