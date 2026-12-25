//! Speaks the server's side of the RPC protocol on a loopback socket, and serves one picture.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

use serde_json::{Value, json};
use t3_rpc::Client;
use tungstenite::{Message, WebSocket};

const PICTURE: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/apple-touch-icon.png");

pub fn start() -> Client {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!("ws://{}/ws?wsTicket=t", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().expect("the client");
        let _ = serve(tungstenite::accept(stream).expect("a socket"));
    });
    Client::connect(&url, |_| {}).expect("a connection")
}

pub fn files() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let base = format!("http://{}", listener.local_addr().expect("its address"));
    std::thread::spawn(move || {
        let picture = std::fs::read(PICTURE).expect("the picture");
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0; 4096];
            let _ = stream.read(&mut request);
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: image/png\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                picture.len()
            );
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&picture));
        }
    });
    base
}

fn serve(mut socket: WebSocket<TcpStream>) -> Result<(), tungstenite::Error> {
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
        if std::env::var_os("TRACE").is_some() {
            eprintln!("{method} {}", request["payload"]);
        }
        let follows = method.to_lowercase().contains("subscribe");
        let values = crate::data::answer(method, &request["payload"]);
        let reply = match values {
            Some(values) if follows => {
                json!({ "_tag": "Chunk", "requestId": id, "values": values })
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
