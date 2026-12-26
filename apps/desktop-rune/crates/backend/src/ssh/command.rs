//! Runs `ssh`, and answers its password question from memory.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::SshTarget;
use crate::message::Message;

pub const DEFAULT_LIMIT: Duration = Duration::from_secs(60);
const MAX_ERROR_CHARS: usize = 16_384;
const PROGRAM: &str = if cfg!(windows) { "ssh.exe" } else { "ssh" };

#[derive(Clone, Debug)]
pub struct SshError {
    pub message: Message,
    pub stderr: String,
}

impl SshError {
    pub fn new(message: impl Into<Message>) -> Self {
        Self { message: message.into(), stderr: String::new() }
    }

    /// The host wants a password or a code this app did not send.
    pub fn is_auth(&self) -> bool {
        let text = self.stderr.to_lowercase();
        let methods =
            ["publickey", "password", "keyboard-interactive", "hostbased", "gssapi-with-mic"];
        let denied = text
            .split("permission denied (")
            .skip(1)
            .any(|rest| methods.iter().any(|method| rest.starts_with(method)));
        denied
            || text.contains("authentication failed")
            || text.contains("too many authentication failures")
    }

    /// The local key agent refused, which no password for the host can fix.
    pub fn is_agent_failure(&self) -> bool {
        self.stderr.lines().any(|line| {
            line.contains("sign_and_send_pubkey: signing failed")
                && (line.contains("from agent:")
                    || line.contains("agent refused")
                    || line.contains("agent failed"))
        })
    }

    pub fn is_host_key(&self) -> bool {
        self.stderr.contains("Host key verification failed")
    }
}

/// `None` tries keys only and never asks.
pub type Secret<'a> = Option<&'a str>;

fn base(target: &SshTarget, secret: Secret) -> std::io::Result<Command> {
    let mut command = rune::process::command(PROGRAM);
    crate::paths::clean_env(&mut command);
    let batch = if secret.is_some() { "BatchMode=no" } else { "BatchMode=yes" };
    command.args(["-o", batch, "-o", "ConnectTimeout=10"]);
    // A host's own RemoteCommand or RequestTTY must not take over the session.
    command.args(["-o", "RemoteCommand=none", "-o", "RequestTTY=no"]);
    if let Some(port) = target.port {
        command.arg("-p").arg(port.to_string());
    }
    command.args(["-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=3"]);
    if let Some(secret) = secret {
        command.env("SSH_ASKPASS", askpass()?).env("SSH_ASKPASS_REQUIRE", "force");
        command.env("T3_SSH_AUTH_SECRET", secret);
        if std::env::var_os("DISPLAY").is_none() {
            command.env("DISPLAY", "t3code");
        }
    }
    end_with_this_thread(&mut command);
    Ok(command)
}

/// A crash must not leave tunnels behind.
fn end_with_this_thread(command: &mut Command) {
    #[cfg(target_os = "linux")]
    // SAFETY: one async-signal-safe call.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(command, || {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

static HELPER: OnceLock<PathBuf> = OnceLock::new();

/// The helper `ssh` runs to get the password. It only repeats what its environment holds.
fn askpass() -> std::io::Result<PathBuf> {
    if let Some(path) = HELPER.get().filter(|path| path.is_file()) {
        return Ok(path.clone());
    }
    let dir = std::env::temp_dir().join(format!("t3code-ssh-{}", crate::random::hex::<8>()));
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir)?;
    let path = dir.join("ssh-askpass.sh");
    std::fs::write(&path, include_str!("scripts/askpass.sh"))?;
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(HELPER.get_or_init(|| path).clone())
}

/// Removes the password helper. Call when the app quits.
pub fn clean_up() {
    if let Some(dir) = HELPER.get().and_then(|path| path.parent()) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Runs one command to its end and returns what it printed.
pub fn run(
    target: &SshTarget,
    secret: Secret,
    before_host: &[&str],
    remote: &[&str],
    stdin: &str,
    limit: Duration,
) -> Result<String, SshError> {
    let failed = |error: std::io::Error| SshError::new(Message::plain(error.to_string()));
    let host = target.host_spec();
    let mut command = base(target, secret).map_err(failed)?;
    command.args(before_host).arg("--").arg(&host).args(remote);
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(failed)?;
    let stdout = collect(child.stdout.take());
    let stderr = collect(child.stderr.take());
    if let Some(mut input) = child.stdin.take() {
        let text = stdin.to_owned();
        // A host that ends early closes the pipe, and then its own error is the one to show.
        std::thread::spawn(move || drop(input.write_all(text.as_bytes())));
    }
    let start = Instant::now();
    let status = loop {
        match child.try_wait().map_err(failed)? {
            Some(status) => break Some(status),
            None if start.elapsed() > limit => {
                stop(&mut child);
                break None;
            }
            None => std::thread::sleep(Duration::from_millis(25)),
        }
    };
    let stdout = stdout.join().unwrap_or_default();
    let stderr = stderr.join().unwrap_or_default();
    let Some(status) = status else {
        let text = format!("SSH command timed out after {}ms.", limit.as_millis());
        return Err(SshError { message: Message::plain(text), stderr });
    };
    if status.success() {
        return Ok(stdout);
    }
    let code = status.code().unwrap_or(-1);
    let message = host_key_message(target, &host, &stderr).unwrap_or_else(|| {
        let shown = [stderr.trim(), stdout.trim()].into_iter().find(|text| !text.is_empty());
        Message::plain(match shown {
            Some(text) => shorten(&redact(text)),
            None => format!("SSH command failed for {host} (exit {code})."),
        })
    });
    Err(SshError { message, stderr })
}

/// Starts a tunnel from a local port to the server's port on the host.
pub fn tunnel(
    target: &SshTarget,
    secret: Secret,
    local: u16,
    remote_host: &str,
    remote: u16,
) -> std::io::Result<Child> {
    let remote_host =
        if remote_host.contains(':') { format!("[{remote_host}]") } else { remote_host.to_owned() };
    let mut command = base(target, secret)?;
    command.args(["-o", "ExitOnForwardFailure=yes", "-o", "ControlMaster=no"]);
    command.args(["-o", "ControlPath=none", "-o", "ControlPersist=no", "-n", "-N", "-L"]);
    command.arg(format!("{local}:{remote_host}:{remote}")).arg("--").arg(target.host_spec());
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
}

/// Ends a process this app started: politely, then not.
pub fn stop(child: &mut Child) {
    #[cfg(unix)]
    {
        crate::server::process::signal(child.id(), libc::SIGTERM);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(1) {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn collect(stream: Option<impl Read + Send + 'static>) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// The app never answers host key questions, so the user checks the fingerprint in a terminal.
fn host_key_message(target: &SshTarget, host: &str, stderr: &str) -> Option<Message> {
    if !stderr.contains("Host key verification failed") {
        return None;
    }
    let port = target.port.map(|port| format!("-p {port} ")).unwrap_or_default();
    let command = format!("ssh {port}{}", terminal_arg(host));
    let guidance = if stderr.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        format!(
            "The host key for {host} has changed since it was trusted. Only if you expect this change, remove the old key with the `ssh-keygen -R` command in the output below, run `{command}` in a terminal, check that the new host key fingerprint is the one you expect, then try again."
        )
    } else {
        format!(
            "SSH could not verify the host key for {host}. Run `{command}` in a terminal, check that the host key fingerprint is the one you expect, then try again."
        )
    };
    Some(Message::plain(format!("{guidance}\n\n{}", stderr.trim())))
}

fn terminal_arg(value: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c);
    if value.chars().all(safe) {
        return value.to_owned();
    }
    if cfg!(windows) { format!("\"{value}\"") } else { quote(value) }
}

pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

/// Hides tokens in JSON the host printed.
fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('"') {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let Some(end) = from[1..].find('"').map(|end| end + 2) else {
            rest = from;
            break;
        };
        let (key, after) = from.split_at(end);
        out.push_str(key);
        rest = after;
        let secret = ["access_token", "bearertoken", "credential", "pairingtoken", "token"]
            .contains(&key.trim_matches('"').to_lowercase().as_str());
        let value = after.trim_start().strip_prefix(':').map(str::trim_start);
        if secret && let Some(value) = value.and_then(|value| value.strip_prefix('"')) {
            out.push_str(&after[..after.len() - value.len()]);
            out.push_str("[redacted]");
            rest = &value[value.find('"').unwrap_or(value.len())..];
            if let Some(tail) = rest.strip_prefix('"') {
                out.push('"');
                rest = tail;
            }
        }
    }
    out + rest
}

fn shorten(text: &str) -> String {
    match text.char_indices().nth(MAX_ERROR_CHARS) {
        Some((at, _)) => format!("{}\n[truncated]", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hides_tokens_in_output() {
        let text = r#"note "x" {"credential": "SECRET", "port": "1", "Token":"T"} end"#;
        let hidden =
            r#"note "x" {"credential": "[redacted]", "port": "1", "Token":"[redacted]"} end"#;
        assert_eq!(redact(text), hidden);
    }

    #[test]
    fn tells_a_password_question_from_other_failures() {
        let error = |stderr: &str| SshError { stderr: stderr.into(), ..SshError::new("") };
        assert!(error("me@box: Permission denied (publickey,password).").is_auth());
        assert!(!error("sh: /x: Permission denied").is_auth());
        let agent = "sign_and_send_pubkey: signing failed for RSA \"k\" from agent: refused";
        assert!(error(agent).is_agent_failure());
    }
}
