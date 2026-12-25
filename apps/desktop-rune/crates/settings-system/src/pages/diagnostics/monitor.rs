//! The sampler's own figures: totals, the machine's state, the timeline, the process tree and the
//! bytes T3 Code counts itself.

use rune::{El, col, el, row, text};
use t3_core::App;
use t3_prefs::{now_ms, parse_time, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Segmented, SettingsSection, Tone, font, separator,
    status_dot,
};

use super::data::{
    Aggregate, Bucket, Category, IoMeaning, Known, Process, Snapshot, Source, SourceStatus,
};
use super::table::{self, Branch, Figure, cut, figures, left, number, right, tiles, warnings};
use super::{Diagnostics, TIMELINE, format, signals, state, state_mut};
use crate::pages::words::bytes;

const MIB: f64 = 1024.0 * 1024.0;

pub fn sections(app: &App) -> Vec<El> {
    let diagnostics = state(app);
    vec![
        footprint(app, diagnostics),
        host(app, diagnostics),
        timeline(app, diagnostics),
        tree(app, diagnostics),
        attribution(app, diagnostics),
    ]
}

fn footprint(app: &App, diagnostics: &Diagnostics) -> El {
    let snapshot = diagnostics.snapshot.data.as_ref();
    let updated = match snapshot.and_then(|snapshot| parse_time(&snapshot.read_at)) {
        Some(at) => t!(app, "Updated {time}", time = tr(app).ago(at, now_ms())),
        None => t!(app, "Waiting for sample"),
    };
    let native = snapshot.map(|snapshot| {
        let status = snapshot.health.native.status;
        status_mark(app, format!("{} {}", t!(app, "Native"), status.as_str()), tone(status))
    });
    let action =
        row().gap(8.0).items_center().children(native).child(table::faint(app, updated)).child(
            table::refresh(
                app,
                "telemetry-refresh",
                "Refresh resource telemetry",
                diagnostics.snapshot.pending,
                |app, _| super::follow(app),
            ),
        );
    let sampling = match snapshot {
        Some(snapshot) => format::sampling(app, snapshot.sample_interval_ms),
        None => t!(app, "Sampling every ..."),
    };
    let head = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(16.0)
        .items_center()
        .child(text(t!(app, "T3 system footprint")).font(font::BODY_MEDIUM).color(app.colors.text))
        .child(el().grow(1.0))
        .child(table::faint(app, sampling));
    let mut section = SettingsSection::new(t!(app, "Resource monitor"))
        .icon(Icon::Activity)
        .action(action)
        .row(head)
        .row(totals(app, snapshot));
    if let Some(lines) = warnings(app, [diagnostics.snapshot.error.as_deref()]) {
        section = section.row(lines);
    }
    if let Some(snapshot) = snapshot {
        let groups = &snapshot.groups;
        let c = &app.colors;
        let cards = [
            ("Backend + agents", c.success, &groups.backend),
            ("Desktop", c.link, &groups.electron),
            ("Monitor overhead", c.attention, &groups.monitor),
        ];
        let cards = cards.map(|(label, color, group)| {
            let label =
                row().min_w(0.0).gap(6.0).items_center().child(status_dot(color, 6.0)).child(
                    text(t(app, label, &[])).font(font::SMALL_MEDIUM).color(c.text).truncate(),
                );
            group_card(app, label, group)
        });
        section = section.row(tiles(app, "telemetry-groups", 3, 1, cards.into()));
    }
    section.build(app)
}

fn totals(app: &App, snapshot: Option<&Snapshot>) -> El {
    let all = snapshot.map(|snapshot| &snapshot.groups.all);
    let figure = |label: &str, mark: Icon, value: Option<String>, below: Option<String>| {
        Figure::new(app, label, value).mark(mark).below(below)
    };
    let observed = |value: f64| t!(app, "{bytes} observed", bytes = bytes(app, value));
    let writes = match all.map_or(0.0, |all| all.io_write_bytes_per_second) {
        rate if rate >= 10.0 * MIB => Tone::Error,
        rate if rate >= MIB => Tone::Warning,
        _ => Tone::Neutral,
    };
    let limit = snapshot.and_then(|snapshot| snapshot.speed_limit_percent);
    let limited = limit.is_some_and(|limit| limit < 80.0);
    let limit = snapshot.map(|_| match limit {
        Some(limit) => format!("{}%", tr(app).decimal(limit, 0)),
        None => t!(app, "Unknown"),
    });
    figures(
        app,
        "telemetry-totals",
        3,
        vec![
            figure(
                "Current CPU",
                Icon::Cpu,
                all.map(|all| format::cpu(app, all.current_cpu_percent)),
                all.map(|all| {
                    let time = format::cpu_time(app, all.cpu_time_ms / 1000.0);
                    t!(app, "{time} observed CPU time", time = time)
                }),
            ),
            figure(
                "Resident memory",
                Icon::MemoryStick,
                all.map(|all| bytes(app, all.current_rss_bytes)),
                all.map(|all| {
                    let peak = bytes(app, all.peak_rss_bytes);
                    t!(app, "{bytes} combined process peaks", bytes = peak)
                }),
            ),
            figure(
                "Process count",
                Icon::Activity,
                all.map(|all| tr(app).count(all.process_count)),
                all.map(|all| {
                    t!(
                        app,
                        "{processStarts, plural, one {{processStarts} start} other {{processStarts} starts}} · {processExits, plural, one {{processExits} exit} other {{processExits} exits}}",
                        processStarts = all.process_starts,
                        processExits = all.process_exits
                    )
                }),
            ),
            figure(
                "Read throughput",
                Icon::HardDrive,
                all.map(|all| format::rate(app, all.io_read_bytes_per_second)),
                all.map(|all| observed(all.io_read_bytes)),
            ),
            figure(
                "Write throughput",
                Icon::Database,
                all.map(|all| format::rate(app, all.io_write_bytes_per_second)),
                all.map(|all| observed(all.io_write_bytes)),
            )
            .tone(writes),
            figure(
                "CPU speed limit",
                Icon::Gauge,
                limit,
                snapshot.map(|snapshot| {
                    let state = snapshot.power.thermal_state.clone();
                    t!(app, "{thermalState} thermal state", thermalState = state)
                }),
            )
            .tone(if limited { Tone::Warning } else { Tone::Neutral }),
        ],
    )
}

fn group_card(app: &App, label: El, group: &Aggregate) -> El {
    let c = &app.colors;
    let count = t!(
        app,
        "{count, plural, one {{count} process} other {{count} processes}}",
        count = group.process_count
    );
    let pair = |label: &str, value: String| {
        let label = text(t(app, label, &[])).font(font::TINY).color(c.text_faint).truncate();
        let value = text(value).font(font::MONO).color(c.text).truncate();
        col().w_frac(0.5).min_w(0.0).child(label).child(value)
    };
    let cpu = pair("CPU", format::cpu(app, group.current_cpu_percent));
    let memory = pair("Memory", bytes(app, group.current_rss_bytes));
    let read = pair("Read", format::rate(app, group.io_read_bytes_per_second));
    let write = pair("Write", format::rate(app, group.io_write_bytes_per_second));
    col()
        .min_w(0.0)
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_center()
                .justify_between()
                .child(label.shrink())
                .child(table::faint(app, count)),
        )
        .child(row().w_full().child(cpu).child(memory))
        .child(row().w_full().child(read).child(write))
}

fn tone(status: SourceStatus) -> Tone {
    match status {
        SourceStatus::Healthy => Tone::Success,
        SourceStatus::Starting | SourceStatus::Degraded => Tone::Warning,
        SourceStatus::Unavailable | SourceStatus::Stopped => Tone::Error,
    }
}

fn status_mark(app: &App, label: String, tone: Tone) -> El {
    let words = text(label).font(font::TINY_MEDIUM).color(app.colors.text_muted).nowrap();
    row().gap(6.0).items_center().child(status_dot(tone.color(app), 6.0)).child(words)
}

fn detail(app: &App, label: &str, value: String, tone: Tone) -> El {
    let c = &app.colors;
    let ink = if tone == Tone::Neutral { c.text } else { tone.color(app) };
    row()
        .w_full()
        .min_h(32.0)
        .gap(16.0)
        .items_center()
        .justify_between()
        .child(text(t(app, label, &[])).font(font::SMALL).color(c.text_muted).nowrap())
        .child(text(value).font(font::MONO).color(ink).truncate().shrink())
}

fn source(app: &App, label: &str, source: &Source) -> El {
    let c = &app.colors;
    let error = source.last_error.as_deref();
    let elsewhere = source.status == SourceStatus::Unavailable
        && error.is_some_and(|error| error.contains("'web' mode"));
    let about = match error {
        _ if elsewhere => t!(app, "Available when this page runs inside the desktop app."),
        Some(error) => error.to_owned(),
        None => t!(app, "No reported errors"),
    };
    let mark = match elsewhere {
        true => status_mark(app, t!(app, "Desktop only"), Tone::Neutral),
        false => status_mark(app, source.status.as_str().into(), tone(source.status)),
    };
    let words = col()
        .min_w(0.0)
        .gap(2.0)
        .child(text(t(app, label, &[])).font(font::SMALL_MEDIUM).color(c.text).wrap())
        .child(text(about).font(font::TINY).color(c.text_faint).wrap());
    row()
        .w_full()
        .py(8.0)
        .gap(16.0)
        .items_start()
        .justify_between()
        .child(words.shrink())
        .child(mark)
}

fn known(app: &App, state: Known, yes: String, no: String) -> String {
    match state {
        Known::True => yes,
        Known::False => no,
        Known::Unknown => t!(app, "Unknown"),
    }
}

fn host(app: &App, diagnostics: &Diagnostics) -> El {
    let snapshot = diagnostics.snapshot.data.as_ref();
    let column = |title: &str, rows: Vec<El>| {
        let c = &app.colors;
        let title = text(t(app, title, &[])).font(font::SMALL_MEDIUM).color(c.text_muted).pb(4.0);
        let mut column = col().min_w(0.0).px(16.0).py(12.0).child(title);
        for (at, row) in rows.into_iter().enumerate() {
            column = column.children((at > 0).then(|| separator(app))).child(row);
        }
        column
    };
    let note =
        |line: String| text(line).py(6.0).font(font::SMALL).color(app.colors.text_faint).wrap();
    let state = match snapshot.filter(|snapshot| snapshot.power.is_reported()) {
        Some(snapshot) => power(app, snapshot),
        None => vec![note(t!(app, "Desktop host signals not connected"))],
    };
    let health = match snapshot {
        Some(snapshot) => health(app, snapshot),
        None => vec![note(t!(app, "Waiting for collector health."))],
    };
    let needs_retry = match snapshot.map(|snapshot| snapshot.health.native.status) {
        None => diagnostics.snapshot.error.is_some(),
        Some(status) => !matches!(status, SourceStatus::Healthy | SourceStatus::Starting),
    };
    let mut section =
        SettingsSection::new(t!(app, "Host & collection")).icon(Icon::Gauge).row(tiles(
            app,
            "telemetry-host",
            2,
            1,
            vec![column("Host state", state), column("Collection health", health)],
        ));
    if needs_retry {
        let retry = Button::new(t!(app, "Retry monitor"))
            .key("telemetry-retry")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Micro)
            .lead(Icon::RefreshCw)
            .disabled(diagnostics.retrying)
            .on_press(super::retry_monitor);
        section = section.action(retry.build(app));
    }
    section.build(app)
}

fn power(app: &App, snapshot: &Snapshot) -> Vec<El> {
    let power = &snapshot.power;
    let source = known(app, power.on_battery, t!(app, "Battery"), t!(app, "External power"));
    let low = known(app, power.low_power_mode, t!(app, "Enabled"), t!(app, "Disabled"));
    let context = "host power state";
    let (idle, active) = (t_in(app, context, "Idle", &[]), t_in(app, context, "Active", &[]));
    let mut idle = known(app, power.idle, idle, active);
    if let Some(seconds) = power.idle_seconds {
        idle.push_str(&format!(" · {}s", seconds.round()));
    }
    let session = match power.suspended {
        true => t!(app, "Suspended"),
        false => known(app, power.locked, t!(app, "Locked"), t!(app, "Unlocked")),
    };
    let hot = matches!(&*power.thermal_state, "serious" | "critical");
    let hot = if hot { Tone::Error } else { Tone::Neutral };
    vec![
        detail(app, "Power source", source, Tone::Neutral),
        detail(app, "Low power mode", low, Tone::Neutral),
        detail(app, "Idle", idle, Tone::Neutral),
        detail(app, "Session", session, Tone::Neutral),
        detail(app, "Thermal", power.thermal_state.clone(), hot),
    ]
}

fn health(app: &App, snapshot: &Snapshot) -> Vec<El> {
    let health = &snapshot.health;
    let scan = t!(
        app,
        "{retained}/{scanned} retained",
        retained = health.retained_process_count,
        scanned = health.scanned_process_count
    );
    let sidecar = match (&health.sidecar_version, health.sidecar_pid) {
        (None, _) => t!(app, "Unavailable"),
        (Some(version), None) => version.clone(),
        (Some(version), Some(pid)) => format!("{version} · PID {pid}"),
    };
    let hidden = health.inaccessible_process_count;
    let hidden_tone = if hidden > 0 { Tone::Warning } else { Tone::Neutral };
    let time = format::micros(app, health.collection_duration_micros);
    vec![
        source(app, "Native process monitor", &health.native),
        source(app, "Electron main process", &health.desktop),
        detail(app, "Collection time", time, Tone::Neutral),
        detail(app, "Process scan", scan, Tone::Neutral),
        detail(app, "Inaccessible", hidden.to_string(), hidden_tone),
        detail(app, "Sidecar", sidecar, Tone::Neutral),
        detail(app, "Restarts", health.restart_count.to_string(), Tone::Neutral),
    ]
}

/// The buttons that choose how far back a history goes.
pub fn windows(
    app: &App,
    key: &str,
    label: &str,
    windows: &[(u32, u32)],
    chosen: usize,
    choose: impl Fn(&mut App, usize) + Clone + 'static,
) -> El {
    let labels: Vec<String> =
        windows.iter().map(|(window, _)| format::window(app, *window)).collect();
    let control = Segmented::new(key, &labels, chosen).on_change(move |app, at, _| choose(app, at));
    row().role("group").label(t(app, label, &[])).child(control.build(app))
}

fn timeline(app: &App, diagnostics: &Diagnostics) -> El {
    let timeline = &diagnostics.timeline;
    let chosen = diagnostics.timeline_window;
    let action = row()
        .gap(8.0)
        .items_center()
        .child(windows(
            app,
            "timeline-window",
            "Resource history period",
            &TIMELINE,
            chosen,
            |app, at| {
                state_mut(app).timeline_window = at;
                super::refresh_timeline(app);
            },
        ))
        .child(table::refresh(
            app,
            "timeline-refresh",
            "Refresh resource history",
            timeline.pending && timeline.data.is_none(),
            |app, _| super::refresh_timeline(app),
        ));
    let buckets = timeline.data.as_ref().map_or(&[][..], |data| &data.buckets);
    let mut section =
        SettingsSection::new(t!(app, "Resource timeline")).icon(Icon::HardDrive).action(action);
    if let Some(lines) = warnings(app, [timeline.error.as_deref()]) {
        section = section.row(lines);
    }
    section = section.row(chart(app, buckets));
    if let Some(data) = &timeline.data {
        let columns = [
            left(app, "Process", 0.21),
            left(app, "Category", 0.13),
            right(app, "CPU Time", 0.09),
            right(app, "Peak CPU", 0.09),
            right(app, "Peak Mem", 0.10),
            right(app, "Read", 0.10),
            right(app, "Write", 0.10),
            right(app, "Samples", 0.08),
            right(app, "PID", 0.10),
        ];
        let rows = data.top_processes.iter().map(|process| {
            let command = match &*process.command {
                "" => &process.name,
                command => command,
            };
            let name = format::name(&process.name, &process.command);
            let name = text(name.to_owned()).font(font::SMALL_MEDIUM).color(app.colors.text);
            let id = process.identity;
            let cells = vec![
                name.truncate().shrink().help(command),
                cut(app, &format::category(app, process.category)),
                number(app, format::cpu_time(app, process.cpu_time_ms / 1000.0)),
                number(app, format::cpu(app, process.max_cpu_percent)),
                number(app, bytes(app, process.peak_rss_bytes)),
                number(app, bytes(app, process.io_read_bytes)),
                number(app, bytes(app, process.io_write_bytes)),
                number(app, tr(app).count(process.sample_count)),
                number(app, id.pid.to_string()),
            ];
            (format!("{}:{}", id.pid, id.start_time_ms), cells)
        });
        let empty = t!(app, "No retained process samples in this window.");
        let rows = rows.collect();
        section = section.row(table::table(app, "timeline-table", 900.0, &columns, rows, empty));
    }
    section.build(app)
}

fn chart(app: &App, buckets: &[Bucket]) -> El {
    let c = &app.colors;
    let most = |of: fn(&Bucket) -> f64| buckets.iter().map(of).fold(1.0, f64::max);
    let cpu_max = most(|bucket| bucket.avg_cpu_percent);
    let io_max = most(|bucket| bucket.io_read_bytes + bucket.io_write_bytes);
    let legend = [("CPU average", c.text), ("I/O reads", c.link), ("I/O writes", c.attention)];
    let legend = legend.map(|(label, color)| {
        row()
            .gap(6.0)
            .items_center()
            .child(el().size(8.0, 8.0).radius(2.0).fill(color))
            .child(table::faint(app, t(app, label, &[])))
    });
    let bars = buckets.iter().map(|bucket| {
        let bar =
            |height: f32, color| el().grow(1.0).min_w(0.0).h_frac(height).radius(1.5).fill(color);
        let help = [
            t!(app, "CPU avg {percent}%", percent = tr(app).decimal(bucket.avg_cpu_percent, 1)),
            t!(app, "CPU peak {percent}%", percent = tr(app).decimal(bucket.max_cpu_percent, 1)),
            t!(app, "Read {bytes}", bytes = bytes(app, bucket.io_read_bytes)),
            t!(app, "Write {bytes}", bytes = bytes(app, bucket.io_write_bytes)),
        ]
        .join("\n");
        row()
            .key(bucket.started_at.clone())
            .h_full()
            .grow(1.0)
            .min_w(3.0)
            .gap(1.0)
            .items_end()
            .hover_fill(c.row_hover)
            .role("img")
            .label(help.replace('\n', ", "))
            .help(help)
            .child(bar(format::bar(bucket.avg_cpu_percent, cpu_max, 0.02), c.text))
            .child(bar(format::bar(bucket.io_read_bytes, io_max, 0.01), c.link))
            .child(bar(format::bar(bucket.io_write_bytes, io_max, 0.01), c.attention))
    });
    let bars = row().w_full().h(128.0).gap(2.0).items_end().children(bars);
    let bars = col().w_full().child(bars).child(separator(app));
    col()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .child(row().w_full().gap(16.0).flex_wrap().children(legend))
        .child(bars)
}

fn can_signal(process: &Process) -> bool {
    use Category::{ProviderRoot, ServerChild, TerminalRoot};
    matches!(process.category, ServerChild | ProviderRoot | TerminalRoot)
}

fn tree(app: &App, diagnostics: &Diagnostics) -> El {
    let processes = diagnostics.snapshot.data.as_ref().map_or(&[][..], |data| &data.processes);
    let columns = [
        left(app, "Process", 0.19),
        left(app, "Category", 0.10),
        right(app, "CPU", 0.07),
        right(app, "CPU Time", 0.08),
        right(app, "Memory", 0.09),
        right(app, "Read/s", 0.09),
        right(app, "Write/s", 0.09),
        right(app, "Read Total", 0.08),
        right(app, "Write Total", 0.08),
        right(app, "PID", 0.07),
        right(app, "Kill", 0.06),
    ];
    let rows = format::visible(processes, &diagnostics.collapsed).into_iter().map(|process| {
        let id = process.identity;
        let key = format!("{}:{}", id.pid, id.start_time_ms);
        let open = (!process.child_pids.is_empty()).then(|| !diagnostics.collapsed.contains(&id));
        let name = Branch {
            key: format!("tree-{key}"),
            name: format::name(&process.name, &process.command),
            command: &process.command,
            depth: process.depth.min(7),
            color: format::category_color(app, process.category),
            open,
        };
        let meaning = match process.io_semantics {
            IoMeaning::Storage => "Storage bytes",
            IoMeaning::Logical => "Logical bytes",
            IoMeaning::AllIo => "All I/O bytes",
            IoMeaning::Unavailable => "Unavailable",
        };
        let written = number(app, bytes(app, process.io_write_bytes)).help(t(app, meaning, &[]));
        let kill = match can_signal(process) {
            true => signals(app, &format!("tree-{key}"), id),
            false => table::faint(app, "-".into()),
        };
        let cells = vec![
            name.build(app, move |app, _| super::toggle(app, id)),
            cut(app, &format::category(app, process.category)),
            number(app, format::cpu(app, process.cpu_percent)),
            number(app, format::cpu_time(app, process.cpu_time_ms / 1000.0)),
            number(app, bytes(app, process.resident_bytes)),
            number(app, format::rate(app, process.io_read_bytes_per_second)),
            number(app, format::rate(app, process.io_write_bytes_per_second)),
            number(app, bytes(app, process.io_read_bytes)),
            written,
            number(app, id.pid.to_string()),
            kill,
        ];
        (key, cells)
    });
    let empty = t!(app, "Waiting for the native process monitor.");
    let table = table::table(app, "tree-table", 1320.0, &columns, rows.collect(), empty);
    SettingsSection::new(t!(app, "Live process tree")).icon(Icon::Cpu).row(table).build(app)
}

fn attribution(app: &App, diagnostics: &Diagnostics) -> El {
    let entries =
        diagnostics.snapshot.data.as_ref().map_or(&[][..], |data| &data.attribution.entries);
    let columns = [
        left(app, "Component", 0.22),
        left(app, "Operation", 0.22),
        right(app, "Logical Read", 0.15),
        right(app, "Logical Write", 0.15),
        right(app, "Count", 0.13),
        right(app, "Time", 0.13),
    ];
    let rows = entries.iter().map(|entry| {
        let cells = vec![
            table::strong(app, &entry.component),
            cut(app, &entry.operation),
            number(app, bytes(app, entry.logical_read_bytes)),
            number(app, bytes(app, entry.logical_write_bytes)),
            number(app, tr(app).count(entry.count)),
            number(app, format!("{}s", format::short(app, entry.duration_ms / 1000.0))),
        ];
        (format!("{}:{}", entry.component, entry.operation), cells)
    });
    let empty = t!(app, "No instrumented application I/O has been recorded yet.");
    let table = table::table(app, "attribution-table", 720.0, &columns, rows.collect(), empty);
    let about = "Native counters identify which process is reading or writing. These application-level counters identify known T3 operations so process spikes can be correlated with specific persistence and logging paths.";
    SettingsSection::new(t!(app, "Instrumented application I/O"))
        .icon(Icon::Database)
        .description(t!(app, about))
        .row(table)
        .build(app)
}
