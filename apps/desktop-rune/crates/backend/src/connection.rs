//! Keeps one environment's socket open. A thread per environment connects, waits for the socket to
//! end, and connects again on the current client's schedule.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::json;
use t3_core::{App, Environment, EnvironmentId};

use crate::message::Message;

const FIRST_DELAY_MS: f64 = 1_000.0;
const LAST_DELAY_MS: f64 = 300_000.0;
const QUICK_RECONNECT_MS: f64 = 250.0;
/// A connection that lasted this long starts the ladder over.
const STABLE: Duration = Duration::from_secs(30);
const APPROVAL_POLL: Duration = Duration::from_secs(4);
const APPROVAL_POLLS: u32 = 150;
const PROBE_LIMIT: Duration = Duration::from_secs(15);
/// After sleep or a return to the app a silent socket is more likely dead than slow.
const QUICK_PROBE_LIMIT: Duration = Duration::from_secs(3);

pub type OnClose = Box<dyn FnOnce(String) + Send>;

/// An open connection, ready to go into `app.environments`.
pub struct Link {
    pub id: EnvironmentId,
    pub environment: Environment,
}

/// How one kind of environment is reached. Runs on the connection's own thread and may block.
/// T3 Connect and other routes plug in here through `add_connector`.
pub trait Connector: Send {
    /// Opens a socket. `on_close` must run once when that socket ends.
    fn open(&mut self, on_close: OnClose) -> Result<Link, Failure>;

    /// The connection was turned off or removed, or the app quits.
    fn close(&mut self) {}
}

/// What the user has to change before another try can work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    Authentication,
    Permission,
    Configuration,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    Transient,
    /// The host has not let this device in yet.
    ApprovalPending,
    Blocked(Blocked),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub kind: FailureKind,
    pub message: Message,
    /// The technical cause, for logs and copied details.
    pub detail: Option<String>,
}

impl Failure {
    pub fn transient(message: impl Into<Message>) -> Self {
        Self { kind: FailureKind::Transient, message: message.into(), detail: None }
    }

    pub fn blocked(why: Blocked, message: impl Into<Message>) -> Self {
        Self { kind: FailureKind::Blocked(why), message: message.into(), detail: None }
    }

    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The saved token no longer works.
    pub fn is_sign_in(&self) -> bool {
        self.kind == FailureKind::Blocked(Blocked::Authentication)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Turned off.
    #[default]
    Available,
    Connecting,
    /// Waiting for `retry_at_ms`.
    Reconnecting,
    Connected,
    /// Waiting for the user: only `retry` tries again.
    Blocked,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConnectionStatus {
    pub phase: Phase,
    /// Tries since it was last connected.
    pub attempt: u32,
    pub failure: Option<Failure>,
    /// When the next try starts, in Unix milliseconds.
    pub retry_at_ms: Option<i64>,
}

impl ConnectionStatus {
    /// One line with the reason, as Settings shows it.
    pub fn text(&self, app: &App) -> String {
        self.describe(app, true)
    }

    /// The same without the reason.
    pub fn title(&self, app: &App) -> String {
        self.describe(app, false)
    }

    fn describe(&self, app: &App, with_reason: bool) -> String {
        const STATUS: &str = "connection status";
        let t = |text| t3_prefs::t(app, text, &[]);
        let reason = self.failure.as_ref().map(|failure| failure.message.show(app));
        let because =
            |text, reason: String| t3_prefs::t(app, text, &[("error", reason.as_str().into())]);
        let kind = self.failure.as_ref().map(|failure| failure.kind);
        match self.phase {
            Phase::Available => t3_prefs::t_in(app, STATUS, "Available", &[]),
            Phase::Connected => t3_prefs::t_in(app, STATUS, "Connected", &[]),
            Phase::Connecting | Phase::Reconnecting => match (kind, reason) {
                (Some(FailureKind::ApprovalPending), Some(reason)) if with_reason => reason,
                (Some(FailureKind::ApprovalPending), _) => t("Waiting for approval"),
                (_, Some(reason)) if with_reason => {
                    because("Failed to connect. Reconnecting... Reason: {error}", reason)
                }
                (_, Some(_)) => t("Failed to connect. Reconnecting..."),
                (_, None) if self.phase == Phase::Connecting && self.attempt <= 1 => {
                    t("Connecting...")
                }
                (_, None) => t("Reconnecting..."),
            },
            Phase::Blocked => match reason {
                _ if kind == Some(FailureKind::Blocked(Blocked::Unsupported)) => {
                    t("Client not supported")
                }
                Some(reason) if with_reason => {
                    because("Connection failed. Reason: {error}", reason)
                }
                _ => t("Connection failed"),
            },
        }
    }
}

pub enum Update {
    Status(ConnectionStatus),
    Connected(Link),
    Disconnected(EnvironmentId),
}

enum Signal {
    Retry,
    Check,
    Enable(bool),
    Closed(u64),
    Probed(u64),
    End(Sender<()>),
}

/// Drives one connection. Dropping it closes the socket.
pub struct Connection {
    signals: Sender<Signal>,
}

impl Connection {
    pub fn start(
        connector: Box<dyn Connector>,
        enabled: bool,
        report: impl Fn(Update) + Send + Sync + 'static,
    ) -> Self {
        let (signals, inbox) = channel();
        let worker = Worker {
            connector,
            enabled,
            signals: signals.clone(),
            inbox,
            report: Arc::new(report),
            opened: 0,
            failures: 0,
            approvals: 0,
            last_failure: None,
        };
        std::thread::Builder::new()
            .name("t3-connection".into())
            .spawn(move || worker.run())
            .expect("the system can start a thread");
        Self { signals }
    }

    /// Tries now, with a fresh ladder.
    pub fn retry(&self) {
        let _ = self.signals.send(Signal::Retry);
    }

    /// The computer woke up or the network changed: a waiting try runs now, and an open socket has
    /// to prove it still works.
    pub fn check(&self) {
        let _ = self.signals.send(Signal::Check);
    }

    pub fn enable(&self, enabled: bool) {
        let _ = self.signals.send(Signal::Enable(enabled));
    }

    /// Closes for good. The receiver hears when the connector is closed too.
    pub fn end(&self) -> Receiver<()> {
        let (done, ended) = channel();
        let _ = self.signals.send(Signal::End(done));
        ended
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.end();
    }
}

struct Worker {
    connector: Box<dyn Connector>,
    enabled: bool,
    signals: Sender<Signal>,
    inbox: Receiver<Signal>,
    report: Arc<dyn Fn(Update) + Send + Sync>,
    opened: u64,
    /// Position on the retry ladder.
    failures: u32,
    approvals: u32,
    last_failure: Option<Failure>,
}

/// Why a wait is over.
enum Wake {
    Go,
    Ended(Sender<()>),
}

impl Worker {
    fn run(mut self) {
        let done = loop {
            if !self.enabled {
                self.status(Phase::Available, None);
                match self.wait(None) {
                    Wake::Go => continue,
                    Wake::Ended(done) => break done,
                }
            }
            self.status(Phase::Connecting, None);
            self.opened += 1;
            let (signals, opened) = (self.signals.clone(), self.opened);
            let on_close = Box::new(move |_: String| {
                let _ = signals.send(Signal::Closed(opened));
            });
            let wait = match self.connector.open(on_close) {
                Ok(link) => match self.hold(link) {
                    Held::Dropped(delay) => Some(delay),
                    Held::TurnedOff => continue,
                    Held::Ended(done) => break done,
                },
                Err(failure) => self.failed(failure),
            };
            match self.wait(wait) {
                Wake::Go => {}
                Wake::Ended(done) => break done,
            }
        };
        self.connector.close();
        let _ = done.send(());
    }

    /// Records a failed try and returns how long to wait, or `None` to wait for the user.
    fn failed(&mut self, failure: Failure) -> Option<Duration> {
        let kind = failure.kind;
        self.last_failure = Some(failure);
        self.failures += 1;
        let backoff = retry_delay(self.failures - 1, crate::random::unit());
        let delay = match kind {
            FailureKind::Blocked(_) => {
                self.status(Phase::Blocked, None);
                return None;
            }
            FailureKind::ApprovalPending => {
                self.approvals += 1;
                if self.approvals <= APPROVAL_POLLS {
                    APPROVAL_POLL
                } else {
                    backoff.max(APPROVAL_POLL)
                }
            }
            FailureKind::Transient => backoff,
        };
        self.status(Phase::Reconnecting, Some(delay));
        Some(delay)
    }

    /// Stays with an open socket until it ends.
    fn hold(&mut self, link: Link) -> Held {
        // A stop that arrived while connecting wins over the new socket.
        while let Ok(signal) = self.inbox.try_recv() {
            match signal {
                Signal::Enable(false) => {
                    self.turn_off();
                    return Held::TurnedOff;
                }
                Signal::End(done) => return Held::Ended(done),
                Signal::Closed(of) if of == self.opened => {
                    return Held::Dropped(self.dropped(false));
                }
                _ => {}
            }
        }
        let (id, client) = (link.id.clone(), link.environment.client.clone());
        let since = Instant::now();
        (self.last_failure, self.approvals) = (None, 0);
        (self.report)(Update::Connected(link));
        self.status(Phase::Connected, None);
        let mut probe = None::<Instant>;
        let held = loop {
            let signal = match probe {
                None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(until) => {
                    self.inbox.recv_timeout(until.saturating_duration_since(Instant::now()))
                }
            };
            match signal {
                Ok(Signal::Closed(of)) if of == self.opened => {
                    break Held::Dropped(self.dropped(since.elapsed() >= STABLE));
                }
                Ok(Signal::Probed(of)) if of == self.opened => probe = None,
                Ok(asked @ (Signal::Retry | Signal::Check)) if probe.is_none() => {
                    let quick = matches!(asked, Signal::Check);
                    let limit = if quick { QUICK_PROBE_LIMIT } else { PROBE_LIMIT };
                    probe = Some(Instant::now() + limit);
                    let (signals, opened) = (self.signals.clone(), self.opened);
                    // Any answer shows the socket works, an error as well.
                    client.call("server.probe", json!({}), move |_| {
                        let _ = signals.send(Signal::Probed(opened));
                    });
                }
                Ok(Signal::Enable(false)) => {
                    self.turn_off();
                    break Held::TurnedOff;
                }
                Ok(Signal::End(done)) => break Held::Ended(done),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    break Held::Dropped(self.dropped(since.elapsed() >= STABLE));
                }
                Err(RecvTimeoutError::Disconnected) => break Held::Ended(channel().0),
            }
        };
        drop(client);
        (self.report)(Update::Disconnected(id));
        if let Held::Dropped(delay) = &held {
            self.status(Phase::Reconnecting, Some(*delay));
        }
        held
    }

    /// The first reconnect after a good connection is quick; the ladder still counts it.
    fn dropped(&mut self, was_stable: bool) -> Duration {
        if was_stable {
            self.failures = 0;
        }
        self.failures += 1;
        let random = crate::random::unit();
        match self.failures {
            1 => Duration::from_secs_f64(QUICK_RECONNECT_MS * (0.5 + random / 2.0) / 1_000.0),
            failures => retry_delay(failures - 1, random),
        }
    }

    fn turn_off(&mut self) {
        self.enabled = false;
        self.start_over();
        self.connector.close();
    }

    fn start_over(&mut self) {
        (self.failures, self.approvals, self.last_failure) = (0, 0, None);
    }

    fn wait(&mut self, limit: Option<Duration>) -> Wake {
        let until = limit.map(|limit| Instant::now() + limit);
        loop {
            let signal = match until {
                None => self.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => self.inbox.recv_timeout(at.saturating_duration_since(Instant::now())),
            };
            match signal {
                Ok(Signal::Retry) => {
                    self.start_over();
                    return Wake::Go;
                }
                Ok(Signal::Check) if until.is_some() => return Wake::Go,
                Ok(Signal::Enable(true)) => {
                    self.enabled = true;
                    self.start_over();
                    return Wake::Go;
                }
                Ok(Signal::Enable(false)) if self.enabled => {
                    self.turn_off();
                    return Wake::Go;
                }
                Ok(Signal::End(done)) => return Wake::Ended(done),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => return Wake::Go,
                Err(RecvTimeoutError::Disconnected) => return Wake::Ended(channel().0),
            }
        }
    }

    fn status(&self, phase: Phase, delay: Option<Duration>) {
        let retry_at_ms = delay.map(|delay| t3_prefs::now_ms() + delay.as_millis() as i64);
        (self.report)(Update::Status(ConnectionStatus {
            phase,
            attempt: self.failures + 1,
            failure: self.last_failure.clone(),
            retry_at_ms,
        }));
    }
}

enum Held {
    Dropped(Duration),
    TurnedOff,
    Ended(Sender<()>),
}

/// Doubles from two seconds to five minutes; `random` picks a point in the upper half.
fn retry_delay(failures: u32, random: f64) -> Duration {
    let ceiling = (FIRST_DELAY_MS * 2f64.powi(failures.min(30) as i32 + 1)).min(LAST_DELAY_MS);
    Duration::from_secs_f64((ceiling / 2.0 + ceiling / 2.0 * random) / 1_000.0)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[test]
    fn retries_climb_to_five_minutes() {
        assert_eq!(retry_delay(0, 0.0), Duration::from_secs(1));
        assert_eq!(retry_delay(0, 1.0), Duration::from_secs(2));
        assert_eq!(retry_delay(2, 0.5), Duration::from_secs(6));
        assert_eq!(retry_delay(40, 1.0), Duration::from_secs(300));
    }

    struct Refuses(Vec<Failure>, Sender<&'static str>);

    impl Connector for Refuses {
        fn open(&mut self, _: OnClose) -> Result<Link, Failure> {
            let _ = self.1.send("open");
            Err(self.0.pop().expect("no more tries were expected"))
        }

        fn close(&mut self) {
            let _ = self.1.send("close");
        }
    }

    #[test]
    fn a_blocked_connection_waits_for_the_user() {
        let blocked = || Failure::blocked(Blocked::Authentication, "no");
        let (seen, calls) = channel();
        let phases = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&phases);
        let connector = Box::new(Refuses(vec![blocked(), blocked()], seen));
        let connection = Connection::start(connector, true, move |update| {
            if let Update::Status(status) = update {
                log.lock().unwrap().push((status.phase, status.attempt));
            }
        });
        assert_eq!(calls.recv(), Ok("open"));
        // A wake-up is not a decision, so only the retry may open again.
        connection.check();
        connection.retry();
        assert_eq!(calls.recv(), Ok("open"));
        connection.enable(false);
        assert_eq!(calls.recv(), Ok("close"));
        connection.end().recv().unwrap();
        assert_eq!(calls.recv(), Ok("close"));
        assert!(calls.recv().is_err());
        let expected = [
            (Phase::Connecting, 1),
            (Phase::Blocked, 2),
            (Phase::Connecting, 1),
            (Phase::Blocked, 2),
            (Phase::Available, 1),
        ];
        assert_eq!(*phases.lock().unwrap(), expected);
    }
}
