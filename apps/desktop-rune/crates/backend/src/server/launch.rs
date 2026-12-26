//! Builds and starts the server process.

use std::ffi::OsString;
use std::io::{PipeReader, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;

use super::owner;
use crate::message::Message;
use crate::paths::{Bundle, Home, clean_env, find_node};
use crate::settings::DesktopSettings;

const DEFAULT_PORT: u16 = 3773;
const OWNER_WAIT: Duration = Duration::from_secs(10);
const OWNER_POLL: Duration = Duration::from_millis(250);

/// How the server is handed its settings: Node on Windows cannot inherit descriptor 3 from here.
#[derive(Clone, Copy, PartialEq)]
pub enum BootstrapFd {
    Three,
    Stdin,
}

pub struct Launch {
    pub command: Command,
    pub bootstrap: String,
    pub bootstrap_fd: BootstrapFd,
    /// Where this app reaches the server.
    pub http_base: String,
    /// The server proves it is the one started here by signing with this.
    pub readiness_secret: String,
}

/// Why nothing was started.
pub enum Refusal {
    /// Another server owns the home. Trying again by itself would not help.
    HomeInUse(Message),
    Failed {
        reason: String,
        retry: bool,
    },
}

impl Refusal {
    pub fn retry(reason: impl Into<String>) -> Self {
        Self::Failed { reason: reason.into(), retry: true }
    }
}

impl Launch {
    /// Starts the process. Call from the thread that lives as long as the server should: on Linux
    /// the server gets a stop signal when that thread ends, even if the app crashed.
    pub fn spawn(mut self) -> std::io::Result<Child> {
        let (reader, mut writer) = std::io::pipe()?;
        // The line is far smaller than a pipe holds, so this cannot block.
        writer.write_all(self.bootstrap.as_bytes())?;
        writer.write_all(b"\n")?;
        drop(writer);
        self.command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let _held = self.pass(reader);
        self.command.spawn()
    }

    #[cfg(unix)]
    fn pass(&mut self, reader: PipeReader) -> Option<PipeReader> {
        use std::os::fd::AsRawFd;
        use std::os::unix::process::CommandExt;
        let three = (self.bootstrap_fd == BootstrapFd::Three).then_some(reader.as_raw_fd());
        #[cfg(target_os = "linux")]
        let parent = std::process::id() as libc::pid_t;
        let ready = move || {
            // SAFETY: only async-signal-safe calls, on descriptors this process owns.
            let ok = match three {
                Some(3) => unsafe { libc::fcntl(3, libc::F_SETFD, 0) >= 0 },
                Some(fd) => unsafe { libc::dup2(fd, 3) >= 0 },
                None => true,
            };
            #[cfg(target_os = "linux")]
            let ok = ok
                && unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) == 0 }
                // The app may have died before the line above ran.
                && unsafe { libc::getppid() == parent };
            if ok { Ok(()) } else { Err(std::io::Error::last_os_error()) }
        };
        // SAFETY: `ready` allocates nothing and takes no locks.
        unsafe { self.command.pre_exec(ready) };
        if three.is_some() {
            self.command.stdin(Stdio::null());
            Some(reader)
        } else {
            self.command.stdin(reader);
            None
        }
    }

    #[cfg(not(unix))]
    fn pass(&mut self, reader: PipeReader) -> Option<PipeReader> {
        self.command.stdin(reader);
        None
    }
}

/// Everything about the local server that stays the same across restarts.
pub struct Local {
    pub home: Home,
    pub bundle: Bundle,
    pub settings: DesktopSettings,
    pub secret: String,
    pub port: Option<u16>,
    pub node: Option<PathBuf>,
}

impl Local {
    /// Waits for the home to be free, then describes the next start.
    pub fn prepare(&mut self, cancelled: &AtomicBool) -> Result<Launch, Refusal> {
        let home = self
            .home
            .clone()
            .guarded()
            .map_err(|reason| Refusal::Failed { reason, retry: false })?;
        home.create().map_err(|error| {
            Refusal::retry(format!("could not create {}: {error}", home.state.display()))
        })?;
        let waiting_since = Instant::now();
        while owner::is_locked(&home) && !cancelled.load(Ordering::Relaxed) {
            if waiting_since.elapsed() > OWNER_WAIT {
                return Err(Refusal::HomeInUse(owner::message(
                    &home.base,
                    owner::find(&home).as_ref(),
                )));
            }
            std::thread::sleep(OWNER_POLL);
        }

        let entry = &self.bundle.entry;
        if !entry.is_file() {
            return Err(Refusal::retry(format!("missing server entry at {}", entry.display())));
        }
        let node = match &self.node {
            Some(node) => node.clone(),
            None => find_node(&self.bundle).map_err(Refusal::retry)?,
        };
        self.node = Some(node.clone());
        let port = self
            .port
            .filter(|port| is_free(*port))
            .or_else(pick_port)
            .ok_or_else(|| Refusal::retry("no free port"))?;
        self.port = Some(port);

        let bootstrap_fd = if cfg!(unix) { BootstrapFd::Three } else { BootstrapFd::Stdin };
        let fd = if bootstrap_fd == BootstrapFd::Three { "3" } else { "0" };
        let mut command = rune::process::command(&node);
        command.arg(entry).args(["--bootstrap-fd", fd]);
        command.current_dir(self.bundle.cwd.as_ref().unwrap_or(&home.base));
        clean_env(&mut command);
        // Agents call the server's command line through this.
        command.env("T3CODE_CLI_PATH", entry);
        if let Some(scope) = host_scope(&home) {
            command.env("T3CODE_DESKTOP_HOST_SCOPE", scope);
        }
        if cfg!(debug_assertions) {
            command.env("T3CODE_TELEMETRY_ENABLED", "false");
        }

        let readiness_secret = crate::random::hex::<32>();
        let settings = &self.settings;
        let host = if settings.is_on_network() { "0.0.0.0" } else { "127.0.0.1" };
        let mut bootstrap = json!({
            "mode": "desktop",
            "noBrowser": true,
            "port": port,
            "t3Home": home.base,
            "host": host,
            "desktopBootstrapToken": crate::random::bootstrap_token(&self.secret),
            "desktopBootstrapSecret": self.secret,
            "desktopReadinessSecret": readiness_secret,
            "tailscaleServeEnabled": settings.tailscale_serve_enabled,
            "tailscaleServePort": settings.tailscale_serve_port,
        });
        if let Some(monitor) = &self.bundle.resource_monitor {
            bootstrap["resourceMonitorPath"] = json!(monitor);
        }
        for (key, url) in telemetry_urls(&home) {
            bootstrap[key] = url.into();
        }
        Ok(Launch {
            command,
            bootstrap: bootstrap.to_string(),
            bootstrap_fd,
            http_base: format!("http://127.0.0.1:{port}"),
            readiness_secret,
        })
    }
}

/// The user's own OpenTelemetry endpoints, which the server needs before it reads its settings.
fn telemetry_urls(home: &Home) -> Vec<(&'static str, String)> {
    let Ok(text) = std::fs::read(home.state.join("settings.json")) else { return Vec::new() };
    let settings: serde_json::Value = serde_json::from_slice(&text).unwrap_or_default();
    ["otlpTracesUrl", "otlpMetricsUrl", "otlpLogsUrl"]
        .into_iter()
        .filter_map(|key| {
            let url = settings["observability"][key].as_str()?.trim();
            (!url.is_empty()).then(|| (key, url.to_owned()))
        })
        .collect()
}

/// Tells several T3 homes on one machine apart. Shared with the Electron app.
pub fn host_scope(home: &Home) -> Option<OsString> {
    persistent_id(&home.state.join("desktop-host-scope")).map(Into::into)
}

/// 32 hex characters that stay the same from their first use on.
pub fn persistent_id(path: &std::path::Path) -> Option<String> {
    let is_id = |text: &str| text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit());
    if let Ok(text) = std::fs::read_to_string(path)
        && is_id(text.trim())
    {
        return Some(text.trim().to_owned());
    }
    let id = crate::random::hex::<16>();
    crate::paths::write_private(path, id.as_bytes()).ok()?;
    Some(id)
}

fn is_free(port: u16) -> bool {
    let v6 = TcpListener::bind((Ipv6Addr::UNSPECIFIED, port));
    let v6_taken = v6.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::AddrInUse);
    drop(v6);
    !v6_taken
        && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        && TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).is_ok()
}

/// The first free port from 3773 up, as the Electron app does. A debug build stays away from
/// there, because the developer's real server is likely to be on it.
fn pick_port() -> Option<u16> {
    if cfg!(debug_assertions) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        return Some(listener.local_addr().ok()?.port());
    }
    (DEFAULT_PORT..=u16::MAX).find(|port| is_free(*port))
}
