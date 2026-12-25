//! What the server sends about machines: `packages/contracts/src/machineAgent.ts`.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;

/// The card id of the machine a server runs on.
pub const LOCAL: &str = "local";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    #[default]
    Local,
    Ssh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CardStatus {
    Connecting,
    Installing,
    Online,
    Offline,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: String,
    pub kind: CardKind,
    pub label: String,
    pub hostname: Option<String>,
    pub status: CardStatus,
    pub error: Option<String>,
    /// Absent when the server measured its own machine, which cannot be acted on.
    pub agent_version: Option<String>,
    pub os_name: Option<String>,
    pub kernel: Option<String>,
    pub t3_version: Option<String>,
    pub snapshot: Option<Snapshot>,
    pub slow: Option<Slow>,
    pub pressure: Option<Pressure>,
    pub latency_ms: Option<u64>,
    pub tailscale: Option<Tailscale>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Tailscale {
    pub direct: bool,
    pub relay: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PressureLevel {
    #[default]
    None,
    Elevated,
    Severe,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Pressure {
    pub memory: PressureLevel,
    pub cpu: PressureLevel,
    pub io: PressureLevel,
    pub disk: PressureLevel,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    /// On the machine's own clock.
    pub sampled_at: i64,
    pub uptime_seconds: u64,
    pub cpu: Cpu,
    pub memory: Memory,
    pub io_pressure_full60: Option<f64>,
    pub disks: Vec<Disk>,
    pub cpu_temperature_celsius: Option<f64>,
    pub fans_rpm: Option<Vec<i64>>,
    pub thermal_throttled: Option<bool>,
    pub battery: Option<Battery>,
    pub top_by_cpu: Vec<ProcessGroup>,
    pub top_by_memory: Vec<ProcessGroup>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cpu {
    pub count: u32,
    /// Share of all cores busy, 0 to 1, over a few seconds and over a minute.
    pub utilization: Option<f64>,
    pub utilization1m: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub zram_used_bytes: Option<u64>,
    pub darwin_pressure_level: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Disk {
    pub mount: String,
    pub label: Option<String>,
    pub free_bytes: u64,
    pub total_bytes: u64,
    #[serde(rename = "isT3Storage")]
    pub is_t3_storage: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub percent: u32,
    pub charging: bool,
    pub on_power: bool,
    pub health_percent: Option<u32>,
    pub charge_limit_percent: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProcessGroup {
    pub name: String,
    pub count: u32,
    pub cpu_cores: f64,
    pub memory_bytes: u64,
    /// Worst first.
    pub processes: Vec<Process>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub start_time_ms: u64,
}

/// What the agent looks up only now and then.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Slow {
    pub services: Option<Services>,
    pub containers: Option<Vec<Container>>,
    pub dev_servers: Option<Vec<DevServer>>,
    pub pending_updates: Option<u32>,
    pub worktrees: Option<Vec<Worktree>>,
    pub caches: Option<Vec<Cache>>,
    pub worktrees_scanned_at: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Services {
    pub failed_units: Vec<String>,
    pub watched: Vec<Service>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Service {
    pub unit: String,
    pub scope: Scope,
    pub state: String,
}

impl Service {
    pub fn is_down(&self) -> bool {
        self.state == "failed" || self.state == "inactive"
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// The only one the agent may restart.
    User,
    System,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Container {
    pub name: String,
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DevServer {
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: String,
    /// What deleting it frees.
    pub unique_bytes: u64,
    pub modified_at: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Cache {
    pub kind: CacheKind,
    pub path: String,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CacheKind {
    CargoTarget,
    Bun,
    Pnpm,
    Npm,
    CargoRegistry,
    Playwright,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub sampled_at: i64,
    pub cpu_utilization: Option<f64>,
    pub memory_used_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum MachinesEvent {
    Cards {
        cards: Vec<Card>,
        #[serde(default)]
        history: HashMap<String, Vec<HistoryPoint>>,
    },
    Card {
        card: Box<Card>,
        /// Replaces what was known, after the agent connects again.
        history: Option<Vec<HistoryPoint>>,
    },
    Sample {
        id: String,
        snapshot: Box<Snapshot>,
        pressure: Pressure,
        latency_ms: Option<u64>,
        point: Option<HistoryPoint>,
    },
    Removed {
        id: String,
    },
}

/// Machines of the servers this one is linked to, relayed for reading only.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", rename_all_fields = "camelCase")]
pub enum LinkedEvent {
    Links { links: Vec<LinkName> },
    Machines { environment_id: Arc<str>, event: MachinesEvent },
    Unreachable { environment_id: Arc<str>, message: String },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkName {
    pub environment_id: Arc<str>,
    pub label: String,
}

/// The server's own reading of its machine, for one without an agent.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSample {
    pub sampled_at: i64,
    pub cpu_utilization: Option<f64>,
    pub cpu_count: u32,
    pub available_memory_bytes: u64,
    pub total_memory_bytes: u64,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub disks: Option<Vec<Disk>>,
    pub cpu_temperature_celsius: Option<f64>,
    #[serde(default)]
    pub uptime_seconds: u64,
    pub os_name: Option<String>,
}

impl HostSample {
    /// The server measures no processes, services or worktrees, so those stay empty.
    pub fn into_card(self, label: &str, pressure: Option<Pressure>) -> Card {
        // An older server measures only the volume that holds T3 Code's data.
        let only_disk = || {
            let (free_bytes, total_bytes) = self.disk_free_bytes.zip(self.disk_total_bytes)?;
            let mount = "/".to_owned();
            Some(vec![Disk { mount, label: None, free_bytes, total_bytes, is_t3_storage: true }])
        };
        let disks = self.disks.clone().or_else(only_disk).unwrap_or_default();
        Card {
            id: LOCAL.into(),
            kind: CardKind::Local,
            label: label.into(),
            hostname: None,
            status: CardStatus::Online,
            error: None,
            agent_version: None,
            os_name: self.os_name,
            kernel: None,
            t3_version: None,
            snapshot: Some(Snapshot {
                sampled_at: self.sampled_at,
                uptime_seconds: self.uptime_seconds,
                cpu: Cpu {
                    count: self.cpu_count,
                    utilization: self.cpu_utilization,
                    utilization1m: None,
                },
                memory: Memory {
                    total_bytes: self.total_memory_bytes,
                    available_bytes: self.available_memory_bytes,
                    ..Memory::default()
                },
                disks,
                cpu_temperature_celsius: self.cpu_temperature_celsius,
                ..Snapshot::default()
            }),
            slow: None,
            pressure,
            latency_ms: None,
            tailscale: None,
        }
    }

    pub fn point(&self) -> HistoryPoint {
        HistoryPoint {
            sampled_at: self.sampled_at,
            cpu_utilization: self.cpu_utilization,
            memory_used_bytes: self.total_memory_bytes.saturating_sub(self.available_memory_bytes),
        }
    }
}
