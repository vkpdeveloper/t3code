//! One tab of the server's browser over its WebSocket: JPEG frames in, input out. Follows
//! `packages/client-runtime/src/preview/serverBrowserStream.ts`.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use polling::{Events, Poller};
use serde::Deserialize;
use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::HandshakeError;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, WebSocket};
use url::form_urlencoded;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
/// The server answers once its browser runs, and the first time it has to download one.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(240);
const ANSWER_CHECK: Duration = Duration::from_millis(10);
/// The server drops a silent viewer, and a dead link has no other sign.
const IDLE_BEFORE_PING: Duration = Duration::from_secs(25);
const PING_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REFUSALS: u32 = 3;

/// Which tab, on which server.
#[derive(Clone)]
pub struct Target {
    pub http_base: String,
    pub signer: t3_cloud::Signer,
    pub thread: Arc<str>,
    pub tab: Arc<str>,
}

impl Target {
    /// A link to one of the stream's routes. Tickets are short-lived, so blocks for a new one.
    pub fn url(&self, route: &str, query: &[(&str, &str)]) -> Result<String, Error> {
        let mut pairs = form_urlencoded::Serializer::new(String::new());
        pairs.append_pair("threadId", &self.thread).append_pair("tabId", &self.tab);
        pairs.extend_pairs(query).append_pair("wsTicket", &self.ticket()?);
        Ok(format!("{}/api/preview-stream/{route}?{}", self.http_base, pairs.finish()))
    }

    fn ticket(&self) -> Result<String, Error> {
        let ask = |path: &str| -> Result<Value, ureq::Error> {
            let ask = ureq::post(format!("{}/api/auth/websocket-ticket{path}", self.http_base));
            self.signer
                .sign(ask)
                .config()
                .timeout_global(Some(HANDSHAKE_TIMEOUT))
                .build()
                .send_empty()?
                .body_mut()
                .read_json()
        };
        let reply = match ask("/media") {
            Err(ureq::Error::StatusCode(404 | 405)) => ask("")?,
            reply => reply?,
        };
        let ticket = reply["ticket"].as_str().ok_or("the server's reply has no ticket")?;
        Ok(ticket.to_owned())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Controller {
    Agent,
    You,
    AnotherViewer,
    #[default]
    Unclaimed,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    pub can_operate: bool,
    pub controller: Controller,
    pub dialog: Option<PageDialog>,
}

impl Control {
    pub fn is_yours(&self) -> bool {
        self.can_operate && self.controller == Controller::You
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageDialog {
    pub dialog_id: Option<String>,
    #[serde(rename = "type")]
    pub kind: String,
    pub message: String,
    #[serde(default)]
    pub default_value: String,
    pub auth_challenge_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FileChooser {
    pub id: String,
    pub multiple: bool,
    #[serde(default)]
    pub accept: String,
}

/// A native select the page opened. The box is in page points.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectMenu {
    pub id: String,
    pub options: Vec<SelectChoice>,
    pub selected_index: i64,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SelectChoice {
    pub label: String,
    #[serde(default)]
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Pointer {
    pub phase: PointerPhase,
    pub x: f32,
    pub y: f32,
    pub sequence: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PointerPhase {
    Move,
    Click,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Downloaded {
    pub id: String,
    pub file_name: String,
}

/// The server's machine needs a command run once before its browser can start.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct HostSetup {
    pub need: String,
    pub command: String,
}

impl HostSetup {
    fn parse(reason: &str) -> Self {
        serde_json::from_str(reason).unwrap_or_else(|_| Self {
            need: "sandbox".into(),
            command: "sudo npx t3 browser setup".into(),
        })
    }
}

/// Why a stream stopped for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The tab is closed.
    Gone,
    HostSetup(HostSetup),
    Unavailable(String),
    Refused,
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Connected(bool),
    Viewport(Size),
    Control(Control),
    Pointer(Pointer),
    Popup(Arc<str>),
    Clipboard(String),
    Download(Downloaded),
    FileChooser(FileChooser),
    FileChooserClosed(String),
    SelectMenu(SelectMenu),
    SelectMenuClosed(String),
    Ended(Ended),
}

/// `None` for messages this client has no use for, including ones newer than it.
fn parse(message: Value) -> Option<Event> {
    fn read<T: serde::de::DeserializeOwned>(message: Value) -> Option<T> {
        serde_json::from_value(message).ok()
    }
    let text = |name: &str| message[name].as_str().map(str::to_owned);
    Some(match message["type"].as_str()? {
        "viewport" => Event::Viewport(read(message)?),
        "control" => Event::Control(read(message)?),
        "pointer" => Event::Pointer(read(message)?),
        "popup" => Event::Popup(text("tabId")?.into()),
        "clipboard" => Event::Clipboard(text("text")?),
        "download" => Event::Download(read(message)?),
        "fileChooser" => Event::FileChooser(read(message)?),
        "fileChooserClosed" => Event::FileChooserClosed(text("id")?),
        "selectMenu" => Event::SelectMenu(read(message)?),
        "selectMenuClosed" => Event::SelectMenuClosed(text("id")?),
        _ => return None,
    })
}

enum Command {
    Send(Value),
    FrameCap(u32, u32),
}

/// Closes the connection when dropped.
pub struct Stream {
    commands: Sender<Command>,
    poller: Arc<Poller>,
}

impl Stream {
    /// `on_event` and `on_frame` run on the socket's thread and must not block it.
    pub fn open(
        target: Target,
        cap: (u32, u32),
        on_event: impl Fn(Event) + Send + 'static,
        on_frame: impl Fn(Vec<u8>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let poller = Arc::new(Poller::new()?);
        let (commands, inbox) = channel();
        let worker = Worker {
            target,
            cap,
            poller: Arc::clone(&poller),
            inbox,
            on_event: Box::new(on_event),
            on_frame: Box::new(on_frame),
            unflushed: false,
        };
        std::thread::Builder::new().name("t3-preview".into()).spawn(move || worker.run())?;
        Ok(Self { commands, poller })
    }

    pub fn send(&self, input: Value) {
        self.push(Command::Send(input));
    }

    /// The largest frame worth sending, in device pixels.
    pub fn set_frame_cap(&self, width: u32, height: u32) {
        self.push(Command::FrameCap(width, height));
    }

    fn push(&self, command: Command) {
        if self.commands.send(command).is_ok() {
            let _ = self.poller.notify();
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Swap the sender out first, so the woken thread sees a closed channel.
        self.commands = channel().0;
        let _ = self.poller.notify();
    }
}

/// How one connection finished.
enum Finish {
    /// Nobody wants the stream any more.
    Dropped,
    Ended(Ended),
    Refused,
    /// Whether the server had shown anything first, which resets the wait.
    Lost {
        worked: bool,
    },
}

struct Worker {
    target: Target,
    cap: (u32, u32),
    poller: Arc<Poller>,
    inbox: Receiver<Command>,
    on_event: Box<dyn Fn(Event) + Send>,
    on_frame: Box<dyn Fn(Vec<u8>) + Send>,
    unflushed: bool,
}

impl Worker {
    fn run(mut self) {
        let (mut failures, mut refusals) = (0_u32, 0_u32);
        loop {
            match self.connection() {
                Finish::Dropped => return,
                Finish::Ended(why) => return (self.on_event)(Event::Ended(why)),
                Finish::Refused if refusals + 1 >= MAX_REFUSALS => {
                    return (self.on_event)(Event::Ended(Ended::Refused));
                }
                Finish::Refused => refusals += 1,
                Finish::Lost { worked } => {
                    refusals = 0;
                    if worked {
                        failures = 0;
                    }
                }
            }
            let wait = Duration::from_millis((500 << failures.min(5)).min(10_000));
            failures += 1;
            if !self.sleep(wait) {
                return;
            }
        }
    }

    /// Waits to try again. False once the stream is dropped. Input for the lost page goes nowhere.
    fn sleep(&mut self, wait: Duration) -> bool {
        let until = Instant::now() + wait;
        loop {
            loop {
                match self.inbox.try_recv() {
                    Ok(Command::FrameCap(width, height)) => self.cap = (width, height),
                    Ok(Command::Send(_)) => {}
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return false,
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() || self.poller.wait(&mut Events::new(), Some(left)).is_err() {
                return true;
            }
        }
    }

    fn connection(&mut self) -> Finish {
        let mut socket = match self.connect() {
            Ok(socket) => socket,
            Err(error) => {
                return if is_refusal(&*error) {
                    Finish::Refused
                } else {
                    Finish::Lost { worked: false }
                };
            }
        };
        self.unflushed = false;
        // SAFETY: the socket outlives this call and is removed from the poller below.
        let added = tcp(&socket)
            .and_then(|stream| unsafe { self.poller.add(stream, polling::Event::none(0)) });
        if added.is_err() {
            return Finish::Lost { worked: false };
        }
        (self.on_event)(Event::Connected(true));
        let finish = self.pump(&mut socket);
        if let Ok(stream) = tcp(&socket) {
            let _ = self.poller.delete(stream);
        }
        (self.on_event)(Event::Connected(false));
        finish
    }

    fn connect(&mut self) -> Result<Socket, Error> {
        let (width, height) = (self.cap.0.to_string(), self.cap.1.to_string());
        let url = self.target.url("ws", &[("maxWidth", &width), ("maxHeight", &height)])?;
        // `http` becomes `ws` and `https` becomes `wss`.
        let request = url.replacen("http", "ws", 1).into_client_request()?;
        let uri = request.uri();
        let host = uri.host().ok_or("the server's address has no host")?;
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
        let address = (host.trim_matches(['[', ']']), port).to_socket_addrs()?;
        let mut last = Error::from("the server's address has no route");
        for address in address {
            let stream = match TcpStream::connect_timeout(&address, HANDSHAKE_TIMEOUT) {
                Ok(stream) => stream,
                Err(error) => {
                    last = error.into();
                    continue;
                }
            };
            stream.set_nodelay(true)?;
            stream.set_nonblocking(true)?;
            let until = Instant::now() + ANSWER_TIMEOUT;
            let mut answer = tungstenite::client_tls(request, stream);
            loop {
                let waiting = match answer {
                    Ok((socket, _)) => return Ok(socket),
                    Err(HandshakeError::Failure(error)) => return Err(error.into()),
                    Err(HandshakeError::Interrupted(waiting)) => waiting,
                };
                match self.inbox.recv_timeout(ANSWER_CHECK) {
                    Ok(Command::FrameCap(width, height)) => self.cap = (width, height),
                    Ok(Command::Send(_)) | Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Err("nobody is waiting".into()),
                }
                if Instant::now() > until {
                    return Err("the server took too long to answer".into());
                }
                answer = waiting.handshake();
            }
        }
        Err(last)
    }

    fn pump(&mut self, socket: &mut Socket) -> Finish {
        let mut events = Events::new();
        let (mut worked, mut last_word) = (false, None::<Ended>);
        let mut heard = Instant::now();
        let mut pinged = None::<Instant>;
        let mut caps = false;
        loop {
            if self.drain(socket, caps).is_err() {
                return Finish::Dropped;
            }
            // Read to WouldBlock every time: TLS can hold decrypted data the poller cannot see.
            loop {
                let message = match socket.read() {
                    Ok(message) => message,
                    Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => return last_word.map_or(Finish::Lost { worked }, Finish::Ended),
                };
                (heard, pinged) = (Instant::now(), None);
                match message {
                    Message::Binary(frame) => {
                        worked = true;
                        self.write(socket, Message::text(r#"{"type":"ack"}"#));
                        // An empty frame only times the link by its answer.
                        if !frame.is_empty() {
                            (self.on_frame)(frame.into());
                        }
                    }
                    Message::Text(text) => {
                        let Ok(message) = serde_json::from_str::<Value>(&text) else {
                            continue;
                        };
                        match message["type"].as_str() {
                            Some("frameCapSupported") => {
                                caps = true;
                                self.write(socket, frame_cap(self.cap));
                            }
                            Some("hostSetup") => {
                                last_word = Some(Ended::HostSetup(HostSetup::parse(&text)));
                            }
                            Some("unavailable") => {
                                let why = message["message"].as_str().unwrap_or_default();
                                last_word = Some(Ended::Unavailable(why.into()));
                            }
                            _ => {
                                if let Some(event) = parse(message) {
                                    worked |= matches!(event, Event::Viewport(_));
                                    (self.on_event)(event);
                                }
                            }
                        }
                    }
                    Message::Close(close) => {
                        let (code, reason) = close.map_or((1006, String::new()), |c| {
                            (c.code.into(), c.reason.to_string())
                        });
                        return match code {
                            4404 => Finish::Ended(Ended::Gone),
                            4503 => Finish::Ended(
                                last_word
                                    .unwrap_or_else(|| Ended::HostSetup(HostSetup::parse(&reason))),
                            ),
                            4500 => Finish::Ended(last_word.unwrap_or(Ended::Unavailable(reason))),
                            1008 | 4401 => Finish::Refused,
                            _ => Finish::Lost { worked },
                        };
                    }
                    _ => {}
                }
            }
            match socket.flush() {
                Ok(()) => self.unflushed = false,
                Err(tungstenite::Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                    self.unflushed = true;
                }
                Err(_) => return Finish::Lost { worked },
            }
            let deadline = match pinged {
                Some(at) if at.elapsed() >= PING_TIMEOUT => return Finish::Lost { worked },
                Some(at) => at + PING_TIMEOUT,
                None if heard.elapsed() >= IDLE_BEFORE_PING => {
                    self.write(socket, Message::Ping(Vec::new().into()));
                    pinged = Some(Instant::now());
                    continue;
                }
                None => heard + IDLE_BEFORE_PING,
            };
            let interest = polling::Event::new(0, true, self.unflushed);
            events.clear();
            let waited = tcp(socket)
                .and_then(|stream| self.poller.modify(stream, interest))
                .and_then(|()| {
                    let left = deadline.saturating_duration_since(Instant::now());
                    self.poller.wait(&mut events, Some(left))
                });
            if waited.is_err() {
                return Finish::Lost { worked };
            }
        }
    }

    /// Sends what is queued. Err once the stream is dropped.
    fn drain(&mut self, socket: &mut Socket, caps: bool) -> Result<(), ()> {
        let mut waiting: Option<Value> = None;
        loop {
            match self.inbox.try_recv() {
                Ok(Command::FrameCap(width, height)) => {
                    self.cap = (width, height);
                    if caps {
                        self.write(socket, frame_cap(self.cap));
                    }
                }
                Ok(Command::Send(input)) => {
                    if waiting.as_mut().is_some_and(|last| merge(last, &input)) {
                        continue;
                    }
                    if let Some(last) = waiting.replace(input) {
                        self.write(socket, Message::text(last.to_string()));
                    }
                }
                Err(TryRecvError::Empty) => {
                    if let Some(last) = waiting {
                        self.write(socket, Message::text(last.to_string()));
                    }
                    return Ok(());
                }
                Err(TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Err(());
                }
            }
        }
    }

    fn write(&mut self, socket: &mut Socket, message: Message) {
        // A blocked or failed write shows up in the flush that follows.
        let _ = socket.write(message);
        self.unflushed = true;
    }
}

fn frame_cap((width, height): (u32, u32)) -> Message {
    let cap = json!({ "type": "frameCap", "maxWidth": width, "maxHeight": height });
    Message::text(cap.to_string())
}

/// Folds a pointer move or scroll into the one waiting before it, so a slow link does not lag
/// behind the hand.
fn merge(last: &mut Value, next: &Value) -> bool {
    let same = |key: &str| last[key] == next[key];
    if !same("type") || !same("modifiers") {
        return false;
    }
    match next["type"].as_str() {
        Some("mouse") => {
            if last["action"] != "move" || next["action"] != "move" || !same("buttons") {
                return false;
            }
            *last = next.clone();
            true
        }
        Some("wheel") => {
            let sum = |key: &str| {
                last[key].as_f64().unwrap_or_default() + next[key].as_f64().unwrap_or_default()
            };
            let (x, y) = (sum("deltaX"), sum("deltaY"));
            *last = next.clone();
            (last["deltaX"], last["deltaY"]) = (x.into(), y.into());
            true
        }
        _ => false,
    }
}

fn is_refusal(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(tungstenite::Error::Http(response)) = error.downcast_ref() {
        return matches!(response.status().as_u16(), 401 | 403);
    }
    matches!(error.downcast_ref(), Some(ureq::Error::StatusCode(401 | 403)))
}

fn tcp(socket: &Socket) -> std::io::Result<&TcpStream> {
    match socket.get_ref() {
        MaybeTlsStream::Plain(stream) => Ok(stream),
        MaybeTlsStream::Rustls(stream) => Ok(&stream.sock),
        _ => Err(std::io::Error::other("unsupported TLS stream")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_servers_messages() {
        let control = parse(json!({
            "type": "control", "canOperate": true, "controller": "another-viewer", "generation": 3,
            "dialog": { "type": "prompt", "message": "Name?", "defaultValue": "x" },
        }));
        let Some(Event::Control(control)) = control else { panic!("{control:?}") };
        assert_eq!(control.controller, Controller::AnotherViewer);
        assert!(!control.is_yours());
        assert_eq!(control.dialog.unwrap().message, "Name?");
        assert_eq!(parse(json!({ "type": "fromTheFuture" })), None);
        assert_eq!(parse(json!({ "type": "viewport", "width": "wide" })), None);
    }

    #[test]
    fn moves_and_scrolls_fold_but_clicks_keep_their_order() {
        let mouse = |action: &str, x: i32| json!({ "type": "mouse", "action": action, "x": x, "buttons": 0, "modifiers": 0 });
        let mut last = mouse("move", 1);
        assert!(merge(&mut last, &mouse("move", 2)));
        assert_eq!(last["x"], 2);
        assert!(!merge(&mut last, &mouse("down", 2)));

        let wheel = |y: f64, modifiers: i32| json!({ "type": "wheel", "deltaX": 0.0, "deltaY": y, "modifiers": modifiers });
        let mut last = wheel(3.0, 0);
        assert!(merge(&mut last, &wheel(4.5, 0)));
        assert_eq!(last["deltaY"], 7.5);
        assert!(!merge(&mut last, &wheel(1.0, 2)));
    }
}
