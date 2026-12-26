//! Environments on another machine, reached over SSH: starts or finds the server there, forwards a
//! local port to it, and signs in. The scripts that run on the host are the Electron app's own,
//! rendered from `packages/ssh/src/tunnel.ts`, because both apps share the state they keep there.

mod command;
pub mod config;

use std::collections::HashMap;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::Child;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub use command::clean_up;
use command::{DEFAULT_LIMIT, Secret, SshError, quote};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::catalog::{Route, Saved, Secrets};
use crate::connection::{Blocked, ConnectionEvents, Connector, Failure, Link, OnClose};
use crate::http::{self, Descriptor};
use crate::message::Message;

const LAUNCH: &str = include_str!("scripts/launch.sh");
const PAIRING: &str = include_str!("scripts/pairing.sh");
const STOP: &str = include_str!("scripts/stop.sh");
const LOG_TAIL: &str = include_str!("scripts/log-tail.sh");

/// A first launch downloads the server and can wait for another launch's database upgrade.
const LAUNCH_LIMIT: Duration = Duration::from_secs(900 + 2 * 120);
const PAIRING_LIMIT: Duration = Duration::from_secs(900);
const STOP_LIMIT: Duration = Duration::from_secs(6);
const FORWARD_LIMIT: Duration = Duration::from_secs(90);
const FORWARD_POLL: Duration = Duration::from_millis(100);
const READY_LIMIT: Duration = Duration::from_secs(20);
const PROBE_LIMIT: Duration = Duration::from_secs(5);
/// How long a password question stays open.
pub const PROMPT_LIMIT: Duration = Duration::from_secs(180);
const PROMPTS: u32 = 2;

const RELEASES: &str = "https://github.com/pingdotgg/t3code/releases/download";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SshTarget {
    /// What the user would type after `ssh`.
    pub alias: String,
    pub hostname: String,
    pub username: Option<String>,
    pub port: Option<u16>,
}

impl SshTarget {
    pub fn new(host: impl Into<String>) -> Self {
        let host = host.into();
        Self { alias: host.clone(), hostname: host, username: None, port: None }
    }

    /// `user@host`, for `ssh` and for people.
    pub fn host_spec(&self) -> String {
        let host = if self.alias.trim().is_empty() { &self.hostname } else { &self.alias };
        match &self.username {
            Some(user) => format!("{user}@{}", host.trim()),
            None => host.trim().to_owned(),
        }
    }

    fn key(&self) -> String {
        let port = self.port.map(|port| port.to_string()).unwrap_or_default();
        let user = self.username.as_deref().unwrap_or_default();
        format!("{}\0{}\0{user}\0{port}", self.alias, self.hostname)
    }

    /// Names this connection's folder on the host.
    fn state_key(&self) -> String {
        crate::random::sha256_hex(&self.key())[..16].to_owned()
    }

    /// Fills in what `~/.ssh/config` says. The user's own port wins.
    pub fn resolve(&self) -> Self {
        let Ok(output) = command::run(self, None, &["-G"], &[], "", DEFAULT_LIMIT) else {
            return self.clone();
        };
        let value = |key: &str| {
            let mut lines = output.lines().filter_map(|line| line.trim().split_once(' '));
            lines.find(|(name, _)| *name == key).map(|(_, value)| value.trim().to_owned())
        };
        Self {
            alias: self.alias.clone(),
            hostname: value("hostname").unwrap_or_else(|| self.hostname.clone()),
            username: self.username.clone().or_else(|| value("user")),
            port: self.port.or_else(|| value("port")?.parse().ok()),
        }
    }
}

/// `ssh` needs a password or a code from the user.
pub struct PasswordQuestion {
    pub host: String,
    pub expires_at_ms: i64,
    /// `None` cancels.
    pub answer: Sender<Option<String>>,
}

/// Shows a question. Runs on a background thread.
pub type Ask = Arc<dyn Fn(PasswordQuestion) + Send + Sync>;

/// Answers kept in memory for the life of the app, by connection.
#[derive(Clone, Default)]
pub struct Passwords(Arc<Mutex<HashMap<String, String>>>);

pub struct Ssh {
    pub target: SshTarget,
    /// Set once the environment is saved.
    pub environment: Option<String>,
    pub secrets: Secrets,
    pub passwords: Passwords,
    pub ask: Ask,
    /// Marks servers this install started, so it never stops another one's.
    pub launcher: Option<String>,
    pub tunnel: Option<Tunnel>,
}

pub struct Tunnel {
    child: Child,
    http_base: String,
    /// Whether the server was started for us, rather than found running.
    managed: bool,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        command::stop(&mut self.child);
    }
}

impl Ssh {
    /// First contact: starts the server, pairs with it and describes what to save. The tunnel ends
    /// here, because it belongs to the thread that keeps the connection.
    pub fn add(&mut self) -> Result<Saved, Failure> {
        let http_base = self.reach()?;
        let descriptor = Descriptor::fetch(&http_base)?;
        descriptor.check(None)?;
        self.environment = Some(descriptor.environment_id.clone());
        self.pair(&http_base)?;
        self.tunnel = None;
        Ok(Saved {
            environment_id: descriptor.environment_id,
            label: descriptor.label,
            enabled: true,
            route: Route::Ssh { target: self.target.clone() },
        })
    }

    /// The local address of a working tunnel.
    fn reach(&mut self) -> Result<String, Failure> {
        if let Some(tunnel) = &mut self.tunnel
            && matches!(tunnel.child.try_wait(), Ok(None))
            && http::answers(&tunnel.http_base, PROBE_LIMIT)
        {
            return Ok(tunnel.http_base.clone());
        }
        self.tunnel = None;
        let tunnel = self.with_password(|target, launcher, secret| {
            let args = [&target.state_key(), launcher.unwrap_or_default()].join(" ");
            let output =
                remote_script(target, secret, args.trim(), &render(LAUNCH, target), LAUNCH_LIMIT)?;
            let reply = last_json(&output)
                .ok_or_else(|| SshError::new("SSH launch returned unparseable output."))?;
            let port = reply["remotePort"].as_u64().and_then(|port| u16::try_from(port).ok());
            let port =
                port.ok_or_else(|| SshError::new("SSH launch did not return a remote port."))?;
            let host = reply["remoteHost"].as_str().filter(|host| *host == "::1");
            let managed = reply["serverKind"] != "external";
            open_tunnel(target, secret, host.unwrap_or("127.0.0.1"), port, managed)
        })?;
        let http_base = tunnel.http_base.clone();
        self.tunnel = Some(tunnel);
        Ok(http_base)
    }

    /// Gets a one-time code from the host itself and stores the token it buys.
    fn pair(&mut self, http_base: &str) -> Result<String, Failure> {
        let output = self.with_password(|target, _, secret| {
            remote_script(target, secret, "", &render(PAIRING, target), PAIRING_LIMIT)
        })?;
        let credential = last_json(&output)
            .and_then(|reply| Some(reply["credential"].as_str()?.trim().to_owned()))
            .filter(|credential| !credential.is_empty())
            .ok_or_else(|| Failure::transient("SSH pairing did not return a credential."))?;
        let token = http::sign_in(http_base, &credential, None)?;
        if let Some(environment) = &self.environment {
            self.secrets
                .write(environment, &token)
                .map_err(|error| Failure::blocked(Blocked::Configuration, Message::plain(error)))?;
        }
        Ok(token)
    }

    /// Tries with keys or the remembered password first, and asks the user only when the host
    /// turned those down.
    fn with_password<T>(
        &self,
        run: impl Fn(&SshTarget, Option<&str>, Secret) -> Result<T, SshError>,
    ) -> Result<T, Failure> {
        let key = self.target.key();
        let host = self.target.host_spec();
        let mut secret = self.passwords.lock().get(&key).cloned();
        let mut prompts = 0;
        loop {
            let error = match run(&self.target, self.launcher.as_deref(), secret.as_deref()) {
                Ok(value) => return Ok(value),
                Err(error) => error,
            };
            let can_ask = cfg!(unix) && error.is_auth() && !error.is_agent_failure();
            if !can_ask || prompts == PROMPTS {
                let blocked = match () {
                    () if error.is_auth() => Blocked::Authentication,
                    () if error.is_host_key() => Blocked::Configuration,
                    () => return Err(Failure::transient(error.message).with_detail(error.stderr)),
                };
                return Err(Failure::blocked(blocked, error.message).with_detail(error.stderr));
            }
            self.passwords.lock().remove(&key);
            prompts += 1;
            let (answer, reply) = channel();
            let expires_at_ms = t3_prefs::now_ms() + PROMPT_LIMIT.as_millis() as i64;
            (self.ask)(PasswordQuestion { host: host.clone(), expires_at_ms, answer });
            let gave_up =
                |text: String| Err(Failure::blocked(Blocked::Authentication, Message::plain(text)));
            match reply.recv_timeout(PROMPT_LIMIT) {
                Ok(Some(password)) => {
                    self.passwords.lock().insert(key.clone(), password.clone());
                    secret = Some(password);
                }
                Ok(None) => return gave_up(format!("SSH authentication cancelled for {host}.")),
                Err(_) => return gave_up(format!("SSH authentication timed out for {host}.")),
            }
        }
    }
}

impl Connector for Ssh {
    fn open(&mut self, on_close: OnClose, events: &mut ConnectionEvents) -> Result<Link, Failure> {
        let http_base = self.reach()?;
        let environment = self.environment.clone();
        let saved = environment.as_deref().and_then(|id| self.secrets.read(id).ok().flatten());
        // The socket can close through a call that then turns out to have failed, so both tries
        // share one callback.
        let on_close = Arc::new(Mutex::new(Some(on_close)));
        let closed = || -> OnClose {
            let on_close = Arc::clone(&on_close);
            Box::new(move |why| {
                if let Some(on_close) =
                    on_close.lock().unwrap_or_else(PoisonError::into_inner).take()
                {
                    on_close(why);
                }
            })
        };
        if let Some(token) = saved {
            match http::open(&http_base, &token, environment.as_deref(), closed(), events) {
                Err(failure) if failure.is_sign_in() => {}
                result => return result,
            }
        }
        let token = self.pair(&http_base)?;
        http::open(&http_base, &token, environment.as_deref(), closed(), events)
    }

    fn close(&mut self) {
        let managed = self.tunnel.take().is_some_and(|tunnel| tunnel.managed);
        if !managed {
            return;
        }
        let key = self.target.key();
        let secret = self.passwords.lock().get(&key).cloned();
        let script = render(STOP, &self.target)
            .replace("@@LAUNCHER_ID@@", self.launcher.as_deref().unwrap_or_default());
        let stopped =
            command::run(&self.target, secret.as_deref(), &[], &["sh", "-s"], &script, STOP_LIMIT);
        if let Err(error) = stopped {
            eprintln!(
                "could not stop the server on {}: {}",
                self.target.host_spec(),
                error.message
            );
        }
    }
}

impl Passwords {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn log_tail(&self, target: &SshTarget) -> Result<String, Message> {
        let secret = self.lock().get(&target.key()).cloned();
        let script = render(LOG_TAIL, target);
        let limit = Duration::from_secs(10);
        command::run(target, secret.as_deref(), &[], &["sh", "-s"], &script, limit)
            .map_err(|error| error.message)
    }
}

/// Runs a script on the host with the paths a login shell sets up.
fn remote_script(
    target: &SshTarget,
    secret: Secret,
    args: &str,
    script: &str,
    limit: Duration,
) -> Result<String, SshError> {
    let args = if args.is_empty() { String::new() } else { format!(" -- {args}") };
    let shell = quote(&format!(
        r#"case "${{SHELL##*/}}" in bash|zsh|ksh|fish|nu) exec "$SHELL" -l -c "exec sh -s{args}" ;; *) exec sh -l -s{args} ;; esac"#
    ));
    command::run(target, secret, &[], &["sh", "-c", &shell], script, limit)
}

fn open_tunnel(
    target: &SshTarget,
    secret: Secret,
    host: &str,
    port: u16,
    managed: bool,
) -> Result<Tunnel, SshError> {
    let failed = |error: std::io::Error| SshError::new(Message::plain(error.to_string()));
    let local = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map_err(failed)?;
    let mut child = command::tunnel(target, secret, local.port(), host, port).map_err(failed)?;
    let stderr = command::collect(child.stderr.take());
    let mut tunnel =
        Tunnel { child, http_base: format!("http://127.0.0.1:{}", local.port()), managed };
    let start = Instant::now();
    let is_open = || TcpStream::connect_timeout(&local, PROBE_LIMIT).is_ok();
    while !is_open() {
        if !matches!(tunnel.child.try_wait(), Ok(None)) {
            let stderr = stderr.join().unwrap_or_default();
            let text = if stderr.trim().is_empty() { "SSH tunnel exited." } else { stderr.trim() };
            return Err(SshError { message: Message::plain(text), stderr });
        }
        if start.elapsed() > FORWARD_LIMIT {
            return Err(SshError::new("SSH tunnel did not open in time."));
        }
        std::thread::sleep(FORWARD_POLL);
    }
    let start = Instant::now();
    while !http::answers(&tunnel.http_base, PROBE_LIMIT) {
        if start.elapsed() > READY_LIMIT {
            let base = &tunnel.http_base;
            let text = format!(
                "Timed out waiting {}ms for backend readiness at {base}.",
                READY_LIMIT.as_millis()
            );
            return Err(SshError::new(Message::plain(text)));
        }
        std::thread::sleep(FORWARD_POLL);
    }
    Ok(tunnel)
}

/// Fills in what differs between installs. The host downloads the release that matches this app's
/// server, or in development runs a checkout it already has.
fn render(script: &str, target: &SshTarget) -> String {
    let from_env =
        |name| std::env::var(name).ok().filter(|value: &String| !value.trim().is_empty());
    let mirror = from_env("T3CODE_RELEASE_BASE_URL").unwrap_or_else(|| RELEASES.into());
    let mirror = mirror.trim().trim_end_matches('/').to_owned();
    let mut shown = mirror.clone();
    if let Ok(mut url) = url::Url::parse(&mirror) {
        // Errors name the mirror, and must not carry its password.
        if !url.username().is_empty() || url.password().is_some() || url.query().is_some() {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.set_query(None);
            shown = url.to_string();
        }
    }
    let quoted = |value: &str| value.replace('\'', r"'\''");
    let mut script = script
        .replace("@@RELEASE_URL@@", &quoted(&mirror))
        .replace("@@RELEASE_URL_SHOWN@@", &quoted(&shown))
        .replace("@@STATE_KEY@@", &target.state_key())
        .replace("@@ENGINE_RANGE@@", &quoted(&crate::manifest::SERVER.node_range));
    let checkout = from_env("T3CODE_DEV_REMOTE_T3_SERVER_ENTRY_PATH");
    if let Some(entry) = checkout.filter(|_| cfg!(debug_assertions)) {
        script = script
            .replace("@@VERSION@@", "")
            .replace("ARCHIVE_MODE=1\n", "ARCHIVE_MODE=0\n")
            .replace(
                "T3_NODE_SCRIPT_PATH=''",
                &format!("T3_NODE_SCRIPT_PATH={}", quote(entry.trim())),
            );
    }
    script.replace("@@VERSION@@", &crate::manifest::SERVER.version)
}

/// Login shells can print greetings, so the reply is the last line that is an object.
fn last_json(output: &str) -> Option<Value> {
    let whole = serde_json::from_str::<Value>(output.trim()).ok();
    let line = || {
        let mut lines = output.lines().rev().filter_map(|line| {
            let line = line.trim();
            serde_json::from_str::<Value>(&line[line.find('{')?..]).ok()
        });
        lines.next()
    };
    // A pretty-printed object starts at the first line that opens one.
    let block = || {
        let at = output.find("\n{").map_or(0, |at| at + 1);
        serde_json::from_str::<Value>(output[at..].trim()).ok()
    };
    whole.or_else(line).or_else(block).filter(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_have_no_gaps_left() {
        for script in [LAUNCH, PAIRING, LOG_TAIL] {
            assert!(!render(script, &SshTarget::new("box")).contains("@@"));
        }
        let stop = render(STOP, &SshTarget::new("box")).replace("@@LAUNCHER_ID@@", "");
        assert!(!stop.contains("@@"));
    }

    #[test]
    fn finds_the_reply_after_a_greeting() {
        let output = "Welcome to box {v2}\n{\"remotePort\": 4000}\n";
        assert_eq!(last_json(output).unwrap()["remotePort"], 4000);
        let pretty = "hello\n{\n  \"credential\": \"X\"\n}\n";
        assert_eq!(last_json(pretty).unwrap()["credential"], "X");
        assert!(last_json("nothing here").is_none());
    }
}
