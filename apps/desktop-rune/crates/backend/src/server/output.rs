//! What the server prints. It stays in memory and reaches the log file only when a run fails, as
//! the Electron app does it: the server keeps its own detailed logs beside it.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_CHUNKS: usize = 256;
const TAIL_CHARS: usize = 4_000;
const MAX_FILE: u64 = 10 * 1024 * 1024;
const MAX_BACKUPS: u32 = 10;

struct Chunk {
    stream: &'static str,
    at: OffsetDateTime,
    text: String,
}

#[derive(Default)]
struct Inner {
    chunks: VecDeque<Chunk>,
    bytes: usize,
    open: usize,
    migrating: bool,
    progress: Option<String>,
}

/// One run's output, filled by a thread per stream.
#[derive(Clone, Default)]
pub struct Output(Arc<(Mutex<Inner>, Condvar)>);

impl Output {
    /// Reads until the stream ends. `on_progress` hears the database upgrade's progress lines.
    pub fn follow(
        &self,
        stream: &'static str,
        mut from: impl Read + Send + 'static,
        on_progress: impl Fn(Option<String>) + Send + 'static,
    ) {
        self.lock().open += 1;
        let output = self.clone();
        std::thread::spawn(move || {
            let mut buffer = [0; 8192];
            while let Ok(read @ 1..) = from.read(&mut buffer) {
                let text = String::from_utf8_lossy(&buffer[..read]).into_owned();
                if let Some(progress) = output.push(stream, text) {
                    on_progress(progress);
                }
            }
            output.lock().open -= 1;
            output.0.1.notify_all();
        });
    }

    /// Returns the progress line when it changed.
    fn push(&self, stream: &'static str, text: String) -> Option<Option<String>> {
        let mut inner = self.lock();
        let before = inner.progress.clone();
        for line in text.lines() {
            if line.contains("Migrations ran successfully") {
                (inner.migrating, inner.progress) = (false, None);
            } else if let Some(at) = line.find("Upgrading database") {
                (inner.migrating, inner.progress) = (true, Some(line[at..].trim().to_owned()));
            } else if line.contains("Running database migrations") {
                inner.migrating = true;
            }
        }
        inner.bytes += text.len();
        inner.chunks.push_back(Chunk { stream, at: OffsetDateTime::now_utc(), text });
        while inner.chunks.len() > MAX_CHUNKS || inner.bytes > MAX_BYTES {
            let Some(old) = inner.chunks.pop_front() else { break };
            inner.bytes -= old.text.len();
        }
        (inner.progress != before).then(|| inner.progress.clone())
    }

    pub fn is_migrating(&self) -> bool {
        self.lock().migrating
    }

    /// The last few thousand characters, for people.
    pub fn tail(&self) -> String {
        let inner = self.lock();
        let all: String = inner.chunks.iter().map(|chunk| chunk.text.as_str()).collect();
        let skip = all.chars().count().saturating_sub(TAIL_CHARS);
        strip_ansi(all.chars().skip(skip)).trim().to_owned()
    }

    /// Waits for what the ended process printed last. A grandchild can hold the pipes open.
    pub fn wait_until_drained(&self, limit: Duration) {
        let inner = self.lock();
        let waited = self.0.1.wait_timeout_while(inner, limit, |inner| inner.open > 0);
        drop(waited.unwrap_or_else(PoisonError::into_inner));
    }

    /// Appends the run to the log file in the Electron app's format.
    pub fn save(&self, path: &Path, instance: &str, details: &str) {
        let run = crate::random::hex::<6>();
        let line = |message: &str, level: &str, at: OffsetDateTime, extra: [(&str, &str); 2]| {
            let mut annotations = json!({
                "component": "desktop-backend-child",
                "runId": run,
                "instanceId": instance,
            });
            for (key, value) in extra {
                annotations[key] = value.into();
            }
            let line = json!({
                "message": message,
                "level": level,
                "timestamp": at.format(&Rfc3339).unwrap_or_default(),
                "annotations": annotations,
                "spans": {},
                "fiberId": "#backend-child",
            });
            format!("{line}\n")
        };
        let now = OffsetDateTime::now_utc();
        let start = [("phase", "START"), ("details", details)];
        let mut text = line("backend child process failure output start", "INFO", now, start);
        for chunk in &self.lock().chunks {
            let level = if chunk.stream == "stderr" { "ERROR" } else { "INFO" };
            let body = [("stream", chunk.stream), ("text", chunk.text.as_str())];
            text += &line("backend child process output", level, chunk.at, body);
        }
        let end = [("phase", "END"), ("details", details)];
        text += &line("backend child process failure output end", "INFO", now, end);
        if let Err(error) = append(path, text.as_bytes()) {
            eprintln!("could not write {}: {error}", path.display());
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Moves a full log to `.1`, `.1` to `.2` and so on, then appends.
fn append(path: &Path, text: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        crate::paths::create_private_dir(dir)?;
    }
    let size = std::fs::metadata(path).map_or(0, |file| file.len());
    if size > 0 && size + text.len() as u64 > MAX_FILE {
        let backup = |n: u32| PathBuf::from(format!("{}.{n}", path.display()));
        let _ = std::fs::remove_file(backup(MAX_BACKUPS));
        for n in (1..MAX_BACKUPS).rev() {
            let _ = std::fs::rename(backup(n), backup(n + 1));
        }
        std::fs::rename(path, backup(1))?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(text)
}

fn strip_ansi(text: impl Iterator<Item = char>) -> String {
    let mut out = String::new();
    let mut text = text.peekable();
    while let Some(c) = text.next() {
        if c == '\u{1b}' && text.peek() == Some(&'[') {
            text.next();
            // A sequence ends at its first letter.
            for c in text.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_a_database_upgrade() {
        let output = Output::default();
        assert_eq!(output.push("stdout", "Running database migrations\n".into()), None);
        assert!(output.is_migrating());
        let line = "[12:00] Upgrading database (2 of 5)";
        let progress = Some(Some("Upgrading database (2 of 5)".to_owned()));
        assert_eq!(output.push("stdout", line.into()), progress);
        assert_eq!(output.push("stdout", "Migrations ran successfully".into()), Some(None));
        assert!(!output.is_migrating());
    }

    #[test]
    fn keeps_the_newest_output_within_its_limits() {
        let output = Output::default();
        for n in 0..MAX_CHUNKS + 10 {
            output.push("stdout", format!("\u{1b}[31mline {n}\u{1b}[0m\n"));
        }
        assert_eq!(output.lock().chunks.len(), MAX_CHUNKS);
        output.push("stderr", "x".repeat(MAX_BYTES + 1));
        assert!(output.lock().chunks.is_empty());
        output.push("stderr", "\u{1b}[1mlast\u{1b}[0m".into());
        assert_eq!(output.tail(), "last");
    }

    #[test]
    fn rotates_a_full_log() {
        let dir = std::env::temp_dir().join(format!("t3-log-{}", crate::random::hex::<8>()));
        let path = dir.join("server-child.log");
        append(&path, &vec![b'a'; MAX_FILE as usize]).unwrap();
        append(&path, b"b").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"b");
        assert_eq!(std::fs::metadata(dir.join("server-child.log.1")).unwrap().len(), MAX_FILE);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
