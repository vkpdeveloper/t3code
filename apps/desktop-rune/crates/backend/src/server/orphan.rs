//! Stops a server that outlived the app that started it. Each start leaves a record with both
//! processes' start times, so only that exact server is ever stopped, never a reused PID.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::process::{signal, started_at};
use crate::paths::{Home, write_private};

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    launcher: Identity,
    backend: Identity,
}

#[derive(PartialEq, Serialize, Deserialize)]
struct Identity {
    pid: u32,
    started: String,
}

impl Identity {
    fn of(pid: u32) -> Option<Self> {
        Some(Self { pid, started: started_at(pid)? })
    }

    fn is_running(&self) -> bool {
        started_at(self.pid).as_ref() == Some(&self.started)
    }
}

fn path(home: &Home, instance: &str) -> PathBuf {
    home.state.join("desktop-backend").join(format!("{instance}.json"))
}

pub fn record(home: &Home, instance: &str, backend: u32) -> Option<PathBuf> {
    let launcher = Identity::of(std::process::id())?;
    let record = Record { version: 1, launcher, backend: Identity::of(backend)? };
    let path = path(home, instance);
    write_private(&path, &serde_json::to_vec(&record).ok()?).ok()?;
    Some(path)
}

pub fn forget(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// Stops the server a crashed app left behind and returns its PID.
pub fn reclaim(home: &Home, instance: &str) -> Option<u32> {
    let path = path(home, instance);
    let record: Record = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
    if record.launcher.is_running() {
        return None;
    }
    let backend = record.backend;
    let was_running = backend.is_running();
    if was_running {
        signal(backend.pid, libc::SIGTERM);
        if !ends_within(&backend, Duration::from_secs(5)) && backend.is_running() {
            signal(backend.pid, libc::SIGKILL);
            ends_within(&backend, Duration::from_secs(2));
        }
    }
    forget(&path);
    was_running.then_some(backend.pid)
}

fn ends_within(process: &Identity, limit: Duration) -> bool {
    let start = Instant::now();
    while process.is_running() {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}
