//! Live transcription: sound goes up as it is recorded, text comes back while speaking.

use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

use super::speech::{Options, pcm16};
use crate::http::{Body, Endpoint, SHORT, encode};

const MOST_BYTES: usize = 64_000;

/// What has been heard so far. `tentative` can still change.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Preview {
    pub committed: String,
    pub tentative: String,
}

pub enum Event {
    Text(Preview),
    /// The whole transcript, once the sound has ended.
    Done(Result<String, String>),
}

/// Dropping it abandons the transcription.
pub struct Live(Arc<AtomicBool>);

impl Drop for Live {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Connects once sound flows, because the server closes a stream that stays silent. The end of
/// `sound` asks for the transcript.
pub fn open(
    endpoint: Endpoint,
    options: Options,
    half: bool,
    sound: Receiver<Vec<f32>>,
    on: impl Fn(Event) + Send + 'static,
) -> Live {
    let cancelled = Arc::new(AtomicBool::new(false));
    let live = Live(Arc::clone(&cancelled));
    std::thread::spawn(move || {
        let result = run(&endpoint, &options, half, &sound, &cancelled, &on);
        if !cancelled.load(Ordering::Relaxed) {
            on(Event::Done(result));
        }
    });
    live
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn run(
    endpoint: &Endpoint,
    options: &Options,
    half: bool,
    sound: &Receiver<Vec<f32>>,
    cancelled: &AtomicBool,
    on: &dyn Fn(Event),
) -> Result<String, String> {
    let Ok(mut samples) = sound.recv() else {
        return Err("No speech was detected.".into());
    };
    let mut socket = connect(endpoint)?;
    let mut start = json!({"type": "start", "options": options});
    if half {
        start["audioEncoding"] = "pcm16".into();
    }
    send(&mut socket, Message::text(start.to_string()))?;
    while read(&mut socket)?["type"] != "ready" {}

    loop {
        samples.extend(sound.try_iter().flatten());
        let bytes: Vec<u8> = if half {
            pcm16(&samples)
        } else {
            samples.iter().flat_map(|sample| sample.to_le_bytes()).collect()
        };
        for chunk in bytes.chunks(MOST_BYTES) {
            if cancelled.load(Ordering::Relaxed) {
                _ = socket.close(None);
                return Err(String::new());
            }
            send(&mut socket, Message::binary(chunk.to_vec()))?;
            // One update answers each chunk, so sound never piles up on the way.
            let update = read(&mut socket)?;
            if let Ok(text) = Preview::deserialize(&update["text"]) {
                on(Event::Text(text));
            }
        }
        match sound.recv() {
            Ok(more) => samples = more,
            Err(_) => break,
        }
    }
    if cancelled.load(Ordering::Relaxed) {
        _ = socket.close(None);
        return Err(String::new());
    }
    send(&mut socket, Message::text(r#"{"type":"finish"}"#))?;
    loop {
        let event = read(&mut socket)?;
        if event["type"] == "finished" {
            _ = socket.close(None);
            return Ok(event["text"].as_str().unwrap_or_default().to_owned());
        }
    }
}

fn connect(endpoint: &Endpoint) -> Result<Socket, String> {
    let ticket = endpoint
        .json("POST", "/api/auth/websocket-ticket/media", Body::Empty, SHORT)
        .map_err(|why| why.message)?;
    let ticket = encode(ticket["ticket"].as_str().unwrap_or_default());
    let base = endpoint.base().replacen("http", "ws", 1);
    let url = format!("{base}/ws/voice?wsTicket={ticket}");
    let (socket, _) = tungstenite::connect(url).map_err(|why| why.to_string())?;
    let tcp = match socket.get_ref() {
        MaybeTlsStream::Plain(tcp) => Some(tcp),
        MaybeTlsStream::Rustls(tls) => Some(&tls.sock),
        _ => None,
    };
    if let Some(tcp) = tcp {
        _ = tcp.set_nodelay(true);
        _ = tcp.set_read_timeout(Some(Duration::from_secs(120)));
        _ = tcp.set_write_timeout(Some(Duration::from_secs(120)));
    }
    Ok(socket)
}

fn send(socket: &mut Socket, message: Message) -> Result<(), String> {
    socket.send(message).map_err(|_| "The live transcription connection closed.".into())
}

fn read(socket: &mut Socket) -> Result<Value, String> {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                let event: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                if event["type"] == "error" {
                    return Err(event["message"].as_str().unwrap_or_default().to_owned());
                }
                return Ok(event);
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(why)) if matches!(why.kind(), WouldBlock | TimedOut) => {
                return Err("Live transcription stopped responding.".into());
            }
            Err(_) => return Err("The live transcription connection closed.".into()),
        }
    }
}
