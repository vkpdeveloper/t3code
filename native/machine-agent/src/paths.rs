use std::env;
use std::path::PathBuf;

pub fn home() -> PathBuf {
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Lock file, config and the socket fallback.
pub fn state_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/t3-machine-agent")
    } else {
        home().join(".local/state/t3-machine-agent")
    }
}

/// Every version lives in `<install_dir>/<version>/`, with `current` pointing at one.
pub fn install_dir() -> PathBuf {
    home().join(".local/share/t3-machine-agent")
}

pub fn current_binary() -> PathBuf {
    install_dir().join("current/t3-machine-agent")
}

pub fn config_path() -> PathBuf {
    state_dir().join("config.json")
}

pub fn lock_path() -> PathBuf {
    state_dir().join("agent.lock")
}

#[cfg(target_os = "linux")]
fn runtime_dir() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    if let Some(dir) = env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    // An SSH session without pam_systemd has no XDG_RUNTIME_DIR, but the service does, so
    // both sides must still land on the same socket.
    let uid = std::fs::metadata("/proc/self").ok()?.uid();
    let dir = PathBuf::from(format!("/run/user/{uid}"));
    dir.is_dir().then_some(dir)
}

pub fn socket_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(dir) = runtime_dir() {
        return dir.join("t3-machine-agent.sock");
    }
    state_dir().join("agent.sock")
}
