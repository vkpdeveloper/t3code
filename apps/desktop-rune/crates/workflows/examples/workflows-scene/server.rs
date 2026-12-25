//! Speaks the server's side of the RPC protocol on a loopback socket.

use std::net::{TcpListener, TcpStream};

use serde_json::{Value, json};
use t3_rpc::Client;
use tungstenite::{Message, WebSocket};

pub fn start(environment: &'static str) -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!("ws://{}/ws?wsTicket=t", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("the client");
        let _ = serve(environment, tungstenite::accept(stream).expect("a socket"));
    });
    Client::connect(&url, |_| {}).expect("a connection")
}

fn serve(environment: &str, mut socket: WebSocket<TcpStream>) -> Result<(), tungstenite::Error> {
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
        if matches!(method, "scheduledTasks.setEnabled" | "scheduledTasks.runNow") {
            eprintln!("{environment} {method} {}", request["payload"]);
            if std::env::var_os("PENDING").is_some() {
                continue;
            }
        }
        let follows = method.to_lowercase().contains("subscribe");
        let reply = match crate::answer(environment, method, &request["payload"]) {
            Some(value) if follows => {
                json!({ "_tag": "Chunk", "requestId": id, "values": [value] })
            }
            Some(value) => json!({ "_tag": "Exit", "requestId": id,
                "exit": { "_tag": "Success", "value": value } }),
            None if follows => continue,
            None => {
                json!({ "_tag": "Exit", "requestId": id, "exit": { "_tag": "Failure", "cause": [
                { "_tag": "Fail", "error": { "message": format!("This scene has no {method}.") } }] } })
            }
        };
        socket.send(Message::text(reply.to_string()))?;
    }
}
