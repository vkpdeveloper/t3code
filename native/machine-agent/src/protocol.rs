//! NDJSON messages, mirrored by `packages/contracts/src/machineAgent.ts`. Every message carries
//! `v` and `type`; readers ignore unknown fields, and a value a platform cannot provide is null.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub cpu_pressure: bool,
    pub memory_pressure: bool,
    pub io_pressure: bool,
    pub temperature: bool,
    pub fans: bool,
    pub thermal_throttle: bool,
    pub battery: bool,
    pub services: bool,
    pub containers: bool,
    pub pending_updates: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub agent_version: &'static str,
    pub protocol_version: u32,
    pub os: &'static str,
    pub os_name: Option<String>,
    pub kernel: Option<String>,
    pub arch: &'static str,
    pub hostname: Option<String>,
    pub capabilities: Capabilities,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cpu {
    pub count: usize,
    /// Share of all cores busy over the last interval, 0 to 1.
    pub utilization: Option<f64>,
    /// The same, averaged over the last minute.
    pub utilization_1m: Option<f64>,
    pub load_average: Option<[f64; 3]>,
    /// Linux PSI `some avg60`, in percent.
    pub pressure_some_60: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_used_bytes: u64,
    pub zram_used_bytes: Option<u64>,
    /// Linux PSI `some avg10` and `full avg10`, in percent.
    pub pressure_some_10: Option<f64>,
    pub pressure_full_10: Option<f64>,
    /// macOS `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical.
    pub darwin_pressure_level: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    pub mount: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_time_ms: u64,
}

/// Processes grouped by name. Never carries command lines.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessGroup {
    pub name: String,
    pub count: usize,
    /// CPU cores in use, averaged over the last 10 s.
    pub cpu_cores: f64,
    pub memory_bytes: u64,
    /// The heaviest members, so T3 can map them to threads or end them.
    pub processes: Vec<ProcessIdentity>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub on_power: bool,
    pub health_percent: Option<u8>,
    pub charge_limit_percent: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub sampled_at: u64,
    pub uptime_seconds: u64,
    pub cpu: Cpu,
    pub memory: Memory,
    /// Linux PSI `full avg60`, in percent.
    pub io_pressure_full_60: Option<f64>,
    pub disks: Vec<Disk>,
    pub cpu_temperature_celsius: Option<f64>,
    pub fans_rpm: Option<Vec<u32>>,
    /// The CPU ran slower because of heat during the last interval.
    pub thermal_throttled: Option<bool>,
    pub battery: Option<Battery>,
    pub top_by_cpu: Vec<ProcessGroup>,
    pub top_by_memory: Vec<ProcessGroup>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPoint {
    pub sampled_at: u64,
    pub cpu_utilization: Option<f64>,
    pub memory_used_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceState {
    pub unit: String,
    pub scope: &'static str,
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Services {
    pub failed_units: Vec<String>,
    pub watched: Vec<ServiceState>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Container {
    pub name: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DevServer {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Worktree {
    pub path: String,
    pub total_bytes: u64,
    /// Bytes in files with a single link, which deleting the worktree frees.
    pub unique_bytes: u64,
    pub modified_at: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cache {
    /// `cargo-target`, `bun`, `pnpm`, `npm`, `cargo-registry` or `playwright`.
    pub kind: &'static str,
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slow {
    pub services: Option<Services>,
    pub containers: Option<Vec<Container>>,
    pub dev_servers: Option<Vec<DevServer>>,
    pub pending_updates: Option<u32>,
    pub worktrees: Option<Vec<Worktree>>,
    pub caches: Option<Vec<Cache>>,
    pub worktrees_scanned_at: Option<u64>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Outgoing<'a> {
    Hello(&'a Hello),
    Snapshot(&'a Snapshot),
    #[serde(rename_all = "camelCase")]
    History {
        request_id: &'a str,
        points: &'a [HistoryPoint],
    },
    Slow(&'a Slow),
    #[serde(rename_all = "camelCase")]
    Done {
        request_id: &'a str,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        request_id: Option<&'a str>,
        message: &'a str,
    },
}

/// One NDJSON line with the protocol version stamped on.
pub fn encode(message: &Outgoing) -> String {
    let mut value = serde_json::to_value(message).unwrap_or_default();
    if let Some(object) = value.as_object_mut() {
        object.insert("v".into(), PROTOCOL_VERSION.into());
    }
    let mut line = value.to_string();
    line.push('\n');
    line
}

#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub worktree_roots: Vec<String>,
    pub watched_services: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    #[serde(rename_all = "camelCase")]
    Subscribe { interval_ms: u64 },
    #[serde(rename_all = "camelCase")]
    ReadHistory { request_id: String, window_ms: u64 },
    #[serde(rename_all = "camelCase")]
    Refresh {
        request_id: String,
        what: RefreshKind,
    },
    #[serde(rename_all = "camelCase")]
    Configure {
        worktree_roots: Vec<String>,
        watched_services: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    KillProcess {
        request_id: String,
        pid: u32,
        start_time_ms: u64,
    },
    #[serde(rename_all = "camelCase")]
    DeleteWorktree { request_id: String, path: String },
    #[serde(rename_all = "camelCase")]
    CleanTarget { request_id: String, path: String },
    #[serde(rename_all = "camelCase")]
    RestartService { request_id: String, unit: String },
    /// Sent by `install` so an upgraded binary takes over.
    Shutdown,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum RefreshKind {
    Worktrees,
    Updates,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_version_the_server_bundles() {
        let contract = include_str!("../../../packages/contracts/src/machineAgent.ts");
        let expected = format!("MACHINE_AGENT_VERSION = \"{}\";", env!("CARGO_PKG_VERSION"));
        assert!(
            contract.contains(&expected),
            "update MACHINE_AGENT_VERSION to match Cargo.toml"
        );
    }

    #[test]
    fn stamps_the_version_and_type() {
        let line = encode(&Outgoing::Done { request_id: "r1" });
        assert_eq!(line, "{\"requestId\":\"r1\",\"type\":\"done\",\"v\":1}\n");
    }

    #[test]
    fn decodes_commands_and_ignores_unknown_fields() {
        let command: Command =
            serde_json::from_str(r#"{"v":1,"type":"subscribe","intervalMs":5000,"extra":true}"#)
                .unwrap();
        assert!(matches!(command, Command::Subscribe { interval_ms: 5000 }));
        let command: Command =
            serde_json::from_str(r#"{"v":1,"type":"refresh","requestId":"a","what":"worktrees"}"#)
                .unwrap();
        assert!(matches!(
            command,
            Command::Refresh {
                what: RefreshKind::Worktrees,
                ..
            }
        ));
    }
}
