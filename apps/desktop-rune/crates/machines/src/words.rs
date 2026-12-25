//! What the page says about a machine, in plain words.

use t3_core::App;
use t3_prefs::{t, t_in, tr};

use crate::health::*;
use crate::model::{Cache, CacheKind};
use crate::state::{Entry, EntryKind};

/// `512 GB` and `2 TB`: sizes are mostly round, so a trailing zero says nothing.
pub fn bytes(app: &App, bytes: u64) -> String {
    let tr = tr(app);
    let terabytes = bytes as f64 / (1_u64 << 40) as f64;
    let text =
        if terabytes < 1.0 { tr.bytes(bytes) } else { format!("{} TB", tr.decimal(terabytes, 1)) };
    text.replacen(".0 ", " ", 1).replacen(",0 ", " ", 1)
}

/// How long a machine has been up: `12d 4h`, `4h 10m`, `10m`.
pub fn uptime(app: &App, seconds: u64) -> String {
    let minutes = seconds / 60;
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    if days > 0 {
        t!(app, "{days}d {hours}h", days = days, hours = hours)
    } else if hours > 0 {
        t!(app, "{hours}h {minutes}m", hours = hours, minutes = minutes % 60)
    } else {
        t!(app, "{minutes}m", minutes = minutes.max(1))
    }
}

pub fn unit_name(unit: &str) -> &str {
    unit.strip_suffix(".service").unwrap_or(unit)
}

/// `project/worktree` for paths under a worktree root, the folder name otherwise.
pub fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    parts[parts.len().saturating_sub(2)..].join("/")
}

/// A systemd or Docker state. One without a plain word stays as the machine sent it.
pub fn state(app: &App, state: &str) -> String {
    match state {
        "active" | "running" => t!(app, "Running"),
        "inactive" | "exited" => t!(app, "Stopped"),
        "failed" => t!(app, "Failed"),
        "restarting" => t!(app, "Restarting"),
        other => other.to_owned(),
    }
}

pub fn cache(app: &App, cache: &Cache) -> String {
    match cache.kind {
        CacheKind::CargoTarget => {
            let project = cache.path.strip_suffix("/target").unwrap_or(&cache.path);
            t!(app, "Cargo build in {name}", name = short_path(project))
        }
        CacheKind::CargoRegistry => t!(app, "Cargo registry"),
        CacheKind::Bun => "Bun".into(),
        CacheKind::Pnpm => "pnpm".into(),
        CacheKind::Npm => "npm".into(),
        CacheKind::Playwright => "Playwright".into(),
    }
}

/// The verdict in a word, so it never relies on colour.
pub fn level(app: &App, level: Level) -> String {
    let health = |word| t_in(app, "health of a computer", word, &[]);
    match level {
        Level::Critical => health("Critical"),
        Level::Warning => health("Warning"),
        Level::Good => health("Healthy"),
        Level::Offline => t!(app, "Offline"),
        Level::Connecting => t!(app, "Connecting…"),
        Level::Unknown => health("No live data"),
    }
}

/// What the machine is, how long it has run, and the environment it is relayed through.
pub fn summary(app: &App, entry: &Entry) -> String {
    let up = entry.snapshot().map(|it| it.uptime_seconds).filter(|seconds| *seconds > 0);
    let parts = [
        (entry.kind == EntryKind::Ssh).then(|| "SSH".to_owned()),
        entry.card.as_ref().and_then(|card| card.os_name.clone()),
        up.map(|seconds| t!(app, "Up {duration}", duration = uptime(app, seconds))),
        entry.via.as_ref().map(|name| t!(app, "via {name}", name = name)),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

fn with_culprit(app: &App, problem: String, culprit: Option<&Culprit>) -> String {
    match culprit {
        None => problem,
        Some(Culprit { name, mostly: true, .. }) => {
            t!(app, "{problem}, mostly {name}", problem = problem, name = name)
        }
        Some(Culprit { name, .. }) => {
            t!(app, "{problem}, {name} uses the most", problem = problem, name = name)
        }
    }
}

/// The problem with its number and what causes it.
pub fn problem(app: &App, problem: &Problem) -> String {
    let critical = problem.severity == Severity::Critical;
    match &problem.cause {
        Cause::Cpu { fraction, culprit, .. } => {
            let text = match fraction.map(percent) {
                None => t!(app, "CPU overloaded"),
                Some(it) if critical => t!(app, "CPU overloaded at {percent}%", percent = it),
                Some(it) => t!(app, "CPU at {percent}%", percent = it),
            };
            with_culprit(app, text, culprit.as_ref())
        }
        Cause::Memory { available, culprit, .. } => {
            let free = bytes(app, *available);
            let text = if critical {
                t!(app, "Almost out of memory: {free} left", free = free)
            } else {
                t!(app, "Low on memory: {free} left", free = free)
            };
            with_culprit(app, text, culprit.as_ref())
        }
        Cause::Swap { used, total } => {
            let (used, total) = (bytes(app, *used), bytes(app, *total));
            t!(app, "Swap almost full: {used} of {total}", used = used, total = total)
        }
        Cause::Io { stalled_percent: None } => t!(app, "Slow disk: work is waiting for it"),
        Cause::Io { stalled_percent: Some(percent) } => {
            let percent = percent.round() as i64;
            t!(app, "Slow disk: work waited {percent}% of the last minute", percent = percent)
        }
        Cause::Disk { name, free, .. } => {
            let free = bytes(app, *free);
            if critical {
                t!(app, "Disk almost full: {free} left on {name}", free = free, name = name)
            } else {
                t!(app, "Disk filling up: {free} left on {name}", free = free, name = name)
            }
        }
        Cause::Heat { celsius: None, .. } => t!(app, "Heat is slowing the CPU"),
        Cause::Heat { celsius: Some(celsius), throttled } => {
            let degrees = celsius.round() as i64;
            if *throttled {
                t!(app, "Heat is slowing the CPU: {degrees} °C", degrees = degrees)
            } else {
                t!(app, "Running hot: {degrees} °C", degrees = degrees)
            }
        }
        Cause::Battery { percent } => {
            t!(app, "Battery at {percent}% and not plugged in", percent = *percent)
        }
        Cause::Services(services) => match services.as_slice() {
            [only] if only.failed => {
                t!(app, "Service {name} failed", name = unit_name(&only.unit))
            }
            [only] => t!(app, "Service {name} is not running", name = unit_name(&only.unit)),
            many => {
                let names = join(many.iter().map(|service| unit_name(&service.unit)));
                t!(app, "{count} services are down: {names}", count = many.len(), names = names)
            }
        },
        Cause::Containers(names) => match names.as_slice() {
            [name] => t!(app, "Container {name} keeps restarting", name = name),
            names => t!(
                app,
                "{count} containers keep restarting: {names}",
                count = names.len(),
                names = names.join(", ")
            ),
        },
    }
}

fn join<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

/// What the title leaves out, where there is anything to add.
pub fn problem_detail(app: &App, problem: &Problem) -> Option<String> {
    match &problem.cause {
        Cause::Cpu { culprit, cores, .. } => {
            let culprit = culprit.as_ref()?;
            let used = tr(app).decimal(culprit.amount, 1);
            let used = used.strip_suffix(".0").or(used.strip_suffix(",0")).unwrap_or(&used);
            Some(t!(
                app,
                "{name} uses {cores} of {count, plural, one {{count} core} other {{count} cores}}",
                name = &culprit.name,
                cores = used,
                count = *cores,
            ))
        }
        Cause::Memory { culprit, total, .. } => {
            let culprit = culprit.as_ref()?;
            let (used, total) = (bytes(app, culprit.amount as u64), bytes(app, *total));
            let name = &culprit.name;
            Some(t!(app, "{name} uses {used} of {total}", name = name, used = used, total = total))
        }
        Cause::Swap { .. } => {
            Some(t!(app, "Memory is short too. When both run out, the system ends programs."))
        }
        Cause::Disk { free, total, .. } => {
            let used = percent(1.0 - share(*free, *total)?);
            Some(t!(app, "{percent}% of {total} used", percent = used, total = bytes(app, *total)))
        }
        Cause::Services(services) => {
            let ours = services.iter().filter(|service| !service.restartable);
            let names = join(ours.map(|service| unit_name(&service.unit)));
            (!names.is_empty())
                .then(|| t!(app, "Restart {names} on the machine itself.", names = names))
        }
        Cause::Containers(_) => Some(t!(app, "Its log on the machine shows why.")),
        Cause::Io { .. } | Cause::Heat { .. } | Cause::Battery { .. } => None,
    }
}

/// What ssh prints last, what a server says when a connection it had stops, and what this app says
/// when a server does not answer, in plain words.
pub(crate) fn plain_reason(error: &str) -> Option<&'static str> {
    let error = error.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
    let closed = error.split_once("connection ").is_some_and(|(_, rest)| rest.contains("closed"));
    if has(&["timed out", "stopped answering", "did not answer"]) {
        Some("Did not answer in time")
    } else if error.starts_with("failed to fetch remote environment") {
        Some("Could not be reached")
    } else if has(&["returned undeclared status"]) {
        Some("T3 Code on it is not answering")
    } else if has(&["connection refused"]) {
        Some("Refused the SSH connection")
    } else if has(&["permission denied"]) {
        Some("Did not accept the SSH key")
    } else if has(&["host key verification failed"]) {
        Some("Its SSH host key is new or has changed")
    } else if has(&["could not resolve", "not known", "no address"]) {
        Some("Its address was not found")
    } else if has(&["no route to host", "network is", "host is down"]) {
        Some("No network route to it")
    } else if closed || has(&["closed by", "connection reset", "broken pipe"]) {
        Some("The connection closed")
    } else {
        None
    }
}

/// Why a machine shows no live numbers, in a few words.
pub fn silence(app: &App, silence: &Silence) -> String {
    let reason = || {
        Some(match silence.reason.as_ref()? {
            Reason::LostServer(name) => {
                t!(app, "Reached through {name}, which is not connected", name = name)
            }
            Reason::Error(error) => match plain_reason(error) {
                Some(plain) => t(app, plain, &[]),
                None => error.clone(),
            },
        })
    };
    match silence.kind {
        SilenceKind::Offline => reason().unwrap_or_else(|| t!(app, "Offline")),
        SilenceKind::Connecting => reason().unwrap_or_else(|| t!(app, "Connecting…")),
        SilenceKind::Installing => t!(app, "Installing the machine agent…"),
        SilenceKind::Unsupported => reason().unwrap_or_else(|| t!(app, "Not supported")),
        SilenceKind::Waiting => t!(app, "Waiting for the first reading"),
        SilenceKind::NoData => t!(app, "Online, but sends no live data"),
    }
}

/// The error as it was worded, where [`silence`] says it more plainly.
pub fn silence_detail(silence: &Silence) -> Option<&str> {
    match silence.reason.as_ref()? {
        Reason::Error(error) => plain_reason(error).map(|_| error.as_str()),
        Reason::LostServer(_) => None,
    }
}
