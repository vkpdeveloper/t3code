//! The server's own child processes now and over the last hour.

use rune::{El, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{SettingsSection, font, separator, status_dot};

use super::data::{Bucket, Identity, Live, LiveProcess, Past};
use super::table::{self, Branch, Figure, cut, figures, left, number, right, warnings};
use super::{Diagnostics, PAST, format, monitor, signals, state, state_mut};
use crate::pages::words::bytes;

pub fn sections(app: &App) -> [El; 2] {
    let diagnostics = state(app);
    [live(app, diagnostics), past(app, diagnostics)]
}

fn live(app: &App, diagnostics: &Diagnostics) -> El {
    let asked = &diagnostics.live;
    let data = asked.data.as_ref();
    let action = row()
        .gap(8.0)
        .items_center()
        .child(table::checked(app, data.map(|data| &*data.read_at)))
        .child(table::refresh(
            app,
            "live-refresh",
            "Refresh process diagnostics",
            asked.pending,
            |app, _| super::refresh_live(app),
        ));
    let summary = vec![
        Figure::new(app, "Child Processes", data.map(|data| tr(app).count(data.process_count))),
        Figure::new(app, "CPU", data.map(|data| format::cpu(app, data.total_cpu_percent))).about(t!(
            app,
            "Total CPU across live child processes of the current server process. The desktop shell and other parent processes are not included."
        )),
        Figure::new(app, "Memory", data.map(|data| bytes(app, data.total_rss_bytes))).about(t!(
            app,
            "Total resident memory across live child processes of the current server process. The desktop shell and other parent processes are not included."
        )),
        Figure::new(app, "Server PID", data.map(|data| data.server_pid.to_string())),
    ];
    let mut section = SettingsSection::new(t!(app, "Live Processes")).action(action).row(figures(
        app,
        "live-figures",
        4,
        summary,
    ));
    let error = data.and_then(|data| data.error.as_ref()).map(|error| &*error.message);
    if let Some(lines) = warnings(app, [error, asked.error.as_deref()]) {
        section = section.row(lines);
    }
    section.row(live_table(app, diagnostics, data)).build(app)
}

/// The list without what sits deeper below a folded process.
fn unfolded<'a>(
    processes: &'a [LiveProcess],
    folded: impl Fn(&LiveProcess) -> bool,
) -> Vec<&'a LiveProcess> {
    let mut inside = None;
    let mut shown = Vec::new();
    for process in processes {
        if inside.is_some_and(|depth| process.depth > depth) {
            continue;
        }
        inside = folded(process).then_some(process.depth);
        shown.push(process);
    }
    shown
}

fn kind(app: &App, process: &LiveProcess) -> String {
    if process.depth > 0 {
        return t!(app, "Subprocess");
    }
    let is_agent = process
        .command
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .any(|word| matches!(word, "codex" | "claude" | "opencode" | "cursor"));
    t3_prefs::t_in(app, "process type", if is_agent { "Agent" } else { "Process" }, &[])
}

fn live_table(app: &App, diagnostics: &Diagnostics, data: Option<&Live>) -> El {
    let columns = [
        left(app, "Name", 0.24),
        right(app, "CPU", 0.08),
        right(app, "Memory", 0.10),
        left(app, "Command", 0.24),
        right(app, "PID", 0.10),
        left(app, "Type", 0.13),
        right(app, "Kill", 0.11),
    ];
    let id =
        |process: &LiveProcess| Identity { pid: process.pid, start_time_ms: process.start_time_ms };
    let processes = data.map_or(&[][..], |data| &data.processes);
    let folded = |process: &LiveProcess| diagnostics.collapsed.contains(&id(process));
    let rows = unfolded(processes, folded).into_iter().map(|process| {
        let id = id(process);
        let key = format!("live-{}", process.pid);
        let name = Branch {
            key: key.clone(),
            name: format::name(&process.name, &process.command),
            command: &process.command,
            depth: process.depth.min(6),
            color: app.colors.success,
            open: (!process.child_pids.is_empty()).then(|| !folded(process)),
        };
        let cells = vec![
            name.build(app, move |app, _| super::toggle(app, id)),
            number(app, format::cpu(app, process.cpu_percent)),
            number(app, bytes(app, process.rss_bytes)),
            command(app, &process.command),
            number(app, process.pid.to_string()),
            cut(app, &kind(app, process)),
            signals(app, &key, id),
        ];
        (key, cells)
    });
    let empty = match data {
        None if diagnostics.live.pending => t!(app, "Loading live processes..."),
        _ => t!(app, "No live descendant processes found."),
    };
    table::table(app, "live-table", 860.0, &columns, rows.collect(), empty)
}

fn command(app: &App, command: &str) -> El {
    let shown = text(command.to_owned()).font(font::MONO).color(app.colors.text_muted);
    shown.truncate().shrink().help_when_truncated(command)
}

fn past(app: &App, diagnostics: &Diagnostics) -> El {
    let asked = &diagnostics.past;
    let data = asked.data.as_ref();
    let chosen = diagnostics.past_window;
    let action = row()
        .gap(8.0)
        .items_center()
        .child(monitor::windows(
            app,
            "past-window",
            "Process history period",
            &PAST,
            chosen,
            |app, at| {
                state_mut(app).past_window = at;
                super::refresh_past(app);
            },
        ))
        .child(table::checked(app, data.map(|data| &*data.read_at)))
        .child(table::refresh(
            app,
            "past-refresh",
            "Refresh resource history",
            asked.pending && data.is_none(),
            |app, _| super::refresh_past(app),
        ));
    let interval = data.map(|data| match data.sample_interval_ms {
        0.0 => t!(app, "On demand"),
        ms => format::duration(app, ms),
    });
    let time = data.map(|data| format::cpu_time(app, data.total_cpu_seconds_approx));
    let samples = data.map(|data| tr(app).count(data.retained_sample_count));
    let count = data.map(|data| tr(app).count(data.top_processes.len() as i64));
    let summary = vec![
        Figure::new(app, "CPU Time", time).about(t!(
            app,
            "Approximate active CPU time for the T3 server root process and its descendants during the selected window. It grows only while sampled processes use CPU and older samples leave as the window moves."
        )),
        Figure::new(app, "Samples", samples).about(t!(
            app,
            "In-memory process samples retained by the server. The server samples only while diagnostics is open, and this resets when the server restarts."
        )),
        Figure::new(app, "Interval", interval),
        Figure::new(app, "Processes", count),
    ];
    let mut section = SettingsSection::new(t!(app, "Resource History"))
        .action(action)
        .row(figures(app, "past-figures", 4, summary));
    let error = data.and_then(|data| data.error.as_ref()).map(|error| &*error.message);
    if let Some(lines) = warnings(app, [error, asked.error.as_deref()]) {
        section = section.row(lines);
    }
    section
        .row(chart(app, data.map_or(&[], |data| &data.buckets)))
        .row(past_table(app, asked.pending, data))
        .build(app)
}

/// Each bar is the average, with the peak faint behind it.
fn chart(app: &App, buckets: &[Bucket]) -> El {
    let c = &app.colors;
    let max = buckets.iter().map(|bucket| bucket.max_cpu_percent).fold(1.0, f64::max);
    let bars = buckets.iter().map(|bucket| {
        let height = |value: f64| (value / max).clamp(0.02, 1.0) as f32;
        let percent = |value: f64| tr(app).decimal(value, 1);
        let (average, peak) = (percent(bucket.avg_cpu_percent), percent(bucket.max_cpu_percent));
        let label = t!(
            app,
            "Average CPU {average}%, peak CPU {peak}%",
            average = average.clone(),
            peak = peak.clone()
        );
        let bar = |height: f32, color| {
            let bar = el().w_full().h_frac(height).radius(1.5).fill(color);
            col().absolute(0.0, 0.0).w_full().h_full().justify_end().child(bar)
        };
        el().key(bucket.started_at.clone())
            .h_full()
            .grow(1.0)
            .min_w(3.0)
            .hover_fill(c.row_hover)
            .role("img")
            .label(label)
            .help(t!(app, "Avg {average}%, peak {peak}%", average = average, peak = peak))
            .child(bar(height(bucket.max_cpu_percent), c.link.alpha(0.3)))
            .child(bar(height(bucket.avg_cpu_percent), c.link))
    });
    let bars = row().w_full().h(112.0).gap(2.0).items_end().children(bars);
    col().w_full().px(16.0).py(12.0).child(bars).child(separator(app))
}

fn past_table(app: &App, pending: bool, data: Option<&Past>) -> El {
    let columns = [
        left(app, "Process", 0.22),
        right(app, "CPU Time", 0.10),
        right(app, "Current", 0.09),
        right(app, "Average", 0.09),
        right(app, "Peak", 0.09),
        right(app, "Max Mem", 0.10),
        left(app, "Command", 0.21),
        right(app, "PID", 0.10),
    ];
    let processes = data.map_or(&[][..], |data| &data.top_processes);
    let children = processes.iter().filter(|process| !process.is_server_root);
    let shallowest = children.map(|process| process.depth).min();
    let rows = processes.iter().map(|process| {
        let depth = match shallowest {
            Some(least) if !process.is_server_root => (process.depth - least + 1).min(6),
            _ => 0,
        };
        let name = format::short_name(format::name(&process.name, &process.command));
        let label = match process.is_server_root {
            true => t!(app, "Root process {name}", name = name.clone()),
            false => t!(app, "Child process {name}", name = name.clone()),
        };
        let color = if process.is_server_root { app.colors.accent } else { app.colors.success };
        let shown = text(name).font(font::SMALL_MEDIUM).color(app.colors.text);
        let name = row()
            .min_w(0.0)
            .pl(depth as f32 * 10.0)
            .gap(8.0)
            .items_center()
            .label(label)
            .child(status_dot(color, 6.0))
            .child(shown.truncate().shrink().help(&*process.command));
        let cells = vec![
            name,
            number(app, format::cpu_time(app, process.cpu_seconds_approx)),
            number(app, format::cpu(app, process.current_cpu_percent)),
            number(app, format::cpu(app, process.avg_cpu_percent)),
            number(app, format::cpu(app, process.max_cpu_percent)),
            number(app, bytes(app, process.max_rss_bytes)),
            command(app, &process.command),
            number(app, process.pid.to_string()),
        ];
        (process.process_key.clone(), cells)
    });
    let empty = match data {
        None if pending => t!(app, "Collecting process resource samples..."),
        _ => t!(app, "No process resource samples found for this window."),
    };
    table::table(app, "past-table", 960.0, &columns, rows.collect(), empty)
}
