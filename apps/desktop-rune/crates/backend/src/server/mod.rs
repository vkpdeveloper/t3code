//! Keeps one server process running. A thread owns the process: it starts it, waits for it to
//! answer, starts it again when it ends, and stops it when asked.

pub mod launch;
#[cfg(unix)]
mod orphan;
mod output;
pub mod owner;
pub mod process;

use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use launch::{Launch, Refusal};
use output::Output;

use crate::message::Message;
use crate::paths::Home;

const FIRST_RESTART: Duration = Duration::from_millis(500);
const LAST_RESTART: Duration = Duration::from_secs(10);
/// Restarts without an answer before the user hears about it.
const QUIET_RESTARTS: u32 = 3;
const READY_LIMIT: Duration = Duration::from_secs(180);
const READY_POLL: Duration = Duration::from_millis(100);
const STOP_GRACE: Duration = Duration::from_secs(5);
const KILL_GRACE: Duration = Duration::from_secs(2);
const DRAIN: Duration = Duration::from_secs(1);

const EXIT_INCOMPATIBLE_DATABASE: i32 = 76;
const EXIT_MANAGED_POLICY: i32 = 77;
const EXIT_HOME_IN_USE: i32 = 78;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ServerPhase {
    /// Turned off, or never started.
    #[default]
    Off,
    Starting,
    Ready,
    /// It ended and starts again shortly.
    Restarting,
    /// It needs the user: see the failure.
    Stopped,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerStatus {
    pub phase: ServerPhase,
    pub pid: Option<u32>,
    pub http_base: Option<String>,
    /// Restarts since it last answered.
    pub restarts: u32,
    /// A long database upgrade's progress, as the server words it.
    pub progress: Option<String>,
    pub failure: Option<StartupFailure>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    Startup,
    NotReady,
    ManagedPolicy,
    IncompatibleDatabase,
    HomeInUse,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StartupFailure {
    pub kind: FailureKind,
    pub reason: Message,
    /// The last lines the server wrote.
    pub output: String,
    /// It keeps trying in the background.
    pub retrying: bool,
}

type Prepare = Box<dyn FnMut(&AtomicBool) -> Result<Launch, Refusal> + Send>;
type Report = Arc<dyn Fn(ServerStatus) + Send + Sync>;

pub struct Spec {
    /// "primary", or the id of a WSL server. Names its log and its crash record.
    pub instance: String,
    pub home: Home,
    /// Runs before every start and may block; it stops early when the flag is set.
    pub prepare: Prepare,
    /// A process on this machine that a crash of this app could leave behind.
    pub leaves_orphans: bool,
}

enum Event {
    Exited(u64),
    Ready(u64),
    Slow(u64),
    Progress(u64, Option<String>),
    Restart,
    Stop(Sender<()>),
}

pub struct Server {
    events: Sender<Event>,
    /// Interrupts waits that happen outside the event loop.
    cancelled: Arc<AtomicBool>,
    output: Arc<Mutex<Output>>,
    log: PathBuf,
}

impl Server {
    pub fn start(spec: Spec, report: impl Fn(ServerStatus) + Send + Sync + 'static) -> Self {
        let (events, inbox) = channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let output = Arc::new(Mutex::new(Output::default()));
        let log = log_path(&spec.home, &spec.instance);
        let worker = Worker {
            spec,
            log: log.clone(),
            events: events.clone(),
            inbox,
            cancelled: Arc::clone(&cancelled),
            output: Arc::clone(&output),
            report: Arc::new(report),
            status: ServerStatus::default(),
            run: 0,
            stopping: Vec::new(),
        };
        std::thread::Builder::new()
            .name("t3-server".into())
            .spawn(move || worker.run())
            .expect("the system can start a thread");
        Self { events, cancelled, output, log }
    }

    /// Stops it if it runs and starts it again, without waiting out a backoff.
    pub fn restart(&self) {
        let _ = self.events.send(Event::Restart);
    }

    /// Asks it to stop. The receiver hears when the process is gone.
    pub fn stop(&self) -> Receiver<()> {
        self.cancelled.store(true, Ordering::Relaxed);
        let (done, stopped) = channel();
        // A thread that already ended drops `done`, which wakes the receiver too.
        let _ = self.events.send(Event::Stop(done));
        stopped
    }

    pub fn log(&self) -> &PathBuf {
        &self.log
    }

    /// What the current run printed last.
    pub fn output(&self) -> String {
        self.output.lock().unwrap_or_else(PoisonError::into_inner).tail()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn log_path(home: &Home, instance: &str) -> PathBuf {
    let keep = |c: char| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '-' };
    let name = match instance {
        "primary" => "server-child.log".to_owned(),
        other => format!("server-child-{}.log", other.chars().map(keep).collect::<String>()),
    };
    home.logs().join(name)
}

/// What to do after a run.
enum Next {
    Now,
    After(Duration),
    WhenAsked,
    Never,
}

struct Worker {
    spec: Spec,
    log: PathBuf,
    events: Sender<Event>,
    inbox: Receiver<Event>,
    cancelled: Arc<AtomicBool>,
    output: Arc<Mutex<Output>>,
    report: Report,
    status: ServerStatus,
    run: u64,
    stopping: Vec<Sender<()>>,
}

impl Worker {
    fn run(mut self) {
        #[cfg(unix)]
        if self.spec.leaves_orphans {
            orphan::reclaim(&self.spec.home, &self.spec.instance);
        }
        loop {
            let next = self.run_once();
            let limit = match next {
                Next::Now => continue,
                Next::After(delay) => Some(delay),
                Next::WhenAsked => None,
                Next::Never => break,
            };
            if !self.rest(limit) {
                break;
            }
        }
        self.set(|status| *status = ServerStatus::default());
        for done in self.stopping.drain(..) {
            let _ = done.send(());
        }
    }

    /// Waits for the next start. Returns false when asked to stop.
    fn rest(&mut self, limit: Option<Duration>) -> bool {
        let until = limit.map(|limit| Instant::now() + limit);
        loop {
            let event = match until {
                Some(at) => {
                    match self.inbox.recv_timeout(at.saturating_duration_since(Instant::now())) {
                        Ok(event) => event,
                        Err(RecvTimeoutError::Timeout) => return true,
                        Err(RecvTimeoutError::Disconnected) => return false,
                    }
                }
                None => match self.inbox.recv() {
                    Ok(event) => event,
                    Err(_) => return false,
                },
            };
            match event {
                Event::Restart => {
                    self.status.restarts = 0;
                    return true;
                }
                Event::Stop(done) => {
                    self.stopping.push(done);
                    return false;
                }
                _ => {}
            }
        }
    }

    fn run_once(&mut self) -> Next {
        self.set(|status| {
            status.phase = ServerPhase::Starting;
            (status.pid, status.http_base, status.progress) = (None, None, None);
        });
        let launch = match (self.spec.prepare)(&self.cancelled) {
            Ok(launch) => launch,
            Err(Refusal::HomeInUse(reason)) => return self.home_in_use(reason),
            Err(Refusal::Failed { reason, retry }) => return self.failed(&reason, retry),
        };
        if self.cancelled.load(Ordering::Relaxed) {
            return self.rest_until_stopped();
        }
        self.run += 1;
        let run = self.run;
        let (http_base, secret) = (launch.http_base.clone(), launch.readiness_secret.clone());
        let output = Output::default();
        *self.output.lock().unwrap_or_else(PoisonError::into_inner) = output.clone();
        let mut child = match launch.spawn() {
            Ok(child) => child,
            Err(error) => return self.failed(&error.to_string(), true),
        };
        for (name, stream) in [
            ("stdout", child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>)),
            ("stderr", child.stderr.take().map(|s| Box::new(s) as _)),
        ] {
            let events = self.events.clone();
            if let Some(stream) = stream {
                output.follow(name, stream, move |progress| {
                    let _ = events.send(Event::Progress(run, progress));
                });
            }
        }
        let pid = child.id();
        #[cfg(unix)]
        let record = self
            .spec
            .leaves_orphans
            .then(|| orphan::record(&self.spec.home, &self.spec.instance, pid))
            .flatten();
        let ended = Arc::new(AtomicBool::new(false));
        self.watch_exit(&child, run);
        self.watch_ready(run, http_base.clone(), secret, output.clone(), Arc::clone(&ended));
        self.set(|status| {
            status.pid = Some(pid);
            status.http_base = Some(http_base);
        });

        let next = self.supervise(run, &mut child, &output);
        ended.store(true, Ordering::Relaxed);
        #[cfg(unix)]
        if let Some(record) = record {
            orphan::forget(&record);
        }
        next
    }

    /// Follows one process until it is gone.
    fn supervise(&mut self, run: u64, child: &mut Child, output: &Output) -> Next {
        loop {
            // This worker holds a sender, so the channel cannot close.
            let Ok(event) = self.inbox.recv() else { return Next::Never };
            match event {
                Event::Exited(of) if of == run => {
                    let status = child.wait();
                    output.wait_until_drained(DRAIN);
                    let (code, reason) = match status {
                        Ok(status) => (status.code(), process::exit_reason(status)),
                        Err(error) => (None, error.to_string()),
                    };
                    output.save(
                        &self.log,
                        &self.spec.instance,
                        &format!("pid={} {reason}", child.id()),
                    );
                    return self.exited(code, &reason, output);
                }
                Event::Ready(of) if of == run => self.set(|status| {
                    status.phase = ServerPhase::Ready;
                    (status.restarts, status.failure, status.progress) = (0, None, None);
                }),
                Event::Slow(of) if of == run => {
                    let failure = StartupFailure {
                        kind: FailureKind::NotReady,
                        reason: "The server started but did not become ready in time.".into(),
                        output: output.tail(),
                        retrying: true,
                    };
                    self.set(|status| status.failure = Some(failure));
                }
                Event::Progress(of, progress) if of == run => {
                    self.set(|status| status.progress = progress);
                }
                Event::Restart => {
                    self.end(run, child);
                    self.status.restarts = 0;
                    return Next::Now;
                }
                Event::Stop(done) => {
                    self.stopping.push(done);
                    self.end(run, child);
                    return Next::Never;
                }
                _ => {}
            }
        }
    }

    fn exited(&mut self, code: Option<i32>, reason: &str, output: &Output) -> Next {
        let kind = match code {
            Some(EXIT_HOME_IN_USE) => {
                let home = &self.spec.home;
                let reason = owner::message(&home.base, owner::find(home).as_ref());
                return self.home_in_use(reason);
            }
            Some(EXIT_INCOMPATIBLE_DATABASE) => FailureKind::IncompatibleDatabase,
            Some(EXIT_MANAGED_POLICY) => FailureKind::ManagedPolicy,
            _ => return self.failed_with(reason, true, output.tail()),
        };
        let stop = kind == FailureKind::IncompatibleDatabase;
        let reason = if stop {
            "This version of T3 Code does not support the database’s migration history. Use the build that last wrote to the database or install a compatible update."
        } else {
            "Your organization's managed policy stopped T3 Code from starting. Send the details below to your IT administrator."
        };
        let failure =
            StartupFailure { kind, reason: reason.into(), output: output.tail(), retrying: !stop };
        if stop { self.stopped(failure) } else { self.again(Some(failure)) }
    }

    fn home_in_use(&mut self, reason: Message) -> Next {
        self.stopped(StartupFailure {
            kind: FailureKind::HomeInUse,
            reason,
            output: String::new(),
            retrying: false,
        })
    }

    fn failed(&mut self, reason: &str, retry: bool) -> Next {
        self.failed_with(reason, retry, String::new())
    }

    fn failed_with(&mut self, reason: &str, retry: bool, output: String) -> Next {
        let failure = StartupFailure {
            kind: FailureKind::Startup,
            reason: Message::new("The server could not start ({reason}).").with("reason", reason),
            output,
            retrying: retry,
        };
        if !retry {
            return self.stopped(failure);
        }
        let loud = self.status.restarts >= QUIET_RESTARTS;
        self.again(loud.then_some(failure))
    }

    fn stopped(&mut self, failure: StartupFailure) -> Next {
        self.set(|status| {
            let failure = Some(failure);
            *status = ServerStatus { phase: ServerPhase::Stopped, failure, ..Default::default() };
        });
        Next::WhenAsked
    }

    fn again(&mut self, failure: Option<StartupFailure>) -> Next {
        let delay = restart_delay(self.status.restarts);
        self.set(|status| {
            status.phase = ServerPhase::Restarting;
            (status.pid, status.http_base, status.progress) = (None, None, None);
            status.restarts += 1;
            // A first quiet crash says nothing new about an older failure.
            status.failure = failure.or(status.failure.take());
        });
        Next::After(delay)
    }

    /// Asks the process to end, then makes it.
    fn end(&mut self, run: u64, child: &mut Child) {
        #[cfg(unix)]
        {
            process::signal(child.id(), libc::SIGTERM);
            if !self.exits_within(run, STOP_GRACE) {
                process::signal(child.id(), libc::SIGKILL);
                self.exits_within(run, KILL_GRACE);
            }
        }
        #[cfg(not(unix))]
        {
            let _ = child.kill();
            self.exits_within(run, STOP_GRACE + KILL_GRACE);
        }
        let _ = child.wait();
    }

    fn exits_within(&mut self, run: u64, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        loop {
            match self.inbox.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Event::Exited(of)) if of == run => return true,
                Ok(Event::Stop(done)) => self.stopping.push(done),
                Ok(_) => {}
                Err(_) => return false,
            }
        }
    }

    /// The stop request that interrupted `prepare` is on its way.
    fn rest_until_stopped(&mut self) -> Next {
        while self.rest(None) {}
        Next::Never
    }

    /// Reports the end without collecting the process, so its PID stays its own until the worker
    /// has seen the event.
    #[cfg(unix)]
    fn watch_exit(&self, child: &Child, run: u64) {
        let (events, pid) = (self.events.clone(), child.id());
        std::thread::spawn(move || {
            loop {
                // SAFETY: `waitid` only writes into `info`.
                let result = unsafe {
                    let mut info: libc::siginfo_t = std::mem::zeroed();
                    libc::waitid(libc::P_PID, pid, &mut info, libc::WEXITED | libc::WNOWAIT)
                };
                let interrupted =
                    std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
                if result == 0 || !interrupted {
                    break;
                }
            }
            let _ = events.send(Event::Exited(run));
        });
    }

    #[cfg(windows)]
    fn watch_exit(&self, child: &Child, run: u64) {
        use std::os::windows::io::{AsHandle, AsRawHandle};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn WaitForSingleObject(handle: *mut std::ffi::c_void, milliseconds: u32) -> u32;
        }
        let events = self.events.clone();
        let handle = child.as_handle().try_clone_to_owned();
        std::thread::spawn(move || {
            if let Ok(handle) = handle {
                // SAFETY: the duplicated handle stays open until this thread is done with it.
                unsafe { WaitForSingleObject(handle.as_raw_handle(), u32::MAX) };
            }
            let _ = events.send(Event::Exited(run));
        });
    }

    fn watch_ready(
        &self,
        run: u64,
        http_base: String,
        secret: String,
        output: Output,
        ended: Arc<AtomicBool>,
    ) {
        let events = self.events.clone();
        std::thread::spawn(move || {
            let start = Instant::now();
            let mut slow = false;
            while !ended.load(Ordering::Relaxed) {
                if crate::http::is_ready(&http_base, &secret) {
                    let _ = events.send(Event::Ready(run));
                    return;
                }
                if !slow && start.elapsed() > READY_LIMIT && !output.is_migrating() {
                    slow = true;
                    let _ = events.send(Event::Slow(run));
                }
                std::thread::sleep(READY_POLL);
            }
        });
    }

    fn set(&mut self, change: impl FnOnce(&mut ServerStatus)) {
        let before = self.status.clone();
        change(&mut self.status);
        if self.status != before {
            (self.report)(self.status.clone());
        }
    }
}

fn restart_delay(restarts: u32) -> Duration {
    FIRST_RESTART.saturating_mul(1 << restarts.min(10)).min(LAST_RESTART)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_back_off_to_ten_seconds() {
        let delays = [0, 1, 2, 4, 5, 60].map(|n| restart_delay(n).as_millis());
        assert_eq!(delays, [500, 1_000, 2_000, 8_000, 10_000, 10_000]);
    }
}
