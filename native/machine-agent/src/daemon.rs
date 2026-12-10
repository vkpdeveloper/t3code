//! `run`: one sampler thread, two slow-reading threads, and one pair of threads per attached
//! client, all serving a unix socket only this user can open.

use crate::actions;
use crate::paths;
use crate::protocol::{
    AGENT_VERSION, Command, Config, Hello, Outgoing, PROTOCOL_VERSION, RefreshKind, Slow, encode,
};
use crate::sampler::{SAMPLE_INTERVAL, Sampler};
use crate::slow;
use host_metrics::{linux, unix_time_ms};
use std::fs::{self, DirBuilder, File};
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const MIN_INTERVAL_MS: u64 = 2_000;
const SERVICES_INTERVAL: Duration = Duration::from_secs(30);
// Walking worktrees took 14 s of CPU on a dev box full of node_modules; the detail view asks
// for a fresh scan when it opens, so the background one is rare and skips startup.
const WORKTREES_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const UPDATES_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
// Worktree walks wait while runnable work already queues for the CPU.
const SEVERE_CPU_PRESSURE: f64 = 60.0;

#[derive(Default)]
struct State {
    snapshot_seq: u64,
    snapshot: Arc<str>,
    slow_seq: u64,
    slow: Slow,
    slow_line: Arc<str>,
}

struct Shared {
    hello: Hello,
    sampler: Mutex<Sampler>,
    state: Mutex<State>,
    changed: Condvar,
    config: Mutex<Config>,
    refresh_services: Mutex<Sender<()>>,
    refresh_heavy: Mutex<Sender<RefreshKind>>,
}

impl Shared {
    fn update_slow(&self, update: impl FnOnce(&mut Slow)) {
        let mut state = self.state.lock().expect("state lock");
        update(&mut state.slow);
        let line: Arc<str> = encode(&Outgoing::Slow(&state.slow)).into();
        if line != state.slow_line {
            state.slow_line = line;
            state.slow_seq += 1;
            self.changed.notify_all();
        }
    }

    fn worktree_roots(&self) -> Vec<PathBuf> {
        let configured = self
            .config
            .lock()
            .expect("config lock")
            .worktree_roots
            .clone();
        if configured.is_empty() {
            slow::default_worktree_roots()
        } else {
            configured.into_iter().map(PathBuf::from).collect()
        }
    }
}

fn hello(sampler: &Sampler) -> Hello {
    use sysinfo::System;
    let os_name = if cfg!(target_os = "macos") {
        System::os_version().map(|version| format!("macOS {version}"))
    } else {
        fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|text| linux::parse_os_release_name(&text))
    };
    Hello {
        agent_version: AGENT_VERSION,
        protocol_version: PROTOCOL_VERSION,
        os: std::env::consts::OS,
        os_name,
        kernel: System::kernel_version(),
        arch: std::env::consts::ARCH,
        hostname: System::host_name(),
        capabilities: sampler.capabilities(),
    }
}

fn private_dir(path: &Path) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(path)
}

fn read_config() -> Config {
    fs::read_to_string(paths::config_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn run() -> io::Result<()> {
    private_dir(&paths::state_dir())?;
    let lock = File::create(paths::lock_path())?;
    if lock.try_lock().is_err() {
        // A clean exit, so the service manager does not keep retrying while another one runs.
        eprintln!("t3-machine-agent is already running.");
        return Ok(());
    }
    let socket = paths::socket_path();
    if let Some(parent) = socket.parent() {
        private_dir(parent)?;
    }
    // Holding the lock means any socket file left behind belongs to a daemon that died.
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;

    let sampler = Sampler::new();
    let (services_tx, services_rx) = mpsc::channel();
    let (heavy_tx, heavy_rx) = mpsc::channel();
    let shared = Arc::new(Shared {
        hello: hello(&sampler),
        sampler: Mutex::new(sampler),
        state: Mutex::new(State::default()),
        changed: Condvar::new(),
        config: Mutex::new(read_config()),
        refresh_services: Mutex::new(services_tx),
        refresh_heavy: Mutex::new(heavy_tx),
    });
    // CPU use is a difference of two readings, so the first snapshot waits one interval.
    thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(500)));
    sample_once(&shared);
    spawn_named("sampler", {
        let shared = shared.clone();
        move || sample_loop(&shared)
    });
    spawn_named("services", {
        let shared = shared.clone();
        move || services_loop(&shared, services_rx)
    });
    spawn_named("worktrees", {
        let shared = shared.clone();
        move || heavy_loop(&shared, heavy_rx)
    });

    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let shared = shared.clone();
        spawn_named("client", move || {
            let _ = serve(&shared, stream);
        });
    }
    drop(lock);
    Ok(())
}

fn spawn_named(name: &str, body: impl FnOnce() + Send + 'static) {
    thread::Builder::new()
        .name(name.into())
        .spawn(body)
        .expect("spawn agent thread");
}

fn sample_once(shared: &Shared) {
    let snapshot = shared.sampler.lock().expect("sampler lock").sample();
    let line: Arc<str> = encode(&Outgoing::Snapshot(&snapshot)).into();
    let mut state = shared.state.lock().expect("state lock");
    state.snapshot = line;
    state.snapshot_seq += 1;
    shared.changed.notify_all();
}

fn sample_loop(shared: &Shared) {
    let mut next = Instant::now() + SAMPLE_INTERVAL;
    loop {
        thread::sleep(next.saturating_duration_since(Instant::now()));
        next += SAMPLE_INTERVAL;
        // A suspended laptop wakes far behind; resume the cadence instead of catching up.
        if next < Instant::now() {
            next = Instant::now() + SAMPLE_INTERVAL;
        }
        sample_once(shared);
    }
}

fn services_loop(shared: &Shared, refresh: Receiver<()>) {
    loop {
        let watched = shared
            .config
            .lock()
            .expect("config lock")
            .watched_services
            .clone();
        let services = slow::services(&watched);
        let containers = slow::containers();
        let dev_servers = slow::dev_servers();
        shared.update_slow(|slow| {
            slow.services = services;
            slow.containers = containers;
            slow.dev_servers = dev_servers;
        });
        match refresh.recv_timeout(SERVICES_INTERVAL) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn heavy_loop(shared: &Shared, refresh: Receiver<RefreshKind>) {
    let mut updates_at: Option<Instant> = None;
    let mut worktrees_at = Some(Instant::now());
    let mut asked: Option<RefreshKind> = None;
    loop {
        let due = |at: Option<Instant>, every: Duration| at.is_none_or(|at| at.elapsed() >= every);
        if asked == Some(RefreshKind::Updates) || due(updates_at, UPDATES_INTERVAL) {
            let pending = slow::pending_updates();
            shared.update_slow(|slow| slow.pending_updates = pending);
            updates_at = Some(Instant::now());
        }
        let cpu_busy = linux::read_psi(Path::new("/"), "cpu")
            .and_then(|psi| psi.some_avg60)
            .is_some_and(|some| some >= SEVERE_CPU_PRESSURE);
        if asked == Some(RefreshKind::Worktrees)
            || (due(worktrees_at, WORKTREES_INTERVAL) && !cpu_busy)
        {
            let (worktrees, caches) = slow::scan_worktrees(&shared.worktree_roots());
            shared.update_slow(|slow| {
                slow.worktrees = Some(worktrees);
                slow.caches = Some(caches);
                slow.worktrees_scanned_at = Some(unix_time_ms());
            });
            worktrees_at = Some(Instant::now());
        }
        asked = match refresh.recv_timeout(Duration::from_secs(60)) {
            Ok(kind) => Some(kind),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
    }
}

struct Client {
    writer: Mutex<UnixStream>,
    closed: AtomicBool,
    interval_ms: AtomicU64,
}

impl Client {
    fn send(&self, line: &str) -> bool {
        let ok = self
            .writer
            .lock()
            .expect("writer lock")
            .write_all(line.as_bytes())
            .is_ok();
        if !ok {
            self.closed.store(true, Ordering::Relaxed);
        }
        ok
    }
}

fn serve(shared: &Arc<Shared>, stream: UnixStream) -> io::Result<()> {
    let client = Arc::new(Client {
        writer: Mutex::new(stream.try_clone()?),
        closed: AtomicBool::new(false),
        interval_ms: AtomicU64::new(SAMPLE_INTERVAL.as_millis() as u64),
    });
    client.send(&encode(&Outgoing::Hello(&shared.hello)));
    {
        let shared = shared.clone();
        let client = client.clone();
        spawn_named("client-reader", move || {
            for line in BufReader::new(stream).lines() {
                let Ok(line) = line else { break };
                if line.trim().is_empty() {
                    continue;
                }
                handle(&shared, &client, &line);
            }
            client.closed.store(true, Ordering::Relaxed);
            // Wake the writer so it notices.
            let _guard = shared.state.lock();
            shared.changed.notify_all();
        });
    }

    let mut sent_snapshot = 0;
    let mut sent_slow = 0;
    let mut sent_at: Option<Instant> = None;
    loop {
        let (snapshot, slow) = {
            let mut state = shared.state.lock().expect("state lock");
            while !client.closed.load(Ordering::Relaxed)
                && state.snapshot_seq == sent_snapshot
                && state.slow_seq == sent_slow
            {
                state = shared
                    .changed
                    .wait_timeout(state, Duration::from_secs(30))
                    .expect("state lock")
                    .0;
            }
            if client.closed.load(Ordering::Relaxed) {
                return Ok(());
            }
            let interval = Duration::from_millis(client.interval_ms.load(Ordering::Relaxed));
            // Half a second of slack so a 5 s subscriber does not skip every other sample.
            let due =
                sent_at.is_none_or(|at| at.elapsed() + Duration::from_millis(500) >= interval);
            let snapshot = (state.snapshot_seq != sent_snapshot && due).then(|| {
                sent_snapshot = state.snapshot_seq;
                state.snapshot.clone()
            });
            // A skipped sample still counts as seen, or the wait above would spin.
            sent_snapshot = state.snapshot_seq;
            let slow = (state.slow_seq != sent_slow).then(|| {
                sent_slow = state.slow_seq;
                state.slow_line.clone()
            });
            (snapshot, slow)
        };
        if let Some(snapshot) = snapshot {
            sent_at = Some(Instant::now());
            if !client.send(&snapshot) {
                return Ok(());
            }
        }
        if let Some(slow) = slow
            && !client.send(&slow)
        {
            return Ok(());
        }
    }
}

fn handle(shared: &Shared, client: &Client, line: &str) {
    let command = match serde_json::from_str::<Command>(line) {
        Ok(command) => command,
        Err(error) => {
            let request_id = serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .and_then(|value| value["requestId"].as_str().map(String::from));
            client.send(&encode(&Outgoing::Error {
                request_id: request_id.as_deref(),
                message: &format!("Unknown command: {error}"),
            }));
            return;
        }
    };
    let reply = |request_id: &str, result: Result<(), String>| {
        client.send(&match result {
            Ok(()) => encode(&Outgoing::Done { request_id }),
            Err(message) => encode(&Outgoing::Error {
                request_id: Some(request_id),
                message: &message,
            }),
        });
    };
    match command {
        Command::Subscribe { interval_ms } => {
            client
                .interval_ms
                .store(interval_ms.max(MIN_INTERVAL_MS), Ordering::Relaxed);
        }
        Command::ReadHistory {
            request_id,
            window_ms,
        } => {
            let points = shared
                .sampler
                .lock()
                .expect("sampler lock")
                .history(window_ms);
            client.send(&encode(&Outgoing::History {
                request_id: &request_id,
                points: &points,
            }));
        }
        Command::Refresh { request_id, what } => {
            let _ = shared
                .refresh_heavy
                .lock()
                .expect("refresh lock")
                .send(what);
            reply(&request_id, Ok(()));
        }
        Command::Configure {
            worktree_roots,
            watched_services,
        } => {
            let config = Config {
                worktree_roots,
                watched_services,
            };
            let changed = {
                let mut current = shared.config.lock().expect("config lock");
                let changed = *current != config;
                *current = config.clone();
                changed
            };
            if changed {
                if let Ok(text) = serde_json::to_string(&config) {
                    let _ = fs::write(paths::config_path(), text);
                }
                let _ = shared
                    .refresh_services
                    .lock()
                    .expect("refresh lock")
                    .send(());
            }
        }
        Command::KillProcess {
            request_id,
            pid,
            start_time_ms,
        } => {
            reply(&request_id, actions::kill_process(pid, start_time_ms));
        }
        Command::DeleteWorktree { request_id, path } => {
            let config = shared.config.lock().expect("config lock").clone();
            let result = actions::delete_worktree(&config, &path);
            if result.is_ok() {
                let _ = shared
                    .refresh_heavy
                    .lock()
                    .expect("refresh lock")
                    .send(RefreshKind::Worktrees);
            }
            reply(&request_id, result);
        }
        Command::CleanTarget { request_id, path } => {
            let config = shared.config.lock().expect("config lock").clone();
            let result = actions::clean_target(&config, &path);
            if result.is_ok() {
                let _ = shared
                    .refresh_heavy
                    .lock()
                    .expect("refresh lock")
                    .send(RefreshKind::Worktrees);
            }
            reply(&request_id, result);
        }
        Command::RestartService { request_id, unit } => {
            let config = shared.config.lock().expect("config lock").clone();
            let result = actions::restart_service(&config, &unit);
            let _ = shared
                .refresh_services
                .lock()
                .expect("refresh lock")
                .send(());
            reply(&request_id, result);
        }
        Command::Shutdown => {
            let _ = fs::remove_file(paths::socket_path());
            std::process::exit(0);
        }
    }
}
