//! Linux procfs and sysfs readers. Each takes the filesystem root so tests can point it at a
//! fixture tree. They compile everywhere and return `None` where the files do not exist.

use std::fs;
use std::path::{Path, PathBuf};

/// One `/proc/pressure/*` file, in percent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Psi {
    pub some_avg10: Option<f64>,
    pub some_avg60: Option<f64>,
    pub full_avg10: Option<f64>,
    pub full_avg60: Option<f64>,
}

pub fn parse_psi(text: &str) -> Psi {
    let mut psi = Psi::default();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let kind = fields.next();
        for field in fields {
            let Some((key, value)) = field.split_once('=') else {
                continue;
            };
            let Ok(value) = value.parse::<f64>() else {
                continue;
            };
            match (kind, key) {
                (Some("some"), "avg10") => psi.some_avg10 = Some(value),
                (Some("some"), "avg60") => psi.some_avg60 = Some(value),
                (Some("full"), "avg10") => psi.full_avg10 = Some(value),
                (Some("full"), "avg60") => psi.full_avg60 = Some(value),
                _ => {}
            }
        }
    }
    psi
}

pub fn read_psi(root: &Path, kind: &str) -> Option<Psi> {
    let text = fs::read_to_string(root.join("proc/pressure").join(kind)).ok()?;
    Some(parse_psi(&text))
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_string())
}

fn read_number(path: &Path) -> Option<i64> {
    read_trimmed(path)?.parse().ok()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    paths.sort();
    paths
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
}

// Same rules as the server's HostResources: hwmon drivers for the CPU package or cores, not
// the chipset, GPU or drives, then thermal zones some VMs and ARM boards expose instead.
const CPU_HWMON_NAMES: [&str; 6] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "cpu_thermal",
    "cpu-thermal",
    "soc_thermal",
];

fn milli_celsius(path: &Path) -> Option<f64> {
    let value = read_number(path)? as f64 / 1000.0;
    // Disconnected sensors read 0 or absurd values.
    (value > 0.0 && value < 150.0).then_some(value)
}

fn hottest(readings: impl Iterator<Item = f64>) -> Option<f64> {
    readings.fold(None, |hottest, value| {
        Some(hottest.map_or(value, |h: f64| h.max(value)))
    })
}

pub fn read_cpu_temperature(root: &Path) -> Option<f64> {
    let hwmon = entries(&root.join("sys/class/hwmon"));
    let from_hwmon = hottest(
        hwmon
            .iter()
            .filter(|dir| {
                read_trimmed(&dir.join("name"))
                    .is_some_and(|name| CPU_HWMON_NAMES.contains(&name.as_str()))
            })
            .flat_map(|dir| entries(dir))
            .filter(|file| {
                let name = file_name(file);
                name.starts_with("temp") && name.ends_with("_input")
            })
            .filter_map(|file| milli_celsius(&file)),
    );
    if from_hwmon.is_some() {
        return from_hwmon.map(f64::round);
    }
    hottest(
        entries(&root.join("sys/class/thermal"))
            .iter()
            .filter(|dir| file_name(dir).starts_with("thermal_zone"))
            .filter(|dir| {
                read_trimmed(&dir.join("type")).is_some_and(|kind| {
                    let kind = kind.to_ascii_lowercase();
                    kind.starts_with("x86_pkg_temp")
                        || kind.starts_with("cpu")
                        || kind.starts_with("soc")
                })
            })
            .filter_map(|dir| milli_celsius(&dir.join("temp"))),
    )
    .map(f64::round)
}

/// Every fan's speed, or `None` when no hwmon driver reports a fan.
pub fn read_fans_rpm(root: &Path) -> Option<Vec<u32>> {
    let mut found = false;
    let mut speeds = Vec::new();
    for dir in entries(&root.join("sys/class/hwmon")) {
        for file in entries(&dir) {
            let name = file_name(&file);
            if !(name.starts_with("fan") && name.ends_with("_input")) {
                continue;
            }
            found = true;
            // Some drivers report a stopped or missing fan as 0xFF00 or similar.
            if let Some(rpm) = read_number(&file).filter(|rpm| (1..20_000).contains(rpm)) {
                speeds.push(rpm as u32);
            }
        }
    }
    found.then_some(speeds)
}

/// Intel's cumulative throttle events across cores and packages; `None` without the counters.
pub fn read_thermal_throttle_count(root: &Path) -> Option<u64> {
    let mut total = None;
    for cpu in entries(&root.join("sys/devices/system/cpu")) {
        let name = file_name(&cpu);
        if !name.starts_with("cpu") || !name[3..].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        for counter in ["core_throttle_count", "package_throttle_count"] {
            if let Some(count) = read_number(&cpu.join("thermal_throttle").join(counter)) {
                total = Some(total.unwrap_or(0) + count.max(0) as u64);
            }
        }
    }
    total
}

#[derive(Debug, Clone, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub on_power: bool,
    /// Full charge capacity over design capacity, in percent.
    pub health_percent: Option<u8>,
    /// Where charging stops, when the user set a limit below 100%.
    pub charge_limit_percent: Option<u8>,
}

/// The system battery, skipping peripherals such as a mouse (`scope` = `Device`).
pub fn read_battery(root: &Path) -> Option<Battery> {
    let supplies = entries(&root.join("sys/class/power_supply"));
    let battery = supplies.iter().find(|dir| {
        read_trimmed(&dir.join("type")).as_deref() == Some("Battery")
            && read_trimmed(&dir.join("scope")).as_deref() != Some("Device")
            && dir.join("capacity").exists()
    })?;
    let percent = read_number(&battery.join("capacity"))?.clamp(0, 100) as u8;
    let status = read_trimmed(&battery.join("status")).unwrap_or_default();
    let mains_online = supplies.iter().any(|dir| {
        matches!(
            read_trimmed(&dir.join("type")).as_deref(),
            Some("Mains" | "USB")
        ) && read_number(&dir.join("online")) == Some(1)
    });
    let full = read_number(&battery.join("energy_full"))
        .or_else(|| read_number(&battery.join("charge_full")));
    let design = read_number(&battery.join("energy_full_design"))
        .or_else(|| read_number(&battery.join("charge_full_design")));
    let health_percent = match (full, design) {
        (Some(full), Some(design)) if full > 0 && design > 0 => {
            Some(((full as f64 / design as f64) * 100.0).round().min(100.0) as u8)
        }
        _ => None,
    };
    let charge_limit_percent = read_number(&battery.join("charge_control_end_threshold"))
        .filter(|limit| (1..100).contains(limit))
        .map(|limit| limit as u8);
    Some(Battery {
        percent,
        charging: status == "Charging",
        on_power: mains_online || status != "Discharging",
        health_percent,
        charge_limit_percent,
    })
}

/// RAM held by zram swap devices, or `None` without zram.
pub fn read_zram_used_bytes(root: &Path) -> Option<u64> {
    let mut total = None;
    for dir in entries(&root.join("sys/block")) {
        if !file_name(&dir).starts_with("zram") {
            continue;
        }
        // mm_stat: orig_data_size compr_data_size mem_used_total ...
        let used = read_trimmed(&dir.join("mm_stat"))
            .and_then(|text| text.split_whitespace().nth(2)?.parse::<u64>().ok());
        if let Some(used) = used {
            total = Some(total.unwrap_or(0) + used);
        }
    }
    total
}

/// `PRETTY_NAME` from os-release, such as `Arch Linux`.
pub fn parse_os_release_name(text: &str) -> Option<String> {
    text.lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|value| value.trim().trim_matches(['"', '\'']).trim().to_string())
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "host-metrics-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, path: &str, contents: &str) -> &Self {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
            self
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn parses_psi_lines() {
        let psi = parse_psi(
            "some avg10=1.50 avg60=2.25 avg300=0.00 total=123\nfull avg10=0.10 avg60=0.00 avg300=0.00 total=4\n",
        );
        assert_eq!(psi.some_avg10, Some(1.5));
        assert_eq!(psi.some_avg60, Some(2.25));
        assert_eq!(psi.full_avg10, Some(0.1));
        assert_eq!(psi.full_avg60, Some(0.0));
        // CPU PSI has no `full` line on older kernels.
        assert_eq!(
            parse_psi("some avg10=3.00 avg60=1.00 avg300=0 total=1").full_avg10,
            None
        );
    }

    #[test]
    fn reads_the_hottest_cpu_sensor_and_ignores_other_drivers() {
        let root = Fixture::new();
        root.write("sys/class/hwmon/hwmon0/name", "nvme\n")
            .write("sys/class/hwmon/hwmon0/temp1_input", "80000\n")
            .write("sys/class/hwmon/hwmon1/name", "coretemp\n")
            .write("sys/class/hwmon/hwmon1/temp1_input", "61500\n")
            .write("sys/class/hwmon/hwmon1/temp2_input", "0\n")
            .write("sys/class/hwmon/hwmon1/temp3_input", "64400\n");
        assert_eq!(read_cpu_temperature(&root.0), Some(64.0));
    }

    #[test]
    fn falls_back_to_cpu_thermal_zones() {
        let root = Fixture::new();
        root.write("sys/class/thermal/thermal_zone0/type", "acpitz\n")
            .write("sys/class/thermal/thermal_zone0/temp", "90000\n")
            .write("sys/class/thermal/thermal_zone1/type", "x86_pkg_temp\n")
            .write("sys/class/thermal/thermal_zone1/temp", "55000\n");
        assert_eq!(read_cpu_temperature(&root.0), Some(55.0));
        assert_eq!(read_cpu_temperature(&Fixture::new().0), None);
    }

    #[test]
    fn reads_fans_only_where_a_driver_reports_them() {
        let root = Fixture::new();
        root.write("sys/class/hwmon/hwmon2/fan1_input", "2100\n")
            .write("sys/class/hwmon/hwmon2/fan2_input", "0\n")
            .write("sys/class/hwmon/hwmon2/fan3_input", "65280\n");
        assert_eq!(read_fans_rpm(&root.0), Some(vec![2100]));
        assert_eq!(read_fans_rpm(&Fixture::new().0), None);
    }

    #[test]
    fn sums_throttle_counters() {
        let root = Fixture::new();
        root.write(
            "sys/devices/system/cpu/cpu0/thermal_throttle/core_throttle_count",
            "3\n",
        )
        .write(
            "sys/devices/system/cpu/cpu0/thermal_throttle/package_throttle_count",
            "2\n",
        )
        .write(
            "sys/devices/system/cpu/cpu1/thermal_throttle/core_throttle_count",
            "1\n",
        )
        .write("sys/devices/system/cpu/cpufreq/ignored", "9\n");
        assert_eq!(read_thermal_throttle_count(&root.0), Some(6));
        assert_eq!(read_thermal_throttle_count(&Fixture::new().0), None);
    }

    #[test]
    fn reads_the_system_battery_with_health_and_limit() {
        let root = Fixture::new();
        root.write("sys/class/power_supply/ACAD/type", "Mains\n")
            .write("sys/class/power_supply/ACAD/online", "1\n")
            .write("sys/class/power_supply/hidpp_battery_0/type", "Battery\n")
            .write("sys/class/power_supply/hidpp_battery_0/scope", "Device\n")
            .write("sys/class/power_supply/hidpp_battery_0/capacity", "20\n")
            .write("sys/class/power_supply/BAT1/type", "Battery\n")
            .write("sys/class/power_supply/BAT1/capacity", "100\n")
            .write("sys/class/power_supply/BAT1/status", "Not charging\n")
            .write("sys/class/power_supply/BAT1/energy_full", "41000000\n")
            .write(
                "sys/class/power_supply/BAT1/energy_full_design",
                "50000000\n",
            )
            .write(
                "sys/class/power_supply/BAT1/charge_control_end_threshold",
                "80\n",
            );
        assert_eq!(
            read_battery(&root.0),
            Some(Battery {
                percent: 100,
                charging: false,
                on_power: true,
                health_percent: Some(82),
                charge_limit_percent: Some(80),
            })
        );
    }

    #[test]
    fn a_full_charge_limit_is_no_limit() {
        let root = Fixture::new();
        root.write("sys/class/power_supply/BAT0/type", "Battery\n")
            .write("sys/class/power_supply/BAT0/capacity", "54\n")
            .write("sys/class/power_supply/BAT0/status", "Discharging\n")
            .write(
                "sys/class/power_supply/BAT0/charge_control_end_threshold",
                "100\n",
            );
        let battery = read_battery(&root.0).unwrap();
        assert_eq!(battery.charge_limit_percent, None);
        assert_eq!(battery.health_percent, None);
        assert!(!battery.on_power);
        assert_eq!(read_battery(&Fixture::new().0), None);
    }

    #[test]
    fn sums_zram_memory() {
        let root = Fixture::new();
        root.write("sys/block/zram0/mm_stat", "4096 1024 2048 0 2048 0 0 0 0\n")
            .write("sys/block/zram1/mm_stat", "0 0 512 0 0 0 0 0 0\n")
            .write("sys/block/nvme0n1/size", "1\n");
        assert_eq!(read_zram_used_bytes(&root.0), Some(2560));
        assert_eq!(read_zram_used_bytes(&Fixture::new().0), None);
    }

    #[test]
    fn reads_the_pretty_os_name() {
        assert_eq!(
            parse_os_release_name("NAME=\"Arch\"\nPRETTY_NAME=\"Arch Linux\"\n").as_deref(),
            Some("Arch Linux")
        );
        assert_eq!(parse_os_release_name("NAME=x\n"), None);
    }
}
