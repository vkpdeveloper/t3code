//! Runs the server inside a WSL distro on Windows. Elsewhere `wsl.exe` does not exist, and every
//! call says so.

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::manifest::{SERVER, supports_node};
use crate::message::Message;
use crate::paths::{Bundle, Home, clean_env};
use crate::server::launch::{BootstrapFd, Launch, Refusal, host_scope};

const LIST_LIMIT: Duration = Duration::from_secs(8);
const WAKE_LIMIT: Duration = Duration::from_secs(30);
const PATH_LIMIT: Duration = Duration::from_secs(10);
const PROBE_LIMIT: Duration = Duration::from_secs(30);
const ADDRESS_LIMIT: Duration = Duration::from_secs(5);

/// A login shell, so version managers have set up `PATH`.
const PROBE: &str = r#"node_path="$(command -v node 2>/dev/null || true)"
if [ -n "$node_path" ]; then
  printf 'nodePath:%s\n' "$(node -p process.execPath)"
  printf 'nodeVersion:%s\n' "$(node -p process.versions.node)"
fi
printf 'resolvedPath:%s\n' "$PATH"
printf 't3Home:%s\n' "${T3CODE_HOME:-}"
"#;

#[derive(Clone, Debug, PartialEq)]
pub struct WslDistro {
    pub name: String,
    pub is_default: bool,
    /// 1 or 2.
    pub version: u8,
}

/// Blocks for up to eight seconds.
pub fn distros() -> Result<Vec<WslDistro>, Message> {
    if !cfg!(windows) {
        return Err("WSL is not available on this system".into());
    }
    let output = run(None, &["--list", "--verbose"], "", LIST_LIMIT)
        .map_err(|error| Message::plain(format!("Unable to list WSL distributions: {error}")))?;
    Ok(parse_distros(&output))
}

/// Everything about the WSL server that stays the same across restarts.
pub struct Wsl {
    pub home: Home,
    pub bundle: Bundle,
    pub distro: Option<String>,
    pub secret: String,
    pub port: u16,
}

impl Wsl {
    pub fn prepare(&mut self) -> Result<Launch, Refusal> {
        let stop = |reason: String| Refusal::Failed { reason, retry: false };
        let distros = distros().map_err(|error| Refusal::retry(error.to_string()))?;
        match &self.distro {
            _ if distros.is_empty() => {
                return Err(stop("WSL has no installed distributions".into()));
            }
            Some(name) if !distros.iter().any(|distro| distro.name == *name) => {
                return Err(stop(format!("WSL distro is not installed: {name}")));
            }
            None if !distros.iter().any(|distro| distro.is_default) => {
                return Err(stop("WSL has no default distribution".into()));
            }
            _ => {}
        }
        let distro = self.distro.as_deref();
        let retry = |error: String| Refusal::retry(error);
        run(distro, &["--", "true"], "", WAKE_LIMIT).map_err(retry)?;

        let probe = run(distro, &["--", "bash", "-l", "-s"], PROBE, PROBE_LIMIT).map_err(retry)?;
        let probe = String::from_utf8_lossy(&probe).into_owned();
        let find = |key: &str| {
            let mut lines = probe.lines().filter_map(|line| line.trim().split_once(':'));
            let value = lines.find(|(name, _)| *name == key)?.1.trim().to_owned();
            (!value.is_empty()).then_some(value)
        };
        let node = find("nodePath").ok_or_else(|| {
            stop("Node.js was not found in the WSL distro. Install it (e.g. via nvm) and restart the desktop app.".into())
        })?;
        let version = find("nodeVersion").unwrap_or_default();
        if !supports_node(&version) {
            return Err(stop(format!(
                "WSL Node.js {version} does not satisfy the server's required engine range ({}). Install a compatible version, and restart the desktop app.",
                SERVER.node_range
            )));
        }
        let path = find("resolvedPath").ok_or_else(|| {
            Refusal::retry("WSL login-shell PATH could not be resolved during backend preflight.")
        })?;
        let entry = linux_path(distro, &self.bundle.entry).map_err(retry)?;

        let mut command = wsl(distro);
        let node_dir = node.rsplit_once('/').map_or("/usr/bin", |(dir, _)| dir);
        command.args(["--cd", "~", "--exec", "env", "-u", "SHELL"]);
        command.arg(format!(
            "PATH={node_dir}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:{path}"
        ));
        if let Some(home) = find("t3Home").filter(|_| !cfg!(debug_assertions)) {
            command.arg(format!("T3CODE_HOME={home}"));
        }
        command.arg(&node).arg(&entry).args(["--bootstrap-fd", "0"]);
        if let Some(scope) = host_scope(&self.home) {
            command.env("T3CODE_DESKTOP_HOST_SCOPE", scope);
            command.env("WSLENV", "T3CODE_DESKTOP_HOST_SCOPE/u");
        }
        let readiness_secret = crate::random::hex::<32>();
        let bootstrap = json!({
            "mode": "desktop",
            "noBrowser": true,
            "port": self.port,
            // Windows reaches the distro through its own network address.
            "host": "0.0.0.0",
            "desktopBootstrapToken": crate::random::bootstrap_token(&self.secret),
            "desktopBootstrapSecret": self.secret,
            "desktopReadinessSecret": readiness_secret,
            "tailscaleServeEnabled": false,
            "tailscaleServePort": 443,
        });
        Ok(Launch {
            command,
            bootstrap: bootstrap.to_string(),
            bootstrap_fd: BootstrapFd::Stdin,
            http_base: format!("http://{}:{}", address(distro), self.port),
            readiness_secret,
        })
    }
}

/// The name shown for a WSL environment.
pub fn label(distro: Option<&str>, beside_windows: bool) -> String {
    match distro {
        Some(name) => format!("WSL ({name})"),
        None if beside_windows => "WSL (default distro)".into(),
        None => "WSL".into(),
    }
}

/// The distro's own address, or loopback when WSL mirrors the Windows network.
fn address(distro: Option<&str>) -> IpAddr {
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let Ok(output) = run(distro, &["--", "sh", "-c", "hostname -I"], "", ADDRESS_LIMIT) else {
        return loopback;
    };
    let output = String::from_utf8_lossy(&output).into_owned();
    let first = output.split_whitespace().find_map(|text| text.parse::<Ipv4Addr>().ok());
    match first.map(IpAddr::V4) {
        // Only an address of this computer can be bound here.
        Some(address) if UdpSocket::bind((address, 0)).is_err() => address,
        _ => loopback,
    }
}

fn linux_path(distro: Option<&str>, path: &Path) -> Result<String, String> {
    let path = path.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
    let output = run(distro, &["--exec", "wslpath", "-u", &path], "", PATH_LIMIT)?;
    Ok(String::from_utf8_lossy(&output).trim().to_owned())
}

fn wsl(distro: Option<&str>) -> Command {
    let mut command = Command::new("wsl.exe");
    clean_env(&mut command);
    if let Some(name) = distro {
        command.args(["-d", name]);
    }
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000);
    command
}

fn run(
    distro: Option<&str>,
    args: &[&str],
    stdin: &str,
    limit: Duration,
) -> Result<Vec<u8>, String> {
    let mut command = wsl(distro);
    command.args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(stdin.as_bytes());
    }
    let mut stdout = child.stdout.take();
    let output = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(stdout) = &mut stdout {
            let _ = std::io::Read::read_to_end(stdout, &mut bytes);
        }
        bytes
    });
    let start = Instant::now();
    loop {
        match child.try_wait().map_err(|error| error.to_string())? {
            Some(status) if status.success() => return Ok(output.join().unwrap_or_default()),
            Some(status) => {
                return Err(format!("wsl.exe {} failed ({status})", args.join(" ")));
            }
            None if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "wsl.exe {} timed out waiting for WSL to respond.",
                    args.join(" ")
                ));
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

/// `wsl --list --verbose` prints UTF-16 on most versions of Windows.
fn parse_distros(output: &[u8]) -> Vec<WslDistro> {
    let zeros = output.iter().take(80).skip(1).step_by(2).filter(|byte| **byte == 0).count();
    let text = if output.starts_with(&[0xff, 0xfe]) || zeros > 10 {
        let units: Vec<u16> =
            output.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(output).into_owned()
    };
    let lines = text.trim_start_matches('\u{feff}').lines().filter(|line| !line.trim().is_empty());
    lines
        .skip(1)
        .filter_map(|line| {
            let is_default = line.starts_with('*');
            let mut fields = line
                .trim_start_matches('*')
                .split("  ")
                .map(str::trim)
                .filter(|field| !field.is_empty());
            let name = fields.next()?.to_owned();
            let version = fields.nth(1)?.parse().ok().filter(|version| matches!(version, 1 | 2))?;
            Some(WslDistro { name, is_default, version })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_distro_list() {
        let text = "  NAME            STATE           VERSION\r\n* Ubuntu 24.04    Running         2\r\n  old             Stopped         1\r\n  broken          Installing\r\n";
        let expected =
            [("Ubuntu 24.04", true, 2), ("old", false, 1)].map(|(name, is_default, version)| {
                WslDistro { name: name.into(), is_default, version }
            });
        assert_eq!(parse_distros(text.as_bytes()), expected);
        let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(parse_distros(&wide), expected);
    }
}
