//! Effect RPC over one WebSocket, as `apps/server` speaks it: JSON envelopes, one `Ack` per stream
//! chunk, and large frames split into parts. The socket thread sleeps until there is traffic.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use polling::{Event, Events, Poller};
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};

/// Marks every part of a split frame but the last. Mirrors `packages/shared/src/socketFrameParts.ts`.
const PART_PREFIX: char = '\u{1e}';
/// The server sends a heartbeat every 20 seconds, so a longer silence is worth a ping.
const IDLE_BEFORE_PING: Duration = Duration::from_secs(25);
const PING_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
pub enum RpcError {
    /// The method's own typed error, as the server encoded it.
    Failed(Value),
    /// The server hit a bug while handling the request.
    Defect(Value),
    Interrupted,
    Disconnected(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Most of the server's own errors build their message from fields and send only those.
            Self::Failed(v) | Self::Defect(v) => match ["message", "detail"]
                .iter()
                .find_map(|key| v.get(key).and_then(Value::as_str))
            {
                Some(message) => f.write_str(message),
                None => f.write_str(&spelled_out(v)),
            },
            Self::Interrupted => f.write_str("The request was cancelled."),
            Self::Disconnected(why) => write!(f, "Disconnected: {why}"),
        }
    }
}

impl std::error::Error for RpcError {}

/// An error that came without words, by its name: `VcsProcessExitError` as "Vcs process exit".
fn spelled_out(error: &Value) -> String {
    let name = error.get("_tag").and_then(Value::as_str).unwrap_or_default();
    let name = name.strip_suffix("Error").unwrap_or(name);
    if name.is_empty() {
        return "The server could not do this.".into();
    }
    let mut words = String::new();
    let mut after_small = false;
    for letter in name.chars() {
        if after_small && letter.is_uppercase() {
            words.push(' ');
            words.extend(letter.to_lowercase());
        } else {
            words.push(letter);
        }
        after_small = letter.is_lowercase();
    }
    words
}

pub enum StreamEvent {
    Values(Vec<Value>),
    End(Result<(), RpcError>),
}

type OnReply = Box<dyn FnOnce(Result<Value, RpcError>) + Send>;
type OnStream = Box<dyn FnMut(StreamEvent) + Send>;

enum Callback {
    Call(OnReply),
    Stream(OnStream),
}

/// Answers its caller even when dropped, so a request that races the socket closing never hangs.
struct Pending(Option<Callback>);

impl Pending {
    fn finish(mut self, result: Result<Value, RpcError>) {
        self.answer(result);
    }

    fn answer(&mut self, result: Result<Value, RpcError>) {
        match self.0.take() {
            Some(Callback::Call(reply)) => reply(result),
            Some(Callback::Stream(mut on)) => on(StreamEvent::End(result.map(drop))),
            None => {}
        }
    }

    /// Drops the callback without calling it: the caller cancelled.
    fn cancel(mut self) {
        self.0 = None;
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.answer(Err(RpcError::Disconnected("the connection is closed".into())));
    }
}

enum Command {
    Request { id: u64, tag: String, payload: Value, pending: Pending },
    Interrupt(u64),
}

struct Shared {
    commands: Sender<Command>,
    poller: Arc<Poller>,
    next_id: AtomicU64,
    frames: Arc<AtomicU64>,
}

impl Shared {
    fn send(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            let _ = self.poller.notify();
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // Swap the sender out first, so the woken thread sees a closed channel.
        self.commands = channel().0;
        let _ = self.poller.notify();
    }
}

/// Cheap to clone. The socket closes when the last clone is dropped; callbacks run on its thread.
#[derive(Clone)]
pub struct Client(Arc<Shared>);

/// Cancels its stream when dropped.
#[must_use = "dropping a subscription ends its stream"]
pub struct Subscription {
    id: u64,
    client: Weak<Shared>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(client) = self.client.upgrade() {
            client.send(Command::Interrupt(self.id));
        }
    }
}

impl Client {
    /// Blocks until the socket opens, so call it off the UI thread. `on_close` runs once.
    pub fn connect(
        url: &str,
        on_close: impl FnOnce(String) + Send + 'static,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let separator = if url.contains('?') { '&' } else { '?' };
        let socket = dial(format!("{url}{separator}frameParts=1"))?;
        tcp(&socket)?.set_nonblocking(true)?;

        let poller = Arc::new(Poller::new()?);
        let (commands, inbox) = channel();
        let frames = Arc::new(AtomicU64::new(0));
        let mut connection = Connection {
            frames: Arc::clone(&frames),
            socket,
            poller: Arc::clone(&poller),
            inbox,
            pending: HashMap::new(),
            parts: String::new(),
            unflushed: false,
        };
        std::thread::Builder::new().name("t3-rpc".into()).spawn(move || {
            let why = connection.run();
            for (_, pending) in connection.pending.drain() {
                pending.finish(Err(RpcError::Disconnected(why.clone())));
            }
            drop(connection);
            on_close(why);
        })?;
        Ok(Self(Arc::new(Shared { commands, poller, frames, next_id: AtomicU64::new(1) })))
    }

    /// Any traffic since a probe started proves the socket is still alive.
    pub fn frames_received(&self) -> u64 {
        self.0.frames.load(Ordering::Relaxed)
    }

    pub fn call(
        &self,
        method: &str,
        payload: Value,
        reply: impl FnOnce(Result<Value, RpcError>) + Send + 'static,
    ) {
        self.request(method, payload, Pending(Some(Callback::Call(Box::new(reply)))));
    }

    pub fn subscribe(
        &self,
        method: &str,
        payload: Value,
        on: impl FnMut(StreamEvent) + Send + 'static,
    ) -> Subscription {
        let id = self.request(method, payload, Pending(Some(Callback::Stream(Box::new(on)))));
        Subscription { id, client: Arc::downgrade(&self.0) }
    }

    fn request(&self, method: &str, payload: Value, pending: Pending) -> u64 {
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        self.0.send(Command::Request { id, tag: method.into(), payload, pending });
        id
    }
}

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn dial(mut url: String) -> Result<Socket, Box<dyn std::error::Error + Send + Sync>> {
    // Keep the same redirect limit as tungstenite::connect.
    let mut redirects = 3;
    loop {
        // A discarded dial must also finish when the peer accepts TCP but never upgrades.
        let limit = Duration::from_secs(15);
        let request = url.as_str().into_client_request()?;
        let uri = request.uri();
        let host = uri.host().ok_or("missing socket host")?.trim_matches(['[', ']']);
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
        let mut addresses = (host, port).to_socket_addrs()?;
        let stream = addresses
            .find_map(|addr| TcpStream::connect_timeout(&addr, limit).ok())
            .ok_or("could not connect to the server")?;
        stream.set_read_timeout(Some(limit))?;
        stream.set_write_timeout(Some(limit))?;
        stream.set_nodelay(true)?;
        match tungstenite::client_tls(request, stream) {
            Ok((socket, _)) => return Ok(socket),
            Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(reply)))
                if reply.status().is_redirection()
                    && redirects > 0
                    && reply.headers().contains_key("Location") =>
            {
                redirects -= 1;
                url = reply.headers()["Location"].to_str()?.to_owned();
            }
            Err(error) => return Err(Box::new(error)),
        }
    }
}

fn tcp(socket: &Socket) -> std::io::Result<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => Ok(stream),
        MaybeTlsStream::Rustls(stream) => Ok(&stream.sock),
        _ => Err(std::io::Error::other("unsupported TLS stream")),
    }
}

struct Connection {
    frames: Arc<AtomicU64>,
    socket: Socket,
    poller: Arc<Poller>,
    inbox: Receiver<Command>,
    pending: HashMap<u64, Pending>,
    parts: String,
    unflushed: bool,
}

impl Connection {
    /// Runs until the socket ends and returns why.
    fn run(&mut self) -> String {
        // SAFETY: the socket lives in `self` and is removed from the poller below, before it drops.
        let added =
            tcp(&self.socket).and_then(|stream| unsafe { self.poller.add(stream, Event::none(0)) });
        if let Err(error) = added {
            return error.to_string();
        }
        let why = self.pump().unwrap_or_else(|why| why);
        if let Ok(stream) = tcp(&self.socket) {
            let _ = self.poller.delete(stream);
        }
        why
    }

    fn pump(&mut self) -> Result<String, String> {
        let mut events = Events::new();
        let mut last_frame = Instant::now();
        let mut pinged = None::<Instant>;
        loop {
            loop {
                match self.inbox.try_recv() {
                    Ok(command) => self.handle(command)?,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        let _ = self.socket.close(None);
                        let _ = self.socket.flush();
                        return Ok("closed by the app".into());
                    }
                }
            }
            // Read to WouldBlock every time: TLS can hold decrypted data the poller cannot see.
            loop {
                let frame = self.socket.read();
                if frame.is_ok() {
                    self.frames.fetch_add(1, Ordering::Relaxed);
                }
                match frame {
                    Ok(Message::Text(text)) => {
                        last_frame = Instant::now();
                        pinged = None;
                        self.receive(text.as_str())?;
                    }
                    Ok(Message::Close(_)) => return Err("the server closed the connection".into()),
                    Ok(_) => {
                        last_frame = Instant::now();
                        pinged = None;
                    }
                    Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(error) => return Err(error.to_string()),
                }
            }
            self.flush()?;

            let deadline = match pinged {
                Some(at) if at.elapsed() >= PING_TIMEOUT => {
                    return Err("the server stopped responding".into());
                }
                Some(at) => at + PING_TIMEOUT,
                None if last_frame.elapsed() >= IDLE_BEFORE_PING => {
                    self.write(&json!({ "_tag": "Ping" }))?;
                    let now = Instant::now();
                    pinged = Some(now);
                    now + PING_TIMEOUT
                }
                None => last_frame + IDLE_BEFORE_PING,
            };
            let interest = Event::new(0, true, self.unflushed);
            tcp(&self.socket)
                .and_then(|stream| self.poller.modify(stream, interest))
                .map_err(|e| e.to_string())?;
            events.clear();
            self.poller
                .wait(&mut events, Some(deadline.saturating_duration_since(Instant::now())))
                .map_err(|e| e.to_string())?;
        }
    }

    fn handle(&mut self, command: Command) -> Result<(), String> {
        match command {
            Command::Request { id, tag, payload, pending } => {
                self.pending.insert(id, pending);
                self.write(&json!({
                    "_tag": "Request",
                    "id": id.to_string(),
                    "tag": tag,
                    "payload": payload,
                    "headers": [],
                }))
            }
            Command::Interrupt(id) => match self.pending.remove(&id) {
                Some(pending) => {
                    pending.cancel();
                    self.write(&json!({ "_tag": "Interrupt", "requestId": id.to_string() }))
                }
                None => Ok(()),
            },
        }
    }

    fn receive(&mut self, frame: &str) -> Result<(), String> {
        if let Some(part) = frame.strip_prefix(PART_PREFIX) {
            self.parts.push_str(part);
            return Ok(());
        }
        let message: Value = if self.parts.is_empty() {
            serde_json::from_str(frame)
        } else {
            let mut whole = std::mem::take(&mut self.parts);
            whole.push_str(frame);
            serde_json::from_str(&whole)
        }
        .map_err(|e| format!("the server sent invalid JSON: {e}"))?;
        match message {
            Value::Array(messages) => messages.into_iter().try_for_each(|m| self.dispatch(m)),
            message => self.dispatch(message),
        }
    }

    fn dispatch(&mut self, mut message: Value) -> Result<(), String> {
        let id = message.get("requestId").and_then(request_id);
        match message.get("_tag").and_then(Value::as_str) {
            Some("Chunk") => {
                let (Some(id), Value::Array(values)) = (id, message["values"].take()) else {
                    return Err("the server sent a malformed chunk".into());
                };
                if let Some(Pending(Some(Callback::Stream(on)))) = self.pending.get_mut(&id) {
                    on(StreamEvent::Values(values));
                    self.write(&json!({ "_tag": "Ack", "requestId": id.to_string() }))?;
                }
                Ok(())
            }
            Some("Exit") => {
                if let Some(pending) = id.and_then(|id| self.pending.remove(&id)) {
                    pending.finish(exit(message["exit"].take()));
                }
                Ok(())
            }
            Some("Defect") => Err(format!("server error: {}", message["defect"])),
            Some("ClientProtocolError") => Err(format!("protocol error: {}", message["error"])),
            _ => Ok(()),
        }
    }

    fn write(&mut self, message: &Value) -> Result<(), String> {
        match self.socket.write(Message::text(message.to_string())) {
            Ok(()) => {}
            // The frame stays queued in the socket and goes out on the next flush.
            Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error.to_string()),
        }
        self.unflushed = true;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        match self.socket.flush() {
            Ok(()) => self.unflushed = false,
            Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                self.unflushed = true;
            }
            Err(error) => return Err(error.to_string()),
        }
        Ok(())
    }
}

fn request_id(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn exit(mut exit: Value) -> Result<Value, RpcError> {
    if exit["_tag"] == "Success" {
        // A void result has no `value` key.
        return Ok(exit["value"].take());
    }
    let mut causes = match exit["cause"].take() {
        Value::Array(causes) => causes,
        _ => Vec::new(),
    };
    // A typed failure says more than the interrupts and defects that can come with it.
    causes.sort_by_key(|cause| match cause["_tag"].as_str() {
        Some("Fail") => 0,
        Some("Die") => 1,
        _ => 2,
    });
    Err(match causes.into_iter().next() {
        Some(mut cause) if cause["_tag"] == "Fail" => RpcError::Failed(cause["error"].take()),
        Some(mut cause) if cause["_tag"] == "Die" => RpcError::Defect(cause["defect"].take()),
        _ => RpcError::Interrupted,
    })
}
