//! How busy the machine is that the thread runs on, coloured once work there has to wait.

use rune::El;
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, t_in, tr};

use crate::limits::Tone;
use crate::row::{lines, unit};
use crate::state::state;
use crate::usage::Gauge;

const GIB: f64 = 1_073_741_824.0;

/// What the server says about one resource: `none`, `elevated` or `severe`.
fn pressure<'a>(app: &'a App, environment: &str, resource: &str) -> &'a str {
    let pressure = server::config(app, environment).and_then(|config| config.get("hostPressure"));
    pressure.and_then(|it| it.get(resource)?.as_str()).unwrap_or("none")
}

fn tone(level: &str) -> Tone {
    match level {
        "severe" => Tone::Error,
        "elevated" => Tone::Warning,
        _ => Tone::Plain,
    }
}

/// The server's own limits, for one that does not report pressure.
fn disk_tone(free: u64, total: u64, level: &str) -> Tone {
    let (free, total) = (free as f64, total as f64);
    if level == "severe" || free < (5.0 * GIB).min(total * 0.05) {
        Tone::Error
    } else if level == "elevated" || free < (20.0 * GIB).min(total * 0.15) {
        Tone::Warning
    } else {
        Tone::Plain
    }
}

fn percent(part: u64, whole: u64) -> i64 {
    if whole == 0 { 0 } else { (part.min(whole) as f64 / whole as f64 * 100.0).round() as i64 }
}

pub(crate) fn rows(app: &App, thread: &ThreadRef) -> Option<El> {
    let host = state(app).live.host.as_ref()?;
    // The last sample of a machine that is gone says nothing about now.
    app.environments.get(&thread.environment)?;
    let format = tr(app);
    let level = |resource| pressure(app, &thread.environment, resource);
    let label = |label| t_in(app, "machine load row label", label, &[]);
    let gauge = |key, label, fill, tone, value, details| {
        Gauge { key, label, fill, tick: None, tone, value, details, value_width: 104.0 }.draw(app)
    };

    let cpu = host.cpu_utilization.map(|share| (share.clamp(0.0, 1.0) * 100.0).round());
    let cpus = host.cpu_count as i64;
    let cpu_details = match (level("cpu"), cpus) {
        ("none", 1) => t(app, "1 CPU", &[]),
        ("none", _) => t3_prefs::t!(app, "{count} CPUs", count = cpus),
        _ => t(app, "Some tasks are waiting for a free CPU.", &[]),
    };
    let cpu_value = cpu.map_or_else(|| t(app, "Unavailable", &[]), |cpu| format!("{cpu}%"));
    let cpu = gauge(
        "load-cpu",
        label("CPU"),
        cpu.map(|cpu| cpu as f32),
        tone(level("cpu")),
        cpu_value,
        cpu_details,
    );

    let total = host.total_memory_bytes;
    let used = total.saturating_sub(host.available_memory_bytes);
    let memory_details = match level("memory") {
        "none" => t3_prefs::t!(
            app,
            "{available} available",
            available = format.bytes(host.available_memory_bytes)
        ),
        _ => t(app, "Agents keep waiting while the system frees up memory.", &[]),
    };
    let memory = gauge(
        "load-memory",
        label("Memory"),
        (total > 0).then(|| percent(used, total) as f32),
        tone(level("memory")),
        format!("{} / {}", format.bytes(used), format.bytes(total)),
        memory_details,
    );

    let disk = host.disk_free_bytes.zip(host.disk_total_bytes).filter(|(_, total)| *total > 0);
    let disk = disk.map(|(free, total)| {
        let free = free.min(total);
        let share = percent(total - free, total);
        let tone = disk_tone(free, total, level("disk"));
        let free_words = format.bytes(free);
        let warning = match tone {
            Tone::Error => Some(t3_prefs::t!(
                app,
                "Almost out of disk space · {free} free",
                free = free_words.clone()
            )),
            Tone::Warning => Some(t3_prefs::t!(
                app,
                "Running low on disk space · {free} free",
                free = free_words.clone()
            )),
            Tone::Plain => None,
        };
        let advice = (tone == Tone::Error).then(|| {
            t(app, "Agents fail once the disk is full. Free space or remove unused worktrees.", &[])
        });
        let left = t3_prefs::t!(
            app,
            "{free} free of {total}",
            free = free_words,
            total = format.bytes(total)
        );
        let used = t3_prefs::t!(app, "{percent}% used", percent = share);
        gauge(
            "load-disk",
            label("Disk"),
            Some(share as f32),
            tone,
            format!("{} / {}", format.bytes(total - free), format.bytes(total)),
            lines([warning, advice, Some(left), Some(used)]),
        )
    });

    let io = tone(level("io"));
    let io = (io != Tone::Plain).then(|| {
        let wait = if io == Tone::Error { "High wait time" } else { "Elevated wait time" };
        gauge(
            "load-io",
            label("Disk I/O"),
            None,
            io,
            t_in(app, "disk I/O wait time", wait, &[]),
            t(app, "Some tasks are waiting for disk reads or writes.", &[]),
        )
    });
    Some(unit().child(cpu).child(memory).children(disk).children(io))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_disk_warns_by_share_and_a_large_one_by_size() {
        let gib = |count: u64| count * GIB as u64;
        assert_eq!(disk_tone(gib(30), gib(1000), "none"), Tone::Plain);
        assert_eq!(disk_tone(gib(15), gib(1000), "none"), Tone::Warning);
        assert_eq!(disk_tone(gib(4), gib(1000), "none"), Tone::Error);
        assert_eq!(disk_tone(gib(4), gib(20), "none"), Tone::Plain);
        assert_eq!(disk_tone(gib(500), gib(1000), "severe"), Tone::Error);
    }
}
