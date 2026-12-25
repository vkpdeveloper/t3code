//! The verdict on a machine: what is wrong with it, worst first, or why it says nothing.
//!
//! Each pair of limits is where a problem starts and where it ends, so a reading that hovers near
//! one does not switch the verdict back and forth.

use crate::model::*;
use crate::state::{Entry, EntryKind};

const GIB: u64 = 1 << 30;
const MINUTE: i64 = 60_000;

/// Nine tenths busy for a minute leaves no room for more work, even before anything waits.
const BUSY_CPU: Limit = Limit { start: 0.9, end: 0.8 };
/// Linux ends programs soon after available memory falls this low. macOS reports its own level.
const SHORT_MEMORY: Limit = Limit { start: 0.05, end: 0.08 };
/// Full swap only matters while memory is short too; idle pages parked in it are normal.
const FULL_SWAP: Limit = Limit { start: 0.9, end: 0.8 };
const SHORT_MEMORY_FOR_SWAP: Limit = Limit { start: 0.15, end: 0.2 };
const LOW_DISK_END: f64 = 1.25;
/// Most CPUs slow themselves down from about 95 °C.
const HOT_CELSIUS: Limit = Limit { start: 90.0, end: 80.0 };
/// A laptop's short burst also reads 90 °C.
const HOT_FOR: i64 = 30_000;
/// macOS lists mounted disk images, which are always full, next to real drives.
const DISK_IMAGE_LIMIT: u64 = 16 * GIB;
/// A program below a fifth of what is in use does not explain the problem.
const CULPRIT_SHARE: f64 = 0.2;

struct Limit {
    start: f64,
    end: f64,
}

impl Limit {
    fn at(&self, holds: bool) -> f64 {
        if holds { self.end } else { self.start }
    }
}

/// Critical: work is failing or about to stop. Warning: work is slowed, or soon will be.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Warning,
    Critical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Critical,
    Warning,
    Good,
    Offline,
    Connecting,
    Unknown,
}

impl From<Severity> for Level {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Critical => Self::Critical,
            Severity::Warning => Self::Warning,
        }
    }
}

/// What uses the most of a resource, once it uses enough of it to matter.
#[derive(Clone, Debug, PartialEq)]
pub struct Culprit {
    pub name: String,
    /// Cores or bytes.
    pub amount: f64,
    /// It alone uses at least half of what is in use.
    pub mostly: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownService {
    pub unit: String,
    pub failed: bool,
    pub restartable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub severity: Severity,
    pub cause: Cause,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cause {
    Disk { mount: String, name: String, free: u64, total: u64 },
    Memory { available: u64, total: u64, culprit: Option<Culprit> },
    Cpu { fraction: Option<f64>, cores: u32, culprit: Option<Culprit> },
    Io { stalled_percent: Option<f64> },
    Battery { percent: u32 },
    Heat { celsius: Option<f64>, throttled: bool },
    Swap { used: u64, total: u64 },
    Services(Vec<DownService>),
    Containers(Vec<String>),
}

/// In the order problems are listed: failures that end work first, then what slows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Disk,
    Memory,
    Cpu,
    Io,
    Battery,
    Heat,
    Swap,
    Services,
    Containers,
}

impl Problem {
    pub fn kind(&self) -> Kind {
        match self.cause {
            Cause::Disk { .. } => Kind::Disk,
            Cause::Memory { .. } => Kind::Memory,
            Cause::Cpu { .. } => Kind::Cpu,
            Cause::Io { .. } => Kind::Io,
            Cause::Battery { .. } => Kind::Battery,
            Cause::Heat { .. } => Kind::Heat,
            Cause::Swap { .. } => Kind::Swap,
            Cause::Services(_) => Kind::Services,
            Cause::Containers(_) => Kind::Containers,
        }
    }

    /// Unique in its list, where only disks can appear more than once.
    pub fn key(&self) -> String {
        match &self.cause {
            Cause::Disk { mount, .. } => format!("disk:{mount}"),
            _ => format!("{:?}", self.kind()),
        }
    }

    pub fn culprit(&self) -> Option<&Culprit> {
        match &self.cause {
            Cause::Cpu { culprit, .. } | Cause::Memory { culprit, .. } => culprit.as_ref(),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SilenceKind {
    Offline,
    Connecting,
    Installing,
    Unsupported,
    Waiting,
    NoData,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reason {
    /// Its server, by name, is not connected.
    LostServer(String),
    Error(String),
}

/// Why a machine shows no live numbers.
#[derive(Clone, Debug, PartialEq)]
pub struct Silence {
    pub kind: SilenceKind,
    pub reason: Option<Reason>,
}

/// When readings that carry no average of their own went high, on the machine's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HighSince {
    sampled_at: i64,
    cpu: Option<i64>,
    heat: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Health {
    pub level: Level,
    /// Worst first.
    pub problems: Vec<Problem>,
    pub silence: Option<Silence>,
    high_since: Option<HighSince>,
}

impl Health {
    fn holds(&self, kind: Kind) -> bool {
        self.problems.iter().any(|problem| problem.kind() == kind)
    }

    /// The severity of the first problem of these kinds, to colour a number where it is shown.
    pub fn severity(&self, kinds: &[Kind]) -> Option<Severity> {
        let found = self.problems.iter().find(|problem| kinds.contains(&problem.kind()));
        found.map(|problem| problem.severity)
    }

    pub fn disk_severity(&self, mount: &str) -> Option<Severity> {
        let is_it = |cause: &Cause| matches!(cause, Cause::Disk { mount: m, .. } if m == mount);
        self.problems.iter().find(|problem| is_it(&problem.cause)).map(|it| it.severity)
    }
}

/// The one-minute average, which a glance reads better than the latest few seconds.
pub fn cpu_fraction(snapshot: &Snapshot) -> Option<f64> {
    snapshot.cpu.utilization1m.or(snapshot.cpu.utilization)
}

pub fn memory_used(snapshot: &Snapshot) -> u64 {
    snapshot.memory.total_bytes.saturating_sub(snapshot.memory.available_bytes)
}

/// None for a share of nothing.
pub fn share(part: u64, whole: u64) -> Option<f64> {
    (whole > 0).then(|| part as f64 / whole as f64)
}

pub fn disk_used(disk: &Disk) -> Option<f64> {
    share(disk.free_bytes, disk.total_bytes).map(|free| 1.0 - free)
}

pub fn percent(fraction: f64) -> i64 {
    (fraction.clamp(0.0, 1.0) * 100.0).round() as i64
}

/// The verdict on one machine. `previous` is the last one on the same machine. `pressure` is what
/// the server that runs on it says about it.
pub fn judge(entry: &Entry, previous: Option<&Health>, pressure: Option<Pressure>) -> Health {
    let Some(snapshot) = entry.snapshot() else {
        let silence = silence(entry);
        // The server keeps retrying a machine that is gone, so its card alternates between offline
        // and connecting. It stays offline, with the reason, until it answers.
        let retrying = silence.kind == SilenceKind::Connecting && silence.reason.is_none();
        if let Some(previous) = previous.filter(|it| retrying && it.level == Level::Offline) {
            return previous.clone();
        }
        let level = match silence.kind {
            SilenceKind::Offline => Level::Offline,
            SilenceKind::Connecting | SilenceKind::Installing => Level::Connecting,
            SilenceKind::Unsupported | SilenceKind::Waiting | SilenceKind::NoData => Level::Unknown,
        };
        return Health { level, problems: Vec::new(), silence: Some(silence), high_since: None };
    };
    let (problems, high_since) = find_problems(entry, snapshot, previous, pressure);
    let level = problems.first().map_or(Level::Good, |problem| problem.severity.into());
    Health { level, problems, silence: None, high_since: Some(high_since) }
}

fn silence(entry: &Entry) -> Silence {
    let error = entry.error.clone().map(Reason::Error);
    if !entry.reachable {
        if let Some(server) = &entry.lost_server {
            let reason = Some(Reason::LostServer(server.clone()));
            return Silence { kind: SilenceKind::Offline, reason };
        }
        // A server that is still being reached, or a link that has said nothing yet.
        let kind = if error.is_some() { SilenceKind::Offline } else { SilenceKind::Connecting };
        return Silence { kind, reason: error };
    }
    let status = entry.card.as_ref().map(|card| card.status);
    // An environment that answers is online even when nothing on it measures the machine.
    if entry.kind == EntryKind::Environment {
        let starting = matches!(status, Some(CardStatus::Installing | CardStatus::Connecting));
        let kind = if starting { SilenceKind::Waiting } else { SilenceKind::NoData };
        return Silence { kind, reason: None };
    }
    let kind = match status {
        None | Some(CardStatus::Online) => SilenceKind::Waiting,
        Some(CardStatus::Offline) => SilenceKind::Offline,
        Some(CardStatus::Connecting) => SilenceKind::Connecting,
        Some(CardStatus::Installing) => SilenceKind::Installing,
        Some(CardStatus::Unsupported) => SilenceKind::Unsupported,
    };
    Silence { kind, reason: error }
}

fn severity(levels: [Option<PressureLevel>; 2]) -> Option<Severity> {
    match levels.into_iter().flatten().max()? {
        PressureLevel::None => None,
        PressureLevel::Elevated => Some(Severity::Warning),
        PressureLevel::Severe => Some(Severity::Critical),
    }
}

fn culprit(
    groups: &[ProcessGroup],
    amount: impl Fn(&ProcessGroup) -> f64,
    used: f64,
) -> Option<Culprit> {
    let top = groups.first().filter(|_| used > 0.0)?;
    let amount = amount(top);
    (amount >= used * CULPRIT_SHARE).then(|| Culprit {
        name: top.name.clone(),
        amount,
        mostly: amount >= used / 2.0,
    })
}

fn is_real_volume(disk: &&Disk) -> bool {
    let is_image = disk.mount.starts_with("/Volumes/") && disk.total_bytes < DISK_IMAGE_LIMIT;
    disk.total_bytes > 0 && (disk.is_t3_storage || !is_image)
}

/// The server's own disk limits, here for every volume.
fn disk_severity(
    disk: &Disk,
    held: Option<Severity>,
    reported: Option<Severity>,
) -> Option<Severity> {
    let below = |most: u64, part: f64, holds: bool| {
        let limit = (most as f64).min(disk.total_bytes as f64 * part);
        (disk.free_bytes as f64) < if holds { limit * LOW_DISK_END } else { limit }
    };
    if reported == Some(Severity::Critical)
        || below(5 * GIB, 0.05, held == Some(Severity::Critical))
    {
        Some(Severity::Critical)
    } else if reported.is_some() || below(20 * GIB, 0.15, held.is_some()) {
        Some(Severity::Warning)
    } else {
        None
    }
}

fn down_services(services: Option<&Services>) -> Vec<DownService> {
    let Some(services) = services else { return Vec::new() };
    let watched = services.watched.iter().filter(|service| service.is_down());
    let is_watched = |unit: &String| watched.clone().any(|service| service.unit == *unit);
    let failed = services.failed_units.iter().filter(|unit| !is_watched(unit));
    watched
        .clone()
        .map(|service| DownService {
            unit: service.unit.clone(),
            failed: service.state == "failed",
            restartable: service.scope == Scope::User,
        })
        .chain(failed.map(|unit| DownService {
            unit: unit.clone(),
            failed: true,
            restartable: false,
        }))
        .collect()
}

fn find_problems(
    entry: &Entry,
    snapshot: &Snapshot,
    previous: Option<&Health>,
    host: Option<Pressure>,
) -> (Vec<Problem>, HighSince) {
    let card = entry.card.as_deref();
    let slow = card.and_then(|card| card.slow.as_ref());
    let agent = card.and_then(|card| card.pressure);
    let pressure = |of: fn(&Pressure) -> PressureLevel| {
        severity([agent.as_ref().map(of), host.as_ref().map(of)])
    };
    let holds = |kind| previous.is_some_and(|health| health.holds(kind));
    let now = snapshot.sampled_at;
    // A gap in the readings proves nothing about the time in between.
    let since = previous
        .and_then(|health| health.high_since)
        .filter(|since| now - since.sampled_at <= MINUTE);
    let memory = &snapshot.memory;
    let mut problems = Vec::new();
    let mut found = |severity, cause| problems.push(Problem { severity, cause });

    let cpu = cpu_fraction(snapshot);
    let cpu_high = cpu.is_some_and(|cpu| cpu >= BUSY_CPU.at(holds(Kind::Cpu)));
    let cpu_since = cpu_high.then(|| since.and_then(|since| since.cpu).unwrap_or(now));
    // Without the agent's one-minute average, a single high reading has to last a minute first.
    let cpu_busy = cpu_since.is_some_and(|since| {
        snapshot.cpu.utilization1m.is_some() || holds(Kind::Cpu) || now - since >= MINUTE
    });
    if let Some(severity) = pressure(|it| it.cpu).or(cpu_busy.then_some(Severity::Warning)) {
        let cores = snapshot.cpu.count;
        let used = cpu.unwrap_or(1.0) * f64::from(cores);
        let culprit = culprit(&snapshot.top_by_cpu, |group| group.cpu_cores, used);
        found(severity, Cause::Cpu { fraction: cpu, cores, culprit });
    }

    let available = share(memory.available_bytes, memory.total_bytes).unwrap_or(1.0);
    let os = card.and_then(|card| card.os_name.as_deref());
    let is_mac =
        memory.darwin_pressure_level.is_some() || os.is_some_and(|os| os.starts_with("macOS"));
    let short = !is_mac && available < SHORT_MEMORY.at(holds(Kind::Memory));
    if let Some(severity) = pressure(|it| it.memory).or(short.then_some(Severity::Warning)) {
        let used = memory_used(snapshot) as f64;
        found(
            severity,
            Cause::Memory {
                available: memory.available_bytes,
                total: memory.total_bytes,
                culprit: culprit(&snapshot.top_by_memory, |group| group.memory_bytes as f64, used),
            },
        );
    }

    let swapping = holds(Kind::Swap);
    let swap = share(memory.swap_used_bytes, memory.swap_total_bytes).unwrap_or(0.0);
    if !is_mac && swap >= FULL_SWAP.at(swapping) && available < SHORT_MEMORY_FOR_SWAP.at(swapping) {
        let (used, total) = (memory.swap_used_bytes, memory.swap_total_bytes);
        found(Severity::Warning, Cause::Swap { used, total });
    }

    if let Some(severity) = pressure(|it| it.io) {
        found(severity, Cause::Io { stalled_percent: snapshot.io_pressure_full60 });
    }

    let disks = || snapshot.disks.iter().filter(is_real_volume);
    // The server's disk pressure is about the volume that holds T3 Code's data. Where no volume is
    // marked as that one, it can only be about the fullest.
    let t3_disk =
        disks().find(|disk| disk.is_t3_storage).or_else(|| disks().min_by_key(|it| it.free_bytes));
    for disk in disks() {
        let held = previous.and_then(|health| health.disk_severity(&disk.mount));
        let is_t3 = t3_disk.is_some_and(|it| std::ptr::eq(it, disk));
        let reported = severity([host.map(|host| host.disk).filter(|_| is_t3), None]);
        if let Some(severity) = disk_severity(disk, held, reported) {
            found(
                severity,
                Cause::Disk {
                    mount: disk.mount.clone(),
                    name: disk.label.as_ref().unwrap_or(&disk.mount).clone(),
                    free: disk.free_bytes,
                    total: disk.total_bytes,
                },
            );
        }
    }

    let celsius = snapshot.cpu_temperature_celsius;
    let throttled = snapshot.thermal_throttled == Some(true);
    let hot = throttled || celsius.is_some_and(|it| it >= HOT_CELSIUS.at(holds(Kind::Heat)));
    let heat_since = hot.then(|| since.and_then(|since| since.heat).unwrap_or(now));
    // Heat slows the CPU and does not stop it, so it is never critical.
    if heat_since.is_some_and(|since| holds(Kind::Heat) || now - since >= HOT_FOR) {
        found(Severity::Warning, Cause::Heat { celsius, throttled });
    }

    if let Some(battery) = snapshot.battery.as_ref().filter(|it| !it.on_power && it.percent <= 20) {
        let severity = if battery.percent <= 10 { Severity::Critical } else { Severity::Warning };
        found(severity, Cause::Battery { percent: battery.percent });
    }

    let services = down_services(slow.and_then(|slow| slow.services.as_ref()));
    if !services.is_empty() {
        found(Severity::Warning, Cause::Services(services));
    }

    // A stopped container is often a finished job. One that keeps restarting is broken.
    let containers = slow.and_then(|slow| slow.containers.as_deref()).unwrap_or_default();
    let restarting = containers.iter().filter(|container| container.state == "restarting");
    let restarting: Vec<String> = restarting.map(|container| container.name.clone()).collect();
    if !restarting.is_empty() {
        found(Severity::Warning, Cause::Containers(restarting));
    }

    problems.sort_by_key(|problem| (std::cmp::Reverse(problem.severity), problem.kind()));
    (problems, HighSince { sampled_at: now, cpu: cpu_since, heat: heat_since })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vital {
    pub percent: Option<i64>,
    pub severity: Option<Severity>,
}

/// CPU, memory and disk in percent, to compare machines at a glance. None without live numbers.
pub fn vitals(entry: &Entry, health: &Health) -> Option<[Vital; 3]> {
    let snapshot = entry.snapshot()?;
    let vital =
        |fraction: Option<f64>, severity| Vital { percent: fraction.map(percent), severity };
    let memory = share(memory_used(snapshot), snapshot.memory.total_bytes);
    let disks = || snapshot.disks.iter().filter(is_real_volume);
    // The volume in trouble, or the one the machine's work lives on.
    let disk = disks()
        .find(|disk| {
            let first = health.problems.iter().find(|problem| problem.kind() == Kind::Disk);
            matches!(first, Some(Problem { cause: Cause::Disk { mount, .. }, .. }) if *mount == disk.mount)
        })
        .or_else(|| disks().find(|disk| disk.is_t3_storage))
        .or_else(|| disks().find(|disk| disk.mount == "/"))
        .or_else(|| disks().next());
    Some([
        vital(cpu_fraction(snapshot), health.severity(&[Kind::Cpu])),
        vital(memory, health.severity(&[Kind::Memory, Kind::Swap])),
        vital(disk.and_then(disk_used), health.severity(&[Kind::Disk])),
    ])
}
