//! Every reading of a machine, each coloured only when the verdict names it, and its last hour.

use rune::{El, GridTrack, Shape, canvas_with, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::font;

use crate::health::{Health, Kind, Severity, cpu_fraction, disk_used, memory_used, percent, share};
use crate::look::{bar, severity_color};
use crate::model::{HistoryPoint, Snapshot};
use crate::state::HOUR;
use crate::words::bytes;

const CHART_HEIGHT: f32 = 40.0;

fn label(app: &App, word: &str) -> String {
    t_in(app, "machine load row label", word, &[])
}

/// A name, a bar and a value. The cells share their columns with the rows around them.
struct Reading {
    key: String,
    label: String,
    fill: Option<f64>,
    severity: Option<Severity>,
    value: String,
    tooltip: String,
}

fn cells(app: &App, reading: Reading) -> [El; 3] {
    let c = &app.colors;
    let Reading { key, label, fill, severity, value, tooltip } = reading;
    let cell = |part: &str, corners: [f32; 4]| {
        row()
            .key(format!("{key}-{part}"))
            .h(24.0)
            .items_center()
            .hover_group_shared(format!("machine-load-{key}"))
            .group_fill(c.row_highlight)
            .corners(corners)
            .help(tooltip.clone())
    };
    let name = cell("name", [6.0, 0.0, 0.0, 6.0])
        .pl(10.0)
        .pr(12.0)
        .label(format!("{label}: {value}"))
        .child(
            text(label)
                .font(font::SMALL)
                .color(c.text_muted)
                .group_color(c.text)
                .truncate()
                .max_w(112.0),
        );
    let fill = fill.map(|fill| bar(app, fill as f32, severity));
    let bar = cell("bar", [0.0; 4]).children(fill);
    let value = cell("value", [0.0, 6.0, 6.0, 0.0]).pl(12.0).pr(10.0).justify_end().child(
        text(value)
            .font(font::SMALL.features("'tnum' 1"))
            .color(severity.map_or(c.text, |severity| severity_color(app, severity))),
    );
    [name, bar, value]
}

pub fn rows(app: &App, snapshot: &Snapshot, health: &Health) -> El {
    let memory = &snapshot.memory;
    let used_of = |used, total| format!("{} / {}", bytes(app, used), bytes(app, total));
    let filled = |fraction: Option<f64>| fraction.map(|it| percent(it) as f64);
    let mut cells_of = Vec::new();
    let mut add = |reading| cells_of.extend(cells(app, reading));

    let cpu = cpu_fraction(snapshot);
    let cores = snapshot.cpu.count;
    let over = if snapshot.cpu.utilization1m.is_none() {
        t!(app, "Over the last few seconds")
    } else {
        t!(app, "Average over the last minute")
    };
    add(Reading {
        key: "cpu".into(),
        label: label(app, "CPU"),
        fill: filled(cpu),
        severity: health.severity(&[Kind::Cpu]),
        value: match cpu.map(percent) {
            None => t!(app, "{count} cores", count = cores),
            Some(it) => t!(app, "{percent}% of {count} cores", percent = it, count = cores),
        },
        tooltip: over,
    });
    let used = memory_used(snapshot);
    add(Reading {
        key: "memory".into(),
        label: label(app, "Memory"),
        fill: filled(share(used, memory.total_bytes)),
        severity: health.severity(&[Kind::Memory]),
        value: used_of(used, memory.total_bytes),
        tooltip: t!(app, "{available} available", available = bytes(app, memory.available_bytes)),
    });
    if memory.swap_total_bytes > 0 {
        let tooltip = match memory.zram_used_bytes {
            None => t!(app, "Memory moved out to disk"),
            Some(it) => t!(app, "Compressed in memory: {size}", size = bytes(app, it)),
        };
        add(Reading {
            key: "swap".into(),
            label: label(app, "Swap"),
            fill: filled(share(memory.swap_used_bytes, memory.swap_total_bytes)),
            severity: health.severity(&[Kind::Swap]),
            value: used_of(memory.swap_used_bytes, memory.swap_total_bytes),
            tooltip,
        });
    }
    for disk in &snapshot.disks {
        let (size, total) = (bytes(app, disk.free_bytes), bytes(app, disk.total_bytes));
        add(Reading {
            key: format!("disk:{}", disk.mount),
            label: disk.label.as_ref().unwrap_or(&disk.mount).clone(),
            fill: filled(disk_used(disk)),
            severity: health.disk_severity(&disk.mount),
            value: t!(app, "{size} free of {total}", size = size, total = total),
            tooltip: disk.mount.clone(),
        });
    }
    if let Some(celsius) = snapshot.cpu_temperature_celsius {
        add(Reading {
            key: "temperature".into(),
            label: label(app, "Temperature"),
            // A CPU near 100 °C slows itself down, so the bar reads against that ceiling.
            fill: Some(celsius.min(100.0)),
            severity: health.severity(&[Kind::Heat]),
            value: format!("{celsius} °C"),
            tooltip: t!(app, "Hottest CPU sensor"),
        });
    }
    if let Some(battery) = &snapshot.battery {
        let tooltip = if battery.on_power { t!(app, "On power") } else { t!(app, "On battery") };
        add(Reading {
            key: "battery".into(),
            label: label(app, "Battery"),
            fill: Some(battery.percent.into()),
            severity: health.severity(&[Kind::Battery]),
            value: if battery.charging {
                t!(app, "{percent}%, charging", percent = battery.percent)
            } else {
                format!("{}%", battery.percent)
            },
            tooltip,
        });
    }
    let columns = [GridTrack::auto(), GridTrack::new(48.0, 1.0), GridTrack::auto()];
    // The rows' own padding lines their words up with the section title.
    el().mx(-10.0).child(el().w_full().grid_columns(&columns).children(cells_of))
}

/// The last hour of CPU and memory. None until there are two readings to join.
pub fn history(
    app: &App,
    snapshot: &Snapshot,
    health: &Health,
    history: &[HistoryPoint],
    columns: usize,
) -> Option<El> {
    // Against the machine's own clock, never this computer's.
    let since = snapshot.sampled_at - HOUR;
    let points = || history.iter().filter(|point| point.sampled_at >= since);
    if points().count() < 2 {
        return None;
    }
    let at = |point: &HistoryPoint| (point.sampled_at - since) as f32 / HOUR as f32;
    let cpu = points().filter_map(|it| Some((at(it), it.cpu_utilization?))).collect();
    let total = snapshot.memory.total_bytes;
    let memory: Vec<_> =
        points().filter_map(|it| Some((at(it), share(it.memory_used_bytes, total)?))).collect();
    let charts = [
        chart(app, label(app, "CPU"), health.severity(&[Kind::Cpu]), cpu),
        chart(app, label(app, "Memory"), health.severity(&[Kind::Memory]), memory),
    ];
    Some(el().w_full().equal_columns(columns).gap(16.0).children(charts.into_iter().flatten()))
}

/// `points` are places along the hour and shares, both from 0 to 1.
fn chart(
    app: &App,
    name: String,
    severity: Option<Severity>,
    points: Vec<(f32, f64)>,
) -> Option<El> {
    if points.len() < 2 {
        return None;
    }
    let c = &app.colors;
    let color = severity.map_or(c.accent, |severity| severity_color(app, severity));
    let peak = percent(points.iter().map(|(_, value)| *value).fold(0.0, f64::max));
    let peak = t!(app, "Peak {percent}%", percent = peak);
    let line = canvas_with(move |[width, height], _| {
        let place = |(at, value): &(f32, f64)| {
            [at * width, height - 1.0 - value.clamp(0.0, 1.0) as f32 * (height - 3.0)]
        };
        let line: Vec<[f32; 2]> = points.iter().map(place).collect();
        let (first, last) = (line[0][0], line[line.len() - 1][0]);
        let mut area = line.clone();
        area.extend([[last, height], [first, height]]);
        Shape::new().fill(area, color.alpha(0.08)).stroke(line, 1.25, color)
    });
    let words = row()
        .w_full()
        .gap(12.0)
        .child(text(name).font(font::SMALL).color(c.text).truncate().grow(1.0).shrink())
        .child(text(peak).font(font::SMALL.features("'tnum' 1")).color(c.text_muted));
    let chart = col()
        .w_full()
        .min_w(0.0)
        .gap(6.0)
        .child(words)
        .child(line.w_full().h(CHART_HEIGHT).a11y_hidden());
    Some(chart)
}
