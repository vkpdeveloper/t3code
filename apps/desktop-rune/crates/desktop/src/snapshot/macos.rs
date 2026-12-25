//! Finds the window in front with a script and takes its picture with `screencapture`. macOS asks
//! for the screen recording permission itself.

use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::Picture;

const SCRIPT: &str = include_str!("../../assets/active-window.jxa.js");

#[derive(Deserialize)]
struct Found {
    owner: Owner,
    windows: Vec<Listed>,
}

#[derive(Deserialize)]
struct Owner {
    name: String,
}

#[derive(Deserialize)]
struct Listed {
    id: u32,
    title: String,
    bounds: Bounds,
    alpha: f64,
}

#[derive(Deserialize)]
struct Bounds {
    width: f64,
    height: f64,
}

pub fn available() -> bool {
    true
}

/// Neither tool may keep the next capture waiting forever.
fn finish(mut child: Child, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(15)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

pub fn capture() -> Result<Picture, String> {
    let again = "Try the capture again.";
    let gone = "The active window is not available for capture.";
    let mut script = Command::new("/usr/bin/osascript")
        .args(["-l", "JavaScript", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| again)?;
    if let Some(mut input) = script.stdin.take() {
        input.write_all(SCRIPT.as_bytes()).map_err(|_| again)?;
    }
    let output = script.stdout.take();
    if !finish(script, Duration::from_secs(5)) {
        return Err(again.into());
    }
    let found: Found =
        output.and_then(|output| serde_json::from_reader(output).ok()).ok_or(gone)?;
    let shown =
        |one: &&Listed| one.alpha > 0.0 && one.bounds.width > 0.0 && one.bounds.height > 0.0;
    let window = found.windows.iter().find(shown).ok_or(gone)?;

    let path = std::env::temp_dir().join(format!("t3code-snapshot-{}.png", std::process::id()));
    let taken = Command::new("/usr/sbin/screencapture")
        .args(["-l", &window.id.to_string(), "-o", "-x", "-t", "png"])
        .arg(&path)
        .spawn()
        .map_err(|_| again)?;
    let png = finish(taken, Duration::from_secs(15)).then(|| std::fs::read(&path));
    let _ = std::fs::remove_file(&path);
    let png = png.and_then(Result::ok).ok_or(again)?;
    let title = window.title.trim();
    let name = if title.is_empty() { found.owner.name.trim() } else { title };
    Ok(Picture { png, name: name.to_owned() })
}
