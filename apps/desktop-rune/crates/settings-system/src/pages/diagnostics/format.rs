//! Numbers and process trees as this page writes them.

use std::collections::HashSet;

use rune::Color;
use t3_core::App;
use t3_prefs::{t, t_in, tr};

use super::data::{Category, Identity, Process};
use crate::pages::words::bytes;

pub fn cpu(app: &App, percent: f64) -> String {
    format!("{}%", tr(app).decimal(percent, 1))
}

pub fn rate(app: &App, value: f64) -> String {
    format!("{}/s", bytes(app, value))
}

/// A number with its unit chosen after rounding: 59.96 s reads "1m".
fn cpu_time_parts(seconds: f64) -> (f64, usize, &'static str) {
    let round = |value: f64| {
        let digits = if value >= 10.0 { 1 } else { 2 };
        let scale = 10_f64.powi(digits);
        let rounded = (value * scale).round() / scale;
        (rounded, if rounded.fract() == 0.0 { 0 } else { digits as usize })
    };
    let seconds = seconds.max(0.0);
    let (value, digits) = round(seconds);
    if value < 60.0 {
        return (value, digits, "s");
    }
    let (value, digits) = round(seconds / 60.0);
    if value < 60.0 {
        return (value, digits, "m");
    }
    let (value, digits) = round(seconds / 3600.0);
    (value, digits, "h")
}

pub fn cpu_time(app: &App, seconds: f64) -> String {
    let (value, digits, unit) = cpu_time_parts(seconds);
    let (context, source) = match unit {
        "s" => ("CPU time in seconds", "{value}s"),
        "m" => ("CPU time in minutes", "{value}m"),
        _ => ("CPU time in hours", "{value}h"),
    };
    t_in(app, context, source, &[("value", tr(app).decimal(value, digits).into())])
}

/// `840 ms`, `1.25 s`, `12.5 s`.
pub fn duration(app: &App, ms: f64) -> String {
    if ms.round() < 1000.0 {
        return format!("{} ms", tr(app).decimal(ms.round(), 0));
    }
    let digits = if ms >= 10_000.0 { 1 } else { 2 };
    let scale = 10_f64.powi(digits);
    let seconds = (ms / 1000.0 * scale).round() / scale;
    let digits = if seconds.fract() == 0.0 { 0 } else { digits as usize };
    format!("{} s", tr(app).decimal(seconds, digits))
}

/// Two decimals, or none on a whole number.
pub fn short(app: &App, value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    tr(app).decimal(rounded, if rounded.fract() == 0.0 { 0 } else { 2 })
}

pub fn micros(app: &App, value: f64) -> String {
    if value.round() < 1000.0 {
        return format!("{} µs", short(app, value.round()));
    }
    // The unit is chosen after rounding, so 999,995 µs reads "1 s".
    let ms = value / 1000.0;
    if (ms * 100.0).round() / 100.0 < 1000.0 {
        return format!("{} ms", short(app, ms));
    }
    format!("{} s", short(app, ms / 1000.0))
}

pub fn window(app: &App, ms: u32) -> String {
    let minutes = i64::from(ms / 60_000);
    if minutes >= 60 {
        let context = "diagnostics history period in hours";
        return t_in(app, context, "{value}h", &[("value", (minutes / 60).into())]);
    }
    let context = "diagnostics history period in minutes";
    t_in(app, context, "{value}m", &[("value", minutes.into())])
}

pub fn sampling(app: &App, ms: f64) -> String {
    if ms <= 0.0 {
        return t!(app, "Sampling on demand");
    }
    if ms < 1000.0 {
        return t!(app, "Sampling every {ms} ms", ms = ms as i64);
    }
    let seconds = (ms / 1000.0).round() as i64;
    t!(
        app,
        "{count, plural, one {Sampling every {seconds} second} other {Sampling every {seconds} seconds}}",
        count = seconds,
        seconds = seconds
    )
}

/// The program's own name: what the server calls it, or the last part of its path.
pub fn name<'a>(name: &'a str, command: &'a str) -> &'a str {
    if !name.trim().is_empty() {
        return name;
    }
    let first = command.split_whitespace().next().unwrap_or(command);
    let first = first.trim_matches(['\'', '"']);
    first.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(first)
}

pub fn short_name(name: &str) -> String {
    match name.chars().count() {
        ..=42 => name.to_owned(),
        _ => format!("{}...", name.chars().take(39).collect::<String>()),
    }
}

pub fn category(app: &App, category: Category) -> String {
    let label = match category {
        Category::Server => "Server",
        Category::ServerChild => "Backend child",
        Category::ProviderRoot => "Provider",
        Category::TerminalRoot => "Terminal",
        Category::ElectronMain => "Electron main",
        Category::ElectronRenderer => "Renderer",
        Category::ElectronGpu => return "GPU".into(),
        Category::ElectronUtility => "Electron utility",
        Category::ResourceMonitor => "Monitor",
        Category::UnknownT3 => "T3 process",
    };
    t(app, label, &[])
}

pub fn category_color(app: &App, category: Category) -> Color {
    let c = &app.colors;
    match category {
        Category::ResourceMonitor => c.attention,
        Category::ElectronMain
        | Category::ElectronRenderer
        | Category::ElectronGpu
        | Category::ElectronUtility => c.link,
        Category::Server => c.accent,
        _ => c.success,
    }
}

/// How tall a bar is, as a share of the chart. Anything above zero stays visible.
pub fn bar(value: f64, max: f64, least: f64) -> f32 {
    if value <= 0.0 { 0.0 } else { (value / max.max(1.0)).clamp(least, 1.0) as f32 }
}

/// The tree without what is inside collapsed processes. A process the server puts at the top is
/// its own root and stays, even when its parent is in the list.
pub fn visible<'a>(processes: &'a [Process], collapsed: &HashSet<Identity>) -> Vec<&'a Process> {
    let closed = processes.iter().map(|p| p.identity).filter(|id| collapsed.contains(id));
    let mut closed: HashSet<u32> = closed.map(|id| id.pid).collect();
    let mut hidden: HashSet<Identity> = HashSet::new();
    // Children may be listed before their parents.
    loop {
        let before = hidden.len();
        for process in processes {
            if process.depth > 0 && closed.contains(&process.ppid) {
                hidden.insert(process.identity);
                closed.insert(process.identity.pid);
            }
        }
        if hidden.len() == before {
            return processes.iter().filter(|p| !hidden.contains(&p.identity)).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn process(pid: u32, ppid: u32, depth: usize) -> Process {
        serde_json::from_value(json!({
            "identity": {"pid": pid, "startTimeMs": 1}, "ppid": ppid, "childPids": [],
            "depth": depth, "name": "", "command": "", "category": "server-child",
            "cpuPercent": 0, "cpuTimeMs": 0, "residentBytes": 0, "ioReadBytes": 0,
            "ioWriteBytes": 0, "ioReadBytesPerSecond": 0, "ioWriteBytesPerSecond": 0,
            "ioSemantics": "storage",
        }))
        .unwrap()
    }

    #[test]
    fn collapsing_hides_everything_inside_but_not_other_roots() {
        let all = [process(1, 0, 0), process(2, 1, 1), process(3, 2, 2), process(4, 1, 0)];
        let collapsed = HashSet::from([all[0].identity]);
        let shown: Vec<_> = visible(&all, &collapsed).iter().map(|p| p.identity.pid).collect();
        assert_eq!(shown, [1, 4]);
    }

    #[test]
    fn cpu_time_picks_its_unit_after_rounding() {
        assert_eq!(cpu_time_parts(1.234), (1.23, 2, "s"));
        assert_eq!(cpu_time_parts(12.0), (12.0, 0, "s"));
        assert_eq!(cpu_time_parts(59.97), (1.0, 0, "m"));
        assert_eq!(cpu_time_parts(5400.0), (1.5, 2, "h"));
    }

    #[test]
    fn a_process_is_named_by_its_program() {
        assert_eq!(name("", "\"/usr/bin/node\" server.js"), "node");
        assert_eq!(name("codex", "/opt/x"), "codex");
    }
}
