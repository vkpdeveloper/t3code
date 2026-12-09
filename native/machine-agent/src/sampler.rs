//! Fast metrics, read every few seconds and kept for an hour.

use crate::protocol::{
    Battery, Capabilities, Cpu, Disk, HistoryPoint, Memory, ProcessGroup, ProcessIdentity, Snapshot,
};
use host_metrics::{linux, memory_pressure_level, unix_time_ms};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::{Disks, ProcessRefreshKind, ProcessesToUpdate, System};

pub const SAMPLE_INTERVAL: Duration = Duration::from_secs(5);
const HISTORY_RETENTION_MS: u64 = 60 * 60_000;
const HISTORY_BUCKET_MS: u64 = 30_000;
const DISK_RELIST_INTERVAL: Duration = Duration::from_secs(60);
const MAC_POWER_INTERVAL: Duration = Duration::from_secs(60);
const TOP_GROUPS: usize = 3;
const GROUP_IDENTITIES: usize = 8;

// Local storage filesystems; the same list the server's HostResources uses.
const LINUX_STORAGE_FS_TYPES: [&str; 20] = [
    "ext2", "ext3", "ext4", "xfs", "btrfs", "f2fs", "jfs", "reiserfs", "vfat", "exfat", "ntfs",
    "ntfs3", "fuseblk", "bcachefs", "apfs", "hfs", "hfsplus", "ufs", "nilfs2", "drvfs",
];
const LINUX_IGNORED_MOUNT_PREFIXES: [&str; 15] = [
    "/boot",
    "/efi",
    "/recovery",
    "/snap",
    "/dev",
    "/proc",
    "/sys",
    "/run",
    "/etc",
    "/usr",
    "/var/lib/docker",
    "/var/lib/containers",
    "/var/lib/kubelet",
    "/var/lib/snapd",
    "/var/snap",
];

pub struct Sampler {
    root: PathBuf,
    system: System,
    disks: Disks,
    disks_listed_at: Instant,
    previous_group_cpu: HashMap<String, f64>,
    throttle_count: Option<u64>,
    mac_power: Option<(Instant, Option<Battery>, Option<bool>)>,
    history: VecDeque<HistoryPoint>,
}

impl Sampler {
    pub fn new() -> Self {
        let mut system = System::new();
        system.refresh_cpu_usage();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
        let root = PathBuf::from("/");
        Self {
            throttle_count: linux::read_thermal_throttle_count(&root),
            root,
            system,
            disks: Disks::new_with_refreshed_list(),
            disks_listed_at: Instant::now(),
            previous_group_cpu: HashMap::new(),
            mac_power: None,
            history: VecDeque::new(),
        }
    }

    pub fn capabilities(&self) -> Capabilities {
        let linux = cfg!(target_os = "linux");
        let psi = |kind| linux::read_psi(&self.root, kind).is_some();
        Capabilities {
            cpu_pressure: psi("cpu"),
            memory_pressure: psi("memory") || cfg!(target_os = "macos"),
            io_pressure: psi("io"),
            temperature: linux::read_cpu_temperature(&self.root).is_some(),
            fans: linux::read_fans_rpm(&self.root).is_some(),
            thermal_throttle: self.throttle_count.is_some() || cfg!(target_os = "macos"),
            battery: linux::read_battery(&self.root).is_some() || mac_battery().is_some(),
            services: linux && Path::new("/run/systemd/system").exists(),
            containers: crate::slow::docker_socket().is_some(),
            pending_updates: crate::slow::update_command().is_some(),
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            process_refresh_kind(),
        );
        if self.disks_listed_at.elapsed() >= DISK_RELIST_INTERVAL {
            self.disks.refresh(true);
            self.disks_listed_at = Instant::now();
        } else {
            for disk in self.disks.list_mut() {
                disk.refresh();
            }
        }

        let sampled_at = unix_time_ms();
        let cpu_count = self.system.cpus().len().max(1);
        let utilization = (f64::from(self.system.global_cpu_usage()) / 100.0).clamp(0.0, 1.0);
        let memory_total = self.system.total_memory();
        let memory_available = self.system.available_memory().min(memory_total);
        self.record(HistoryPoint {
            sampled_at,
            cpu_utilization: Some(utilization),
            memory_used_bytes: memory_total - memory_available,
        });

        let load = System::load_average();
        let cpu_psi = linux::read_psi(&self.root, "cpu");
        let memory_psi = linux::read_psi(&self.root, "memory");
        let io_psi = linux::read_psi(&self.root, "io");
        let (top_by_cpu, top_by_memory) = self.top_processes();
        let (battery, thermal_throttled) = self.power();

        Snapshot {
            sampled_at,
            uptime_seconds: System::uptime(),
            cpu: Cpu {
                count: cpu_count,
                utilization: Some(utilization),
                utilization_1m: self.average_utilization(sampled_at, 60_000),
                load_average: (!cfg!(windows)).then_some([load.one, load.five, load.fifteen]),
                pressure_some_60: cpu_psi.and_then(|psi| psi.some_avg60),
            },
            memory: Memory {
                total_bytes: memory_total,
                available_bytes: memory_available,
                swap_total_bytes: self.system.total_swap(),
                swap_used_bytes: self.system.used_swap(),
                zram_used_bytes: linux::read_zram_used_bytes(&self.root),
                pressure_some_10: memory_psi.and_then(|psi| psi.some_avg10),
                pressure_full_10: memory_psi.and_then(|psi| psi.full_avg10),
                darwin_pressure_level: memory_pressure_level(),
            },
            io_pressure_full_60: io_psi.and_then(|psi| psi.full_avg60),
            disks: self.disks(),
            cpu_temperature_celsius: linux::read_cpu_temperature(&self.root),
            fans_rpm: linux::read_fans_rpm(&self.root),
            thermal_throttled,
            battery,
            top_by_cpu,
            top_by_memory,
        }
    }

    fn record(&mut self, point: HistoryPoint) {
        self.history.push_back(point);
        while self
            .history
            .front()
            .is_some_and(|oldest| point.sampled_at - oldest.sampled_at > HISTORY_RETENTION_MS)
        {
            self.history.pop_front();
        }
    }

    fn average_utilization(&self, now: u64, window_ms: u64) -> Option<f64> {
        let values: Vec<f64> = self
            .history
            .iter()
            .rev()
            .take_while(|point| now - point.sampled_at <= window_ms)
            .filter_map(|point| point.cpu_utilization)
            .collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    }

    /// The last `window_ms`, one point per 30 s: mean CPU and peak memory in each bucket.
    pub fn history(&self, window_ms: u64) -> Vec<HistoryPoint> {
        downsample(&self.history, unix_time_ms(), window_ms, HISTORY_BUCKET_MS)
    }

    fn top_processes(&mut self) -> (Vec<ProcessGroup>, Vec<ProcessGroup>) {
        struct Group {
            cpu: f64,
            memory: u64,
            members: Vec<(f64, u64, ProcessIdentity)>,
        }
        let mut groups: HashMap<String, Group> = HashMap::new();
        for (pid, process) in self.system.processes() {
            let name = process.name().to_string_lossy();
            if name.is_empty() {
                continue;
            }
            let cpu = f64::from(process.cpu_usage()) / 100.0;
            let memory = process.memory();
            let group = groups.entry(name.into_owned()).or_insert(Group {
                cpu: 0.0,
                memory: 0,
                members: Vec::new(),
            });
            group.cpu += cpu;
            group.memory += memory;
            group.members.push((
                cpu,
                memory,
                ProcessIdentity {
                    pid: pid.as_u32(),
                    start_time_ms: process.start_time() * 1000,
                },
            ));
        }
        // Each reading covers one interval; averaging two gives the last 10 s.
        let current_cpu: HashMap<String, f64> = groups
            .iter()
            .map(|(name, group)| (name.clone(), group.cpu))
            .collect();
        let averaged = |name: &str, cpu: f64| match self.previous_group_cpu.get(name) {
            Some(previous) => (previous + cpu) / 2.0,
            None => cpu,
        };
        let mut rows: Vec<(String, f64, Group)> = groups
            .into_iter()
            .map(|(name, group)| {
                let cpu = averaged(&name, group.cpu);
                (name, cpu, group)
            })
            .collect();
        self.previous_group_cpu = current_cpu;

        let to_group = |(name, cpu, group): &(String, f64, Group), by_cpu: bool| {
            let mut members = group.members.clone();
            if by_cpu {
                members.sort_by(|a, b| b.0.total_cmp(&a.0));
            } else {
                members.sort_by(|a, b| b.1.cmp(&a.1));
            }
            ProcessGroup {
                name: host_metrics::truncate_utf8(name.clone(), 64),
                count: members.len(),
                cpu_cores: (cpu * 100.0).round() / 100.0,
                memory_bytes: group.memory,
                processes: members
                    .into_iter()
                    .take(GROUP_IDENTITIES)
                    .map(|(_, _, identity)| identity)
                    .collect(),
            }
        };
        rows.sort_by(|a, b| b.1.total_cmp(&a.1));
        let by_cpu = rows
            .iter()
            .take(TOP_GROUPS)
            .filter(|row| row.1 >= 0.01)
            .map(|row| to_group(row, true))
            .collect();
        rows.sort_by(|a, b| b.2.memory.cmp(&a.2.memory));
        let by_memory = rows
            .iter()
            .take(TOP_GROUPS)
            .map(|row| to_group(row, false))
            .collect();
        (by_cpu, by_memory)
    }

    fn disks(&self) -> Vec<Disk> {
        let mut disks: Vec<(String, Disk)> = Vec::new();
        for disk in self.disks.list() {
            let mount = disk.mount_point().to_string_lossy().into_owned();
            let fs = disk.file_system().to_string_lossy().into_owned();
            if disk.total_space() == 0 || !keeps_mount(&mount, &fs) {
                continue;
            }
            let device = disk.name().to_string_lossy().into_owned();
            let entry = Disk {
                mount: mount.clone(),
                label: None,
                free_bytes: disk.available_space(),
                total_bytes: disk.total_space(),
            };
            // Bind mounts and btrfs subvolumes share a device; keep the shortest mount.
            match disks.iter_mut().find(|(known, _)| *known == device) {
                Some((_, known)) if mount.len() < known.mount.len() => *known = entry,
                Some(_) => {}
                None => disks.push((device, entry)),
            }
        }
        disks.sort_by(|a, b| a.1.mount.cmp(&b.1.mount));
        disks.into_iter().map(|(_, disk)| disk).take(16).collect()
    }

    /// Battery and whether heat slowed the CPU since the last sample.
    fn power(&mut self) -> (Option<Battery>, Option<bool>) {
        if cfg!(target_os = "macos") {
            // pmset and ioreg are processes; once a minute is plenty for both.
            if let Some((at, battery, throttled)) = &self.mac_power
                && at.elapsed() < MAC_POWER_INTERVAL
            {
                return (battery.clone(), *throttled);
            }
            let battery = mac_battery();
            let throttled = mac_cpu_speed_limit().map(|limit| limit < 100);
            self.mac_power = Some((Instant::now(), battery.clone(), throttled));
            return (battery, throttled);
        }
        let count = linux::read_thermal_throttle_count(&self.root);
        let throttled = match (self.throttle_count, count) {
            (Some(before), Some(now)) => Some(now > before),
            (_, Some(_)) => Some(false),
            _ => None,
        };
        self.throttle_count = count;
        let battery = linux::read_battery(&self.root).map(|battery| Battery {
            percent: battery.percent,
            charging: battery.charging,
            on_power: battery.on_power,
            health_percent: battery.health_percent,
            charge_limit_percent: battery.charge_limit_percent,
        });
        (battery, throttled)
    }
}

fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .without_tasks()
}

fn keeps_mount(mount: &str, fs: &str) -> bool {
    if cfg!(target_os = "macos") {
        // The data volume shares the root's APFS container, so `/` already counts it.
        return mount == "/" || (mount.starts_with("/Volumes/") && fs != "autofs");
    }
    LINUX_STORAGE_FS_TYPES.contains(&fs)
        && !LINUX_IGNORED_MOUNT_PREFIXES
            .iter()
            .any(|prefix| mount == *prefix || mount.starts_with(&format!("{prefix}/")))
}

pub fn downsample(
    history: &VecDeque<HistoryPoint>,
    now: u64,
    window_ms: u64,
    bucket_ms: u64,
) -> Vec<HistoryPoint> {
    let since = now.saturating_sub(window_ms);
    let mut points: Vec<HistoryPoint> = Vec::new();
    let mut sums = (0.0, 0usize);
    for point in history.iter().filter(|point| point.sampled_at >= since) {
        let bucket = point.sampled_at / bucket_ms * bucket_ms;
        if points.last().is_none_or(|last| last.sampled_at != bucket) {
            sums = (0.0, 0);
            points.push(HistoryPoint {
                sampled_at: bucket,
                cpu_utilization: None,
                memory_used_bytes: 0,
            });
        }
        let last = points.last_mut().expect("pushed above");
        if let Some(cpu) = point.cpu_utilization {
            sums = (sums.0 + cpu, sums.1 + 1);
            last.cpu_utilization = Some(sums.0 / sums.1 as f64);
        }
        last.memory_used_bytes = last.memory_used_bytes.max(point.memory_used_bytes);
    }
    points
}

fn run(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn mac_battery() -> Option<Battery> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    parse_ioreg_battery(&run("/usr/sbin/ioreg", &["-rn", "AppleSmartBattery"])?)
}

fn mac_cpu_speed_limit() -> Option<u32> {
    let output = run("/usr/bin/pmset", &["-g", "therm"])?;
    output
        .lines()
        .find_map(|line| line.trim().strip_prefix("CPU_Speed_Limit"))
        .and_then(|rest| rest.trim_start_matches([' ', '=']).trim().parse().ok())
}

fn parse_ioreg_battery(text: &str) -> Option<Battery> {
    // Top-level keys print as `  |   "Key" = value`; nested dicts as `"Key"=value` inside braces.
    let field = |key: &str| {
        let needle = format!("\"{key}\"");
        text.match_indices(&needle).find_map(|(index, _)| {
            let value = text[index + needle.len()..]
                .trim_start_matches(' ')
                .strip_prefix('=')?
                .trim_start_matches(' ');
            let end = value.find([',', '}', ')', '\n']).unwrap_or(value.len());
            Some(value[..end].trim().to_string())
        })
    };
    let number = |key: &str| field(key)?.parse::<i64>().ok();
    let yes = |key: &str| field(key).map(|value| value == "Yes");
    let current = number("CurrentCapacity")?;
    let max = number("MaxCapacity").filter(|max| *max > 0)?;
    // Apple silicon reports CurrentCapacity as a percent with MaxCapacity 100.
    let percent = ((current as f64 / max as f64) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8;
    let raw_max = number("AppleRawMaxCapacity").or(number("NominalChargeCapacity"));
    let design = number("DesignCapacity");
    let health_percent = match (raw_max, design) {
        (Some(full), Some(design)) if full > 0 && design > 0 => {
            Some(((full as f64 / design as f64) * 100.0).round().min(100.0) as u8)
        }
        _ => None,
    };
    Some(Battery {
        percent,
        charging: yes("IsCharging").unwrap_or(false),
        on_power: yes("ExternalConnected").unwrap_or(false),
        health_percent,
        // macOS keeps its optimized charging limit private.
        charge_limit_percent: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(sampled_at: u64, cpu: f64, memory: u64) -> HistoryPoint {
        HistoryPoint {
            sampled_at,
            cpu_utilization: Some(cpu),
            memory_used_bytes: memory,
        }
    }

    #[test]
    fn downsamples_into_mean_cpu_and_peak_memory() {
        let history: VecDeque<_> = [
            point(0, 0.9, 1),
            point(60_000, 0.2, 5),
            point(65_000, 0.4, 3),
            point(95_000, 0.6, 2),
        ]
        .into();
        let points = downsample(&history, 100_000, 50_000, 30_000);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].sampled_at, 60_000);
        assert!((points[0].cpu_utilization.unwrap() - 0.3).abs() < 1e-9);
        assert_eq!(points[0].memory_used_bytes, 5);
        assert_eq!(points[1].sampled_at, 90_000);
    }

    #[test]
    fn keeps_local_storage_mounts_only() {
        if cfg!(target_os = "linux") {
            assert!(keeps_mount("/", "btrfs"));
            assert!(keeps_mount("/home", "ext4"));
            assert!(!keeps_mount("/boot", "vfat"));
            assert!(!keeps_mount("/var/lib/docker/overlay2/x", "ext4"));
            assert!(!keeps_mount("/mnt/share", "nfs4"));
        }
    }

    #[test]
    fn parses_an_apple_silicon_battery() {
        // Trimmed from `ioreg -rn AppleSmartBattery` on an M-series MacBook Air.
        let text = r#"+-o AppleSmartBattery  <class AppleSmartBattery>
  {
    "ExternalConnected" = Yes
    "MaxCapacity" = 100
    "CurrentCapacity" = 80
    "BatteryData" = {"CurrentCapacity"=80,"AppleRawMaxCapacity"=4338,"AppleRawCurrentCapacity"=3392,"DesignCapacity"=4629,"MaxCapacity"=100}
    "IsCharging" = No
  }
"#
        .replace("\n    \"", "\n  |   \"");
        let battery = parse_ioreg_battery(&text).unwrap();
        assert_eq!(battery.percent, 80);
        assert!(battery.on_power && !battery.charging);
        assert_eq!(battery.health_percent, Some(94));
        assert!(parse_ioreg_battery("").is_none());
    }
}
