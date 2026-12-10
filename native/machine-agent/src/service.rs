//! Keeps the daemon running across logouts and reboots: a systemd user unit on Linux, a
//! LaunchAgent on macOS. Nothing here needs root; without a service manager, `attach` starts
//! the daemon on demand instead.

use crate::paths::{self, home};
use serde::Serialize;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const SYSTEMD_UNIT: &str = "t3-machine-agent.service";
const LAUNCHD_LABEL: &str = "dev.t3.machine-agent";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallReport {
    /// `systemd`, `launchd`, or `none` when only attach starts the daemon.
    pub service: &'static str,
    /// Linux only: whether the service keeps running with nobody logged in.
    pub linger: Option<bool>,
}

fn quiet(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn output(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn systemd_unit_path() -> PathBuf {
    home().join(".config/systemd/user").join(SYSTEMD_UNIT)
}

fn launchd_plist_path() -> PathBuf {
    home()
        .join("Library/LaunchAgents")
        .join(format!("{LAUNCHD_LABEL}.plist"))
}

fn systemd_unit() -> String {
    format!(
        "[Unit]\nDescription=T3 Code machine agent\n\n[Service]\nExecStart={}\nRestart=on-failure\nRestartSec=5\nNice=10\nIOSchedulingClass=idle\n\n[Install]\nWantedBy=default.target\n",
        format_args!("{} run", paths::current_binary().display())
    )
}

fn launchd_plist() -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array><string>{}</string><string>run</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ProcessType</key><string>Background</string>
</dict>
</plist>
"#,
        paths::current_binary().display()
    )
}

/// Starts the installed service now. A daemon that attach spawned itself would hold the lock,
/// leaving the service unable to start and nothing to restart the daemon when it dies.
pub fn start_installed() -> bool {
    if cfg!(target_os = "macos") {
        let Some(uid) = uid().filter(|_| launchd_plist_path().exists()) else {
            return false;
        };
        return ["gui", "user"].iter().any(|domain| {
            quiet(
                "launchctl",
                &["kickstart", &format!("{domain}/{uid}/{LAUNCHD_LABEL}")],
            )
        });
    }
    systemd_unit_path().exists() && quiet("systemctl", &["--user", "start", SYSTEMD_UNIT])
}

/// Asks a running daemon to exit and waits until its socket closes.
pub fn stop_running_daemon() {
    let Ok(mut stream) = UnixStream::connect(paths::socket_path()) else {
        return;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if stream
        .write_all(b"{\"v\":1,\"type\":\"shutdown\"}\n")
        .is_err()
    {
        return;
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|read| read > 0) {
        line.clear();
    }
}

fn systemd_user_available() -> bool {
    cfg!(target_os = "linux") && quiet("systemctl", &["--user", "show-environment"])
}

fn uid() -> Option<String> {
    output("id", &["-u"])
}

/// Deletes every installed version except the one `current` points at.
fn remove_old_versions() {
    let install_dir = paths::install_dir();
    let Ok(current) = fs::read_link(install_dir.join("current")) else {
        return;
    };
    let current = install_dir.join(current);
    let Ok(entries) = fs::read_dir(&install_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_version_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if is_version_dir && path != current && path.file_name() != Some("current".as_ref()) {
            let _ = fs::remove_dir_all(path);
        }
    }
}

pub fn install() -> InstallReport {
    remove_old_versions();
    if cfg!(target_os = "macos") {
        return install_launchd();
    }
    if !systemd_user_available() {
        stop_running_daemon();
        return InstallReport {
            service: "none",
            linger: None,
        };
    }
    let unit = systemd_unit_path();
    let written = unit
        .parent()
        .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
        && fs::write(&unit, systemd_unit()).is_ok();
    // The new binary must replace a daemon that attach started before the service existed.
    stop_running_daemon();
    let started = written
        && quiet("systemctl", &["--user", "daemon-reload"])
        && quiet("systemctl", &["--user", "enable", SYSTEMD_UNIT])
        && quiet("systemctl", &["--user", "restart", SYSTEMD_UNIT]);
    InstallReport {
        service: if started { "systemd" } else { "none" },
        linger: Some(enable_linger()),
    }
}

/// Linger keeps user services running after logout and starts them at boot. Many distros
/// allow it for yourself; otherwise passwordless sudo, otherwise T3 asks.
fn enable_linger() -> bool {
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default();
    let lingering = || {
        output(
            "loginctl",
            &["show-user", &user, "--property=Linger", "--value"],
        )
        .as_deref()
            == Some("yes")
    };
    if user.is_empty() {
        return false;
    }
    lingering()
        || quiet("loginctl", &["enable-linger", &user]) && lingering()
        || quiet("sudo", &["-n", "loginctl", "enable-linger", &user]) && lingering()
}

fn install_launchd() -> InstallReport {
    let plist = launchd_plist_path();
    let written = plist
        .parent()
        .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
        && fs::write(&plist, launchd_plist()).is_ok();
    stop_running_daemon();
    let Some(uid) = uid().filter(|_| written) else {
        return InstallReport {
            service: "none",
            linger: None,
        };
    };
    let plist = plist.to_string_lossy().into_owned();
    // Over SSH with nobody logged in to the desktop there is no gui domain; the user domain
    // still runs it until reboot, and the next desktop login loads it from LaunchAgents.
    let loaded = ["gui", "user"].iter().any(|domain| {
        let _ = quiet(
            "launchctl",
            &["bootout", &format!("{domain}/{uid}/{LAUNCHD_LABEL}")],
        );
        quiet(
            "launchctl",
            &["bootstrap", &format!("{domain}/{uid}"), &plist],
        )
    });
    InstallReport {
        service: if loaded { "launchd" } else { "none" },
        linger: None,
    }
}

pub fn uninstall() {
    if cfg!(target_os = "macos") {
        if let Some(uid) = uid() {
            for domain in ["gui", "user"] {
                let _ = quiet(
                    "launchctl",
                    &["bootout", &format!("{domain}/{uid}/{LAUNCHD_LABEL}")],
                );
            }
        }
        let _ = fs::remove_file(launchd_plist_path());
    } else if systemd_user_available() {
        let _ = quiet("systemctl", &["--user", "disable", "--now", SYSTEMD_UNIT]);
        let _ = fs::remove_file(systemd_unit_path());
        let _ = quiet("systemctl", &["--user", "daemon-reload"]);
    }
    stop_running_daemon();
    let _ = fs::remove_file(paths::socket_path());
    let _ = fs::remove_dir_all(paths::state_dir());
    let _ = fs::remove_dir_all(paths::install_dir());
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub version: &'static str,
    pub running: bool,
    pub service: &'static str,
    pub socket: String,
}

pub fn status() -> Status {
    let service = if launchd_plist_path().exists() {
        "launchd"
    } else if systemd_unit_path().exists() {
        "systemd"
    } else {
        "none"
    };
    Status {
        version: crate::protocol::AGENT_VERSION,
        running: UnixStream::connect(paths::socket_path()).is_ok(),
        service,
        socket: paths::socket_path().to_string_lossy().into_owned(),
    }
}
