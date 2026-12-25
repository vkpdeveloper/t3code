//! What the server's trace files say: failures, slow work and warnings.

use rune::{El, Tx, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t, tr, ui_state};
use t3_ui::{Button, ButtonSize, Icon, SettingsSection, Tone, font};

use super::table::{
    self, Column, Figure, ago, figures, left, long, number, right, strong, warnings,
};
use super::{data::Traces, format, state, state_mut};
use crate::pages::words;

pub fn sections(app: &App, environment: &EnvironmentId) -> [El; 6] {
    [
        summary(app, environment),
        latest_failures(app),
        common_failures(app),
        slowest(app),
        logs(app),
        top_names(app),
    ]
}

/// The folder with the server's logs, and the editor to open it in.
fn folder(app: &App, environment: &str) -> Option<(String, String)> {
    let config = server::config(app, environment)?;
    let path = config.get("observability")?["logsDirectoryPath"].as_str()?;
    let editors = config.get("availableEditors")?.as_array()?;
    let editors: Vec<&str> = editors.iter().filter_map(|editor| editor.as_str()).collect();
    let favorite: Option<String> = ui_state::get(app, "header.editor");
    let favorite = editors.iter().find(|editor| Some(**editor) == favorite.as_deref());
    let editor = favorite.or_else(|| editors.first())?;
    Some((path.to_owned(), (*editor).to_owned()))
}

fn open_logs(app: &mut App, _: &mut Tx) {
    let Some(environment) = state(app).environment.clone() else { return };
    let Some((path, editor)) = folder(app, &environment) else { return };
    let opening = state(app).opening;
    let diagnostics = state_mut(app);
    (diagnostics.opening_logs, diagnostics.logs_error) = (true, None);
    let how = json!({ "cwd": path, "editor": editor, "position": {} });
    app.call(&environment, "shell.openInEditor", how, move |app, _, answer| {
        if state(app).opening == opening {
            let why = answer.err().map(|error| words::why(app, &error));
            let diagnostics = state_mut(app);
            (diagnostics.opening_logs, diagnostics.logs_error) = (false, why);
        }
    });
}

fn summary(app: &App, environment: &EnvironmentId) -> El {
    let diagnostics = state(app);
    let asked = &diagnostics.traces;
    let data = asked.data.as_ref();
    let logs = Button::icon(Icon::FolderOpen, t!(app, "Open logs folder"))
        .key("open-logs")
        .size(ButtonSize::Micro)
        .disabled(diagnostics.opening_logs || folder(app, environment).is_none())
        .on_press(open_logs);
    let action = row()
        .gap(8.0)
        .items_center()
        .child(table::checked(app, data.map(|data| &*data.read_at)))
        .child(logs.build(app))
        .child(table::refresh(
            app,
            "traces-refresh",
            "Refresh trace diagnostics",
            asked.pending,
            |app, _| super::refresh_traces(app),
        ));
    let figure = |label: &str, of: fn(&Traces) -> i64, bad: Tone| {
        let value = data.map(of);
        let tone = if value.is_some_and(|value| value > 0) { bad } else { Tone::Neutral };
        Figure::new(app, label, value.map(|value| tr(app).count(value))).tone(tone)
    };
    let slow = match data {
        Some(data) => {
            let duration = format::duration(app, data.slow_span_threshold_ms);
            t!(app, "Spans with a duration of {duration} or longer.", duration = duration)
        }
        None => t!(app, "Spans at or above the configured slow-span threshold."),
    };
    let summary = vec![
        figure("Spans", |data| data.record_count, Tone::Neutral),
        figure("Failures", |data| data.failure_count, Tone::Error),
        figure("Slow Spans", |data| data.slow_span_count, Tone::Warning).about(slow),
        figure("Parse Errors", |data| data.parse_error_count, Tone::Warning),
    ];
    let mut section = SettingsSection::new(t!(app, "Trace Diagnostics"))
        .action(action)
        .row(figures(app, "trace-figures", 4, summary));
    let read = data.and_then(|data| {
        let message = data.error.as_ref()?.message.clone();
        Some(match data.partial_failure {
            Some(true) => t!(
                app,
                "Some trace files could not be read, so diagnostics may be incomplete. {message}",
                message = message
            ),
            _ => message,
        })
    });
    let lines = [diagnostics.logs_error.as_deref(), read.as_deref(), asked.error.as_deref()];
    if let Some(lines) = warnings(app, lines) {
        section = section.row(lines);
    }
    section.build(app)
}

struct List {
    key: &'static str,
    title: &'static str,
    width: f32,
    loading: &'static str,
    empty: &'static str,
}

fn list(
    app: &App,
    list: &List,
    columns: &[Column],
    rows: impl Fn(&Traces) -> Vec<(String, Vec<El>)>,
) -> El {
    let asked = &state(app).traces;
    let empty = if asked.data.is_none() && asked.pending { list.loading } else { list.empty };
    let rows = asked.data.as_ref().map(rows).unwrap_or_default();
    let table = table::table(app, list.key, list.width, columns, rows, t!(app, empty));
    SettingsSection::new(t!(app, list.title)).row(table).build(app)
}

fn latest_failures(app: &App) -> El {
    let about = List {
        key: "latest-failures",
        title: "Latest Failures",
        width: 640.0,
        loading: "Loading failures...",
        empty: "No failed spans found.",
    };
    let columns = [
        left(app, "Span", 0.32),
        left(app, "Cause", 0.42),
        right(app, "Duration", 0.13),
        right(app, "Ended", 0.13),
    ];
    list(app, &about, &columns, |data| {
        let rows = data.latest_failures.iter().map(|failure| {
            let key = format!("latest:{}:{}", failure.trace_id, failure.span_id);
            let cells = vec![
                strong(app, &failure.name),
                long(app, format!("{key}:cause"), &failure.cause, 3, "Show full error"),
                number(app, format::duration(app, failure.duration_ms)),
                ago(app, &failure.ended_at),
            ];
            (key, cells)
        });
        rows.collect()
    })
}

fn common_failures(app: &App) -> El {
    let about = List {
        key: "common-failures",
        title: "Most Common Failures",
        width: 760.0,
        loading: "Loading failure groups...",
        empty: "No repeated failures found.",
    };
    let columns = [
        left(app, "Span", 0.32),
        right(app, "Count", 0.10),
        left(app, "Cause", 0.44),
        right(app, "Last Seen", 0.14),
    ];
    list(app, &about, &columns, |data| {
        let rows = data.common_failures.iter().map(|failure| {
            let key = format!("common:{}:{}", failure.name, failure.cause);
            let cells = vec![
                strong(app, &failure.name),
                number(app, tr(app).count(failure.count)),
                long(app, format!("{key}:cause"), &failure.cause, 3, "Show full error"),
                ago(app, &failure.last_seen_at),
            ];
            (key, cells)
        });
        rows.collect()
    })
}

fn slowest(app: &App) -> El {
    let about = List {
        key: "slowest-spans",
        title: "Slowest Spans",
        width: 900.0,
        loading: "Loading slow spans...",
        empty: "No spans found.",
    };
    let columns = [
        left(app, "Span", 0.42),
        right(app, "Duration", 0.12),
        right(app, "Ended", 0.12),
        left(app, "Trace", 0.34),
    ];
    list(app, &about, &columns, |data| {
        let rows = data.slowest_spans.iter().map(|span| {
            let cells = vec![
                strong(app, &span.name),
                number(app, format::duration(app, span.duration_ms)),
                ago(app, &span.ended_at),
                table::trace_id(app, &format!("slow-{}", span.span_id), &span.trace_id),
            ];
            (format!("slow:{}:{}", span.trace_id, span.span_id), cells)
        });
        rows.collect()
    })
}

fn logs(app: &App) -> El {
    let about = List {
        key: "span-logs",
        title: "Span Logs",
        width: 1100.0,
        loading: "Loading recent logs...",
        empty: "No warnings or errors found.",
    };
    let columns = [
        left(app, "Time", 0.10),
        left(app, "Level", 0.09),
        left(app, "Span", 0.21),
        left(app, "Message", 0.34),
        left(app, "Trace", 0.26),
    ];
    list(app, &about, &columns, |data| {
        let rows = data.latest_warning_and_error_logs.iter().enumerate().map(|(at, event)| {
            let serious = matches!(&*event.level.to_lowercase(), "error" | "fatal");
            let tone = if serious { Tone::Error } else { Tone::Warning };
            let level = text(event.level.clone()).font(font::SMALL_MEDIUM).color(tone.color(app));
            let key = format!("log:{}:{}:{at}", event.trace_id, event.seen_at);
            let cells = vec![
                ago(app, &event.seen_at),
                level.nowrap(),
                strong(app, &event.span_name),
                long(app, format!("{key}:message"), &event.message, 2, "Show full message"),
                table::trace_id(app, &format!("log-{at}"), &event.trace_id),
            ];
            (key, cells)
        });
        rows.collect()
    })
}

fn top_names(app: &App) -> El {
    let about = List {
        key: "top-spans",
        title: "Top Span Names",
        width: 760.0,
        loading: "Loading span names...",
        empty: "No spans found.",
    };
    let columns = [
        left(app, "Span", 0.48),
        right(app, "Count", 0.13),
        right(app, "Failures", 0.13),
        right(app, "Average", 0.13),
        right(app, "Max", 0.13),
    ];
    list(app, &about, &columns, |data| {
        let rows = data.top_spans_by_count.iter().map(|span| {
            let cells = vec![
                strong(app, &span.name),
                number(app, tr(app).count(span.count)),
                number(app, tr(app).count(span.failure_count)),
                number(app, format::duration(app, span.average_duration_ms)),
                number(app, format::duration(app, span.max_duration_ms)),
            ];
            (format!("top:{}", span.name), cells)
        });
        rows.collect()
    })
}
