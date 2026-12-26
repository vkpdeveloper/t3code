//! Keeps one environment's socket open. A thread per environment connects, waits for the socket to
//! end, and connects again on the current client's schedule.

use std::net::{IpAddr, UdpSocket};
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

const NETWORK_INTERVAL: Duration = Duration::from_secs(4);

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
    fn open(&mut self, on_close: OnClose, events: &mut ConnectionEvents) -> Result<Link, Failure>;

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
    Probed(u64, Instant),
    HostAnswered(Instant, Duration),
    Ready,
    End(Sender<()>),
}

/// Asking the OS which address it would use sends no packets. Check both default routes.
fn local_addresses() -> [Option<IpAddr>; 2] {
    let source = |bind: &str, destination: &str| {
        let socket = UdpSocket::bind(bind).ok()?;
        socket.connect(destination).ok()?;
        Some(socket.local_addr().ok()?.ip())
    };
    [source("0.0.0.0:0", "192.0.2.1:80"), source("[::]:0", "[2001:db8::1]:80")]
}

/// Waits for a connection attempt, a change of network or a request from the app.
pub struct ConnectionEvents {
    inbox: Receiver<Signal>,
    signals: Sender<Signal>,
    interrupted: Option<Signal>,
    opened: u64,
    network: Option<([Option<IpAddr>; 2], Instant)>,
}

impl ConnectionEvents {
    fn recv(&mut self, until: Option<Instant>) -> Result<Signal, RecvTimeoutError> {
        if let Some(signal) = self.interrupted.take() {
            return Ok(signal);
        }
        loop {
            let now = Instant::now();
            let (previous, next) =
                self.network.get_or_insert_with(|| (local_addresses(), now + NETWORK_INTERVAL));
            if now >= *next {
                *next = now + NETWORK_INTERVAL;
                let addresses = local_addresses();
                if *previous != addresses {
                    *previous = addresses;
                    return Ok(Signal::Check);
                }
            }
            let deadline = until.map_or(*next, |at| at.min(*next));
            match self.inbox.recv_timeout(deadline.saturating_duration_since(now)) {
                Err(RecvTimeoutError::Timeout) if Some(deadline) != until => continue,
                result => return result,
            }
        }
    }

    /// The HTTP worker owns only this try. A late result drops with its socket.
    pub fn within<T: Send + 'static>(
        &mut self,
        limit: Duration,
        open: impl FnOnce() -> Result<T, Failure> + Send + 'static,
    ) -> Result<T, Failure> {
        let (done, result) = channel();
        let signals = self.signals.clone();
        std::thread::spawn(move || {
            if done.send(open()).is_ok() {
                let _ = signals.send(Signal::Ready);
            }
        });
        let deadline = Instant::now() + limit;
        while let Ok(signal) = self.recv(Some(deadline)) {
            match signal {
                Signal::Closed(of) if of == self.opened => {
                    return Err(Failure::transient("The machine did not answer."));
                }
                Signal::Ready => {
                    if let Ok(reply) = result.try_recv() {
                        return reply;
                    }
                }
                Signal::Retry | Signal::Check | Signal::Enable(false) | Signal::End(_) => {
                    self.interrupted = Some(signal);
                    return Err(Failure::transient("The machine did not answer."));
                }
                _ => {}
            }
        }
        Err(Failure::transient("The machine did not answer.").with_detail("timed out"))
    }
}

#[derive(Clone, Copy)]
struct Probe {
    start: Instant,
    deadline: Instant,
    check_host: Option<Instant>,
    frames: u64,
}

fn silence_limit(round_trip: Duration) -> Duration {
    (Duration::from_secs(1) + 5 * round_trip).min(Duration::from_millis(2500))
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
            events: ConnectionEvents {
                signals: signals.clone(),
                inbox,
                opened: 0,
                interrupted: None,
                network: None,
            },
            report: Arc::new(report),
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
    events: ConnectionEvents,
    report: Arc<dyn Fn(Update) + Send + Sync>,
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
            self.events.opened += 1;
            let (signals, opened) = (self.events.signals.clone(), self.events.opened);
            let on_close = Box::new(move |_: String| {
                let _ = signals.send(Signal::Closed(opened));
            });
            let wait = match self.connector.open(on_close, &mut self.events) {
                Ok(link) => match self.hold(link) {
                    Held::Dropped(delay) => Some(delay),
                    Held::TurnedOff => continue,
                    Held::Ended(done) => break done,
                },
                Err(_) if self.events.interrupted.is_some() => Some(Duration::ZERO),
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
        while let Ok(signal) = self.events.inbox.try_recv() {
            match signal {
                Signal::Enable(false) => {
                    self.turn_off();
                    return Held::TurnedOff;
                }
                Signal::End(done) => return Held::Ended(done),
                Signal::Closed(of) if of == self.events.opened => {
                    return Held::Dropped(self.dropped(false));
                }
                _ => {}
            }
        }
        let (id, client) = (link.id.clone(), link.environment.client.clone());
        let base = link.environment.http_base.clone();
        let since = Instant::now();
        (self.last_failure, self.approvals) = (None, 0);
        (self.report)(Update::Connected(link));
        self.status(Phase::Connected, None);
        let mut probe = None::<Probe>;
        let held = loop {
            match self.events.recv(probe.map(|p| p.check_host.unwrap_or(p.deadline))) {
                Ok(Signal::Closed(of)) if of == self.events.opened => {
                    break Held::Dropped(self.dropped(since.elapsed() >= STABLE));
                }
                Ok(Signal::Probed(of, at))
                    if of == self.events.opened && probe.is_some_and(|p| p.start == at) =>
                {
                    probe = None
                }
                Ok(Signal::HostAnswered(at, elapsed)) => {
                    if let Some(p) = &mut probe
                        && p.start == at
                    {
                        p.deadline = at + silence_limit(elapsed);
                    }
                }
                Ok(asked @ (Signal::Retry | Signal::Check)) => {
                    let quick = matches!(asked, Signal::Check);
                    let limit = if quick { QUICK_PROBE_LIMIT } else { PROBE_LIMIT };
                    let at = Instant::now();
                    if probe.is_some_and(|p| p.deadline <= at + limit) {
                        continue;
                    }
                    probe = Some(Probe {
                        start: at,
                        deadline: at + limit,
                        // Most sockets answer without a separate HTTP request.
                        check_host: quick.then(|| at + Duration::from_millis(200)),
                        frames: client.frames_received(),
                    });
                    let (signals, opened) = (self.events.signals.clone(), self.events.opened);
                    // Any answer shows the socket works, an error as well.
                    client.call("server.probe", json!({}), move |_| {
                        let _ = signals.send(Signal::Probed(opened, at));
                    });
                }
                Ok(Signal::Enable(false)) => {
                    self.turn_off();
                    break Held::TurnedOff;
                }
                Ok(Signal::End(done)) => break Held::Ended(done),
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {
                    let Some(mut p) = probe.take() else { continue };
                    if client.frames_received() != p.frames {
                        continue;
                    }
                    if p.check_host.take().is_some() && Instant::now() < p.deadline {
                        let signals = self.events.signals.clone();
                        let host = base.clone();
                        std::thread::spawn(move || {
                            let sent = Instant::now();
                            if crate::http::answers(&host, QUICK_PROBE_LIMIT) {
                                let _ = signals.send(Signal::HostAnswered(p.start, sent.elapsed()));
                            }
                        });
                        probe = Some(p);
                        continue;
                    }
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
                None => self.events.inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(at) => self.events.recv(Some(at)),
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

    #[test]
    fn a_wake_replaces_a_hanging_open_before_it_answers() {
        struct Hangs(Sender<Sender<()>>);
        impl Connector for Hangs {
            fn open(&mut self, _: OnClose, events: &mut ConnectionEvents) -> Result<Link, Failure> {
                let started = self.0.clone();
                events.within(Duration::from_secs(15), move || {
                    let (release, wait) = channel();
                    started.send(release).unwrap();
                    let _ = wait.recv();
                    Err(Failure::blocked(Blocked::Authentication, "late failure"))
                })
            }
        }
        let (started, attempts) = channel();
        let connection = Connection::start(Box::new(Hangs(started)), true, |_| {});
        let first = attempts.recv().unwrap();
        connection.check();
        let second = attempts.recv_timeout(Duration::from_secs(2)).unwrap();
        first.send(()).unwrap();
        connection.end().recv_timeout(Duration::from_secs(2)).unwrap();
        drop(second);
    }

    #[test]
    fn silence_allows_for_a_lost_packet_and_host_latency() {
        assert_eq!(silence_limit(Duration::from_millis(20)), Duration::from_millis(1100));
        assert_eq!(silence_limit(Duration::from_secs(1)), Duration::from_millis(2500));
    }

    #[test]
    fn a_route_change_wakes_once_without_an_app_signal() {
        let (signals, inbox) = channel();
        let mut events = ConnectionEvents {
            signals,
            inbox,
            opened: 0,
            interrupted: None,
            network: Some(([Some(std::net::Ipv4Addr::LOCALHOST.into()), None], Instant::now())),
        };
        assert!(matches!(events.recv(Some(Instant::now())), Ok(Signal::Check)));
        assert!(matches!(events.recv(Some(Instant::now())), Err(RecvTimeoutError::Timeout)));
    }

    struct Refuses(Vec<Failure>, Sender<&'static str>);

    impl Connector for Refuses {
        fn open(&mut self, _: OnClose, _: &mut ConnectionEvents) -> Result<Link, Failure> {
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
