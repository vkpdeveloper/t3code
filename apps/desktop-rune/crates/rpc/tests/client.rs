use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde_json::{Value, json};
use t3_rpc::{Client, RpcError, StreamEvent};
use tungstenite::{Message, WebSocket};

const WAIT: Duration = Duration::from_secs(5);

struct Server(WebSocket<TcpStream>);

impl Server {
    fn read(&mut self) -> Value {
        loop {
            if let Message::Text(text) = self.0.read().unwrap() {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }
    fn send(&mut self, message: Value) {
        self.0.send(Message::text(message.to_string())).unwrap();
    }
}

fn start(
    serve: impl FnOnce(Server) + Send + 'static,
) -> (Client, Receiver<String>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/ws?wsTicket=t", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let stream = listener.accept().unwrap().0;
        stream.set_read_timeout(Some(WAIT)).unwrap();
        serve(Server(tungstenite::accept(stream).unwrap()));
    });
    let (closed, on_closed) = channel();
    let client = Client::connect(&url, move |why| closed.send(why).unwrap()).unwrap();
    (client, on_closed, server)
}

fn call(client: &Client, method: &str) -> Receiver<Result<Value, RpcError>> {
    let (tx, rx) = channel();
    client.call(method, json!({}), move |r| tx.send(r).unwrap());
    rx
}

#[test]
fn answers_match_their_requests_out_of_order() {
    let (client, _, server) = start(|mut s| {
        let (a, b) = (s.read(), s.read());
        assert_eq!((&a["tag"], &b["tag"]), (&json!("first"), &json!("second")));
        s.send(
            json!({ "_tag": "Exit", "requestId": b["id"], "exit": { "_tag": "Failure", "cause": [
            { "_tag": "Interrupt", "fiberId": 1 },
            { "_tag": "Fail", "error": { "message": "nope" } },
        ] } }),
        );
        s.send(json!([{ "_tag": "Exit", "requestId": a["id"], "exit": { "_tag": "Success", "value": 7 } }]));
    });
    let (first, second) = (call(&client, "first"), call(&client, "second"));
    assert_eq!(
        second.recv_timeout(WAIT).unwrap(),
        Err(RpcError::Failed(json!({ "message": "nope" })))
    );
    assert_eq!(first.recv_timeout(WAIT).unwrap(), Ok(json!(7)));
    server.join().unwrap();
}

#[test]
fn split_frames_join_and_each_chunk_is_acked() {
    let (client, _, server) = start(|mut s| {
        let id = s.read()["id"].clone();
        let long = "é".repeat(200_000);
        let frame = json!({ "_tag": "Chunk", "requestId": id, "values": [long] }).to_string();
        let mut cut = frame.len() / 2;
        while !frame.is_char_boundary(cut) {
            cut += 1;
        }
        s.0.send(Message::text(format!("\u{1e}{}", &frame[..cut]))).unwrap();
        s.0.send(Message::text(&frame[cut..])).unwrap();
        assert_eq!(s.read(), json!({ "_tag": "Ack", "requestId": id }));
        s.send(json!({ "_tag": "Chunk", "requestId": id, "values": [1, 2] }));
        assert_eq!(s.read(), json!({ "_tag": "Ack", "requestId": id }));
        assert_eq!(s.read(), json!({ "_tag": "Interrupt", "requestId": id }));
    });
    let (tx, rx) = channel();
    let subscription = client.subscribe("stream", json!({}), move |event| {
        if let StreamEvent::Values(values) = event {
            tx.send(values).unwrap();
        }
    });
    assert_eq!(rx.recv_timeout(WAIT).unwrap()[0].as_str().unwrap().chars().count(), 200_000);
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), [json!(1), json!(2)]);
    drop(subscription);
    server.join().unwrap();
}

#[test]
fn a_lost_socket_fails_pending_and_later_calls() {
    let (client, closed, server) = start(|mut s| drop(s.read()));
    let pending = call(&client, "never");
    assert!(matches!(pending.recv_timeout(WAIT).unwrap(), Err(RpcError::Disconnected(_))));
    closed.recv_timeout(WAIT).unwrap();
    let later = call(&client, "later").recv_timeout(WAIT).unwrap();
    assert!(matches!(later, Err(RpcError::Disconnected(_))));
    server.join().unwrap();
}

#[test]
fn dropping_the_client_closes_the_socket() {
    let (client, closed, server) = start(|mut s| while s.0.read().is_ok() {});
    drop(client);
    closed.recv_timeout(WAIT).unwrap();
    server.join().unwrap();
}
