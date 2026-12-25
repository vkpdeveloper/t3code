//! Finds out whether another server already owns a T3 home, without ever disturbing it.

use std::path::Path;

use serde::Deserialize;

use crate::message::Message;
use crate::paths::Home;

/// What `server-runtime.json` says about the running server.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub pid: u32,
    pub port: u16,
    #[serde(default)]
    pub service_managed: bool,
    #[serde(default)]
    pub server_version: Option<String>,
}

pub fn find(home: &Home) -> Option<Owner> {
    let text = std::fs::read(home.state.join("server-runtime.json")).ok()?;
    let owner: Owner = serde_json::from_slice(&text).ok()?;
    super::process::is_alive(owner.pid).then_some(owner)
}

/// Whether a server holds the home. It keeps an exclusive SQLite transaction open on this file for
/// as long as it runs. `F_GETLK` only asks about that lock, so it cannot take or drop it.
#[cfg(unix)]
pub fn is_locked(home: &Home) -> bool {
    use std::os::fd::AsRawFd;
    const PENDING_BYTE: i64 = 0x4000_0000;
    const LOCK_RANGE: i64 = 512;
    let Ok(file) = std::fs::File::open(home.state.join("server-owner.sqlite")) else {
        return false;
    };
    // SAFETY: `flock` is plain data, and `F_GETLK` only writes into it.
    unsafe {
        let mut lock: libc::flock = std::mem::zeroed();
        lock.l_type = libc::F_RDLCK as _;
        lock.l_whence = libc::SEEK_SET as _;
        lock.l_start = PENDING_BYTE as _;
        lock.l_len = LOCK_RANGE as _;
        libc::fcntl(file.as_raw_fd(), libc::F_GETLK, &mut lock) == 0
            && lock.l_type != libc::F_UNLCK as libc::c_short
    }
}

/// The server itself refuses an owned home with its own exit code, which is enough on Windows.
#[cfg(not(unix))]
pub fn is_locked(_home: &Home) -> bool {
    false
}

pub fn message(base: &Path, owner: Option<&Owner>) -> Message {
    let flag = format!("--base-dir \"{}\"", base.display());
    let Some(owner) = owner else {
        return Message::new(
            "Another T3 Code server, such as the background service, is using this data directory, or an older background service is set up for it. Stop that server or try `t3 update`. If the older launcher cannot update, run `t3 service uninstall` and optionally reinstall with `t3 service install` from a current CLI. Use `npx t3@latest` if `t3` is missing or outdated, and pass `{flag}` to each command. Then reopen T3 Code. You can also set a separate T3CODE_HOME and pair with the running server.",
        )
        .with("flag", flag);
    };
    let text = match (owner.service_managed, &owner.server_version) {
        (true, Some(_)) => {
            "The T3 Code background service is using this T3 home (PID {pid}, port {port}, version {version}). Stop it with `{command}` and reopen T3 Code. You can also set a separate T3CODE_HOME and pair with the running server."
        }
        (true, None) => {
            "The T3 Code background service is using this T3 home (PID {pid}, port {port}). Stop it with `{command}` and reopen T3 Code. You can also set a separate T3CODE_HOME and pair with the running server."
        }
        (false, Some(_)) => {
            "Another T3 Code server (for example `t3 serve`, or one started over SSH) is using this T3 home (PID {pid}, port {port}, version {version}). If a T3 Code app on another machine started it over SSH, that app restarts it: remove or disconnect that SSH environment there, or quit that app. Then stop the server, and reopen T3 Code. You can also set a separate T3CODE_HOME and pair with the running server."
        }
        (false, None) => {
            "Another T3 Code server (for example `t3 serve`, or one started over SSH) is using this T3 home (PID {pid}, port {port}). If a T3 Code app on another machine started it over SSH, that app restarts it: remove or disconnect that SSH environment there, or quit that app. Then stop the server, and reopen T3 Code. You can also set a separate T3CODE_HOME and pair with the running server."
        }
    };
    let mut message = Message::new(text)
        .with("pid", owner.pid.to_string())
        .with("port", owner.port.to_string())
        .with("command", format!("t3 service uninstall {flag}"));
    if let Some(version) = &owner.server_version {
        message = message.with("version", version);
    }
    message
}
