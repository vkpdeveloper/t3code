//! One shell on a server: attaching to it, parsing what it prints off the UI thread, and telling
//! it the window's size.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use alacritty_terminal::sync::FairMutex;
use rune::{AppHandle, Tx};
use serde_json::{Value, json};
use t3_core::{App, RpcError, StreamEvent, Subscription, ThreadRef};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::after;

use crate::emulator::{Effects, Engine, Size};
use crate::palette::Theme;
use crate::pane::PaneState;
use crate::rows::RowCache;
use crate::state::Terminals;
use crate::writer::{self, Writer};
use crate::{actions, find};

/// How much history the server sends for a fresh view.
const HISTORY_BYTES: u64 = 512 * 1024;
/// Output is parsed in slices this long, so a frame never waits for more than one.
const SLICE: usize = 16 * 1024;
/// Every resize makes the program redraw, so a drag tells it only where it stopped.
const RESIZE_QUIET: Duration = Duration::from_millis(150);
/// A pane that only moved in the tree is back within this.
const DETACH_DELAY: Duration = Duration::from_millis(200);
/// Hidden terminals that keep their screen, so coming back to one is instant.
const KEPT: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub thread: ThreadRef,
    pub id: Arc<str>,
}

impl Key {
    pub fn new(thread: &ThreadRef, id: &str) -> Self {
        Self { thread: thread.clone(), id: id.into() }
    }

    pub fn payload(&self) -> Value {
        json!({ "threadId": &*self.thread.thread, "terminalId": &*self.id })
    }

    /// The pane's element key.
    pub fn element(&self) -> String {
        format!("terminal:{}:{}:{}", self.thread.environment, self.thread.thread, self.id)
    }
}

/// What the parsing thread and the UI both touch.
pub struct Shared {
    pub engine: FairMutex<Engine>,
    /// Set by output, cleared by the frame that shows it: one repaint per frame, however much
    /// arrives.
    pub dirty: AtomicBool,
}

impl Shared {
    fn advance(&self, bytes: &[u8]) -> Effects {
        let mut all = Effects::default();
        for slice in bytes.chunks(SLICE) {
            let effects = self.engine.lock().advance(slice);
            all.reply += &effects.reply;
            all.bell |= effects.bell;
            all.copy = effects.copy.or(all.copy);
        }
        all
    }

    /// A line from the app itself, in the terminal.
    pub fn say(&self, message: &str) {
        self.advance(format!("\r\n[terminal] {message}\r\n").as_bytes());
    }
}

pub struct Session {
    pub shared: Arc<Shared>,
    pub rows: RefCell<RowCache>,
    pub pane: PaneState,
    pub writer: Writer,
    stream: Option<Subscription>,
    /// The server would not open it. A new size does not ask again; showing the terminal again or a
    /// new connection does.
    refused: bool,
    /// Streams and timers from before the last attach carry an older number.
    epoch: u64,
    /// The server knows this shell, so attaching again must not start another.
    pub attached_once: bool,
    was_running: bool,
    mounted: bool,
    sent: Option<Size>,
    resize_tick: u64,
    used: u64,
}

impl Session {
    pub fn new(theme: Theme) -> Self {
        let engine = FairMutex::new(Engine::new(theme));
        Self {
            shared: Arc::new(Shared { engine, dirty: AtomicBool::new(false) }),
            rows: RefCell::default(),
            pane: PaneState::default(),
            writer: Writer::default(),
            stream: None,
            refused: false,
            epoch: 0,
            attached_once: false,
            was_running: false,
            mounted: false,
            sent: None,
            resize_tick: 0,
            used: 0,
        }
    }
}

pub fn get<'a>(app: &'a App, key: &Key) -> Option<&'a Session> {
    app.get::<Terminals>().sessions.get(key)
}

pub fn get_mut<'a>(app: &'a mut App, key: &Key) -> Option<&'a mut Session> {
    app.get_mut::<Terminals>().sessions.get_mut(key)
}

pub fn theme(app: &App) -> Theme {
    let c = &app.colors;
    Theme {
        text: c.text,
        background: c.terminal,
        cursor: c.terminal_cursor,
        selection: c.terminal_selection,
        found: c.accent,
        link: c.link,
    }
}

pub fn mount(app: &mut App, key: &Key) {
    let theme = theme(app);
    let terminals = app.get_mut::<Terminals>();
    terminals.clock += 1;
    let clock = terminals.clock;
    let session = terminals.sessions.entry(key.clone()).or_insert_with(|| Session::new(theme));
    session.mounted = true;
    session.used = clock;
}

pub fn unmount(app: &mut App, key: &Key) {
    let Some(session) = get_mut(app, key) else { return };
    session.mounted = false;
    session.refused = false;
    let epoch = session.epoch;
    let key = key.clone();
    after(app, DETACH_DELAY, move |app, _| {
        let Some(session) = get_mut(app, &key) else { return };
        if session.mounted || session.epoch != epoch {
            return;
        }
        // The shell takes the size of whoever watches it, so a hidden view must let go.
        session.stream = None;
        session.sent = None;
        session.epoch += 1;
        let terminals = app.get_mut::<Terminals>();
        let mut hidden: Vec<(u64, Key)> = terminals
            .sessions
            .iter()
            .filter(|(_, session)| !session.mounted)
            .map(|(key, session)| (session.used, key.clone()))
            .collect();
        hidden.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (_, key) in hidden.into_iter().skip(KEPT) {
            terminals.sessions.remove(&key);
        }
    });
}

/// The pane has room for this many cells. The first call attaches.
pub fn fit(app: &mut App, key: &Key, size: Size, cell: (u16, u16)) {
    let Some(session) = get_mut(app, key) else { return };
    {
        let mut engine = session.shared.engine.lock();
        engine.cell = cell;
        if engine.room() != size {
            engine.fit(size);
        }
    }
    if session.stream.is_none() {
        if !session.refused {
            attach(app, key);
        }
        return;
    }
    if session.sent == Some(size) {
        return;
    }
    session.resize_tick += 1;
    let tick = session.resize_tick;
    let key = key.clone();
    after(app, RESIZE_QUIET, move |app, _| {
        let Some(session) = get_mut(app, &key).filter(|s| s.resize_tick == tick) else { return };
        let room = session.shared.engine.lock().room();
        if session.stream.is_none() || session.sent == Some(room) {
            return;
        }
        session.sent = Some(room);
        let mut payload = key.payload();
        payload["cols"] = json!(room.cols);
        payload["rows"] = json!(room.rows);
        let for_reply = key.clone();
        app.call(&key.thread.environment, "terminal.resize", payload, move |app, _, result| {
            // The next change of size, or the next attach, sends it again.
            if result.is_err()
                && let Some(session) = get_mut(app, &for_reply)
            {
                session.sent = None;
            }
        });
    });
}

/// The folder a thread's shells start in and the variables they get.
fn launch(app: &App, thread: &ThreadRef) -> Option<Value> {
    let store = app.try_get::<Store>()?;
    let found = store.thread(thread)?;
    let project = store.project(&thread.environment, &found.project_id)?;
    let root = &project.workspace_root;
    let mut env = json!({ "T3CODE_PROJECT_ROOT": root });
    if let Some(worktree) = &found.worktree_path {
        env["T3CODE_WORKTREE_PATH"] = json!(worktree);
    }
    let cwd = found.worktree_path.as_ref().unwrap_or(root);
    Some(json!({ "cwd": cwd, "worktreePath": found.worktree_path, "env": env }))
}

pub fn cwd(app: &App, thread: &ThreadRef) -> Option<String> {
    launch(app, thread)?.get("cwd")?.as_str().map(str::to_owned)
}

pub fn attach(app: &mut App, key: &Key) {
    let (Some(environment), Some(handle)) =
        (app.environments.get(&key.thread.environment), app.handle.clone())
    else {
        return;
    };
    let client = environment.client.clone();
    let mut payload = key.payload();
    if let Some(Value::Object(launch)) = launch(app, &key.thread) {
        payload.as_object_mut().expect("the payload is an object").extend(launch);
    }
    let theme = theme(app);
    let Some(session) = get_mut(app, key).filter(|session| session.mounted) else { return };
    let mut engine = session.shared.engine.lock();
    engine.theme = theme;
    let room = engine.room();
    payload["cols"] = json!(room.cols);
    payload["rows"] = json!(room.rows);
    payload["maxHistoryBytes"] = json!(HISTORY_BYTES);
    payload["supportsSnapshotSequenceState"] = json!(true);
    if session.attached_once {
        payload["resume"] = json!(true);
    } else {
        // Opening a terminal whose shell has ended starts a new one.
        payload["restartIfNotRunning"] = json!(true);
    }
    if let Some((generation, sequence)) = engine.cursor() {
        payload["sessionGeneration"] = json!(generation);
        payload["afterSequence"] = json!(sequence);
    }
    drop(engine);
    session.sent = Some(room);
    session.epoch += 1;
    let link = Link {
        shared: Arc::clone(&session.shared),
        client: client.clone(),
        handle,
        key: key.clone(),
        epoch: session.epoch,
    };
    session.stream =
        Some(client.subscribe("terminal.attach", payload, move |event| link.receive(event)));
}

/// The connection is back or gone.
pub fn reconnect(app: &mut App, environment: &str, connected: bool) {
    let terminals = app.get_mut::<Terminals>();
    let keys: Vec<Key> = terminals
        .sessions
        .iter_mut()
        .filter(|(key, _)| &*key.thread.environment == environment)
        .map(|(key, session)| {
            session.stream = None;
            session.refused = false;
            session.writer = Writer::default();
            key.clone()
        })
        .collect();
    if connected {
        keys.iter().for_each(|key| attach(app, key));
    }
}

/// Why the server would not open a terminal. It sends these errors as fields, without their words.
fn refusal(error: &RpcError) -> String {
    let RpcError::Failed(value) = error else { return error.to_string() };
    let field = |name| value.get(name).and_then(Value::as_str);
    match (field("_tag"), field("cwd")) {
        (Some("TerminalCwdNotFoundError"), Some(cwd)) => format!(
            "Terminal folder does not exist: {cwd}. Restore the folder at this path before retrying."
        ),
        (Some("TerminalCwdNotDirectoryError"), Some(cwd)) => {
            format!("Terminal cwd is not a directory: {cwd}")
        }
        (Some("TerminalCwdStatError"), Some(cwd)) => {
            format!("Failed to access terminal cwd: {cwd}")
        }
        _ => error.to_string(),
    }
}

/// What the UI has to act on, besides drawing.
enum Notice {
    Running,
    Exited,
    Bell,
    Copy(String),
    Failed(String),
}

/// The stream's end of an attached terminal. Runs on the connection's thread.
struct Link {
    shared: Arc<Shared>,
    client: t3_rpc::Client,
    handle: AppHandle<App>,
    key: Key,
    epoch: u64,
}

impl Link {
    fn receive(&self, event: StreamEvent) {
        match event {
            StreamEvent::Values(values) => values.iter().for_each(|value| self.apply(value)),
            StreamEvent::End(Err(error)) => {
                if !matches!(error, RpcError::Disconnected(_)) {
                    self.notify(Notice::Failed(refusal(&error)));
                }
            }
            StreamEvent::End(Ok(())) => {}
        }
        if !self.shared.dirty.swap(true, Ordering::AcqRel) {
            let key = self.key.clone();
            self.handle.update(move |app: &mut App, tx: &mut Tx| changed(app, tx, &key));
        }
    }

    fn apply(&self, event: &Value) {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        match kind {
            "snapshot" | "restarted" => {
                let Some(snapshot) = event.get("snapshot") else { return };
                let history = self.shared.engine.lock().begin(snapshot);
                // The questions in the history were answered when they were asked.
                self.shared.advance(history.as_bytes());
                match snapshot.get("status").and_then(Value::as_str) {
                    Some("running" | "starting") => self.notify(Notice::Running),
                    Some("exited") => self.notify(Notice::Exited),
                    _ => {}
                }
                if let Some(error) = snapshot.get("error").and_then(Value::as_str) {
                    self.shared.say(error);
                }
            }
            "output" => {
                let Some(data) = event.get("data").and_then(Value::as_str) else { return };
                let data = {
                    let mut engine = self.shared.engine.lock();
                    if !engine.accept(event.get("sequence").and_then(Value::as_u64)) {
                        return;
                    }
                    engine.uncut(data)
                };
                self.act(self.shared.advance(data.as_bytes()));
            }
            "activity" => self.shared.engine.lock().share(event),
            "cleared" => {
                self.shared.engine.lock().reset();
                if let Some(rest) = event.get("pendingControlSequence").and_then(Value::as_str) {
                    self.shared.advance(rest.as_bytes());
                }
            }
            "error" => {
                if let Some(message) = event.get("message").and_then(Value::as_str) {
                    self.shared.say(message);
                }
            }
            "exited" | "closed" => self.notify(Notice::Exited),
            _ => {}
        }
    }

    fn act(&self, effects: Effects) {
        if !effects.reply.is_empty() {
            let mut payload = self.key.payload();
            payload["data"] = json!(effects.reply);
            payload["reply"] = json!(true);
            self.client.call("terminal.write", payload, |_| {});
        }
        if effects.bell {
            self.notify(Notice::Bell);
        }
        if let Some(text) = effects.copy {
            self.notify(Notice::Copy(text));
        }
    }

    fn notify(&self, notice: Notice) {
        let (key, epoch) = (self.key.clone(), self.epoch);
        self.handle.update(move |app: &mut App, tx: &mut Tx| {
            if get(app, &key).is_some_and(|session| session.epoch == epoch) {
                notice.act(app, tx, &key);
            }
        });
    }
}

impl Notice {
    fn act(self, app: &mut App, tx: &mut Tx, key: &Key) {
        let Some(session) = get_mut(app, key) else { return };
        match self {
            Self::Running => {
                session.attached_once = true;
                session.was_running = true;
                writer::pump(app, key);
            }
            Self::Exited if session.was_running => {
                session.was_running = false;
                actions::close(app, tx, key);
            }
            Self::Exited => {
                let message = t(app, "Process exited", &[]);
                if let Some(session) = get(app, key) {
                    session.shared.say(&message);
                }
            }
            Self::Bell => actions::bell(app, tx, key),
            Self::Copy(text) => t3_ui::copy(tx, text),
            Self::Failed(message) => {
                session.stream = None;
                session.refused = true;
                session.shared.say(&message);
            }
        }
    }
}

/// New output is about to be drawn.
fn changed(app: &mut App, _tx: &mut Tx, key: &Key) {
    find::refresh_soon(app, key);
    let Some(session) = get_mut(app, key) else { return };
    // The cells it marked may have moved. The next pointer move or click finds it again.
    session.pane.link = None;
    let Some(until) = session.shared.engine.lock().held_until() else { return };
    let key = key.clone();
    after(app, until.saturating_duration_since(Instant::now()), move |app, _| {
        let Some(session) = get(app, &key) else { return };
        let mut engine = session.shared.engine.lock();
        if engine.held_until().is_some_and(|until| until <= Instant::now()) {
            engine.release();
        }
    });
}
