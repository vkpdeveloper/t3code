//! Where a server sends its traces, metrics and logs.

use std::collections::HashMap;

use rune::{El, Tx, col, el, row, text};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerSettings};
use t3_prefs::{t, t_in};
use t3_settings_general::scope::{self, Kind};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, SettingsSection, Toast, Tone, font, input,
    status_dot, toast,
};

use super::data::Endpoint;
use crate::pages::controls::{draft, drafting};
use crate::pages::{Pages, words};

struct Signal {
    /// As the setting and the running server name it, such as `otlpTracesUrl`.
    wire: &'static str,
    name: &'static str,
    label: &'static str,
    saved: fn(&ServerSettings) -> &String,
}

const SIGNALS: [Signal; 3] = [
    Signal {
        wire: "otlpTraces",
        name: "traces",
        label: "Traces endpoint",
        saved: |settings| &settings.observability.otlp_traces_url,
    },
    Signal {
        wire: "otlpMetrics",
        name: "metrics",
        label: "Metrics endpoint",
        saved: |settings| &settings.observability.otlp_metrics_url,
    },
    Signal {
        wire: "otlpLogs",
        name: "logs",
        label: "Logs endpoint",
        saved: |settings| &settings.observability.otlp_logs_url,
    },
];

struct Check {
    url: String,
    /// `None` until the server answers.
    result: Option<Endpoint>,
}

#[derive(Default)]
struct Export {
    environment: Option<EnvironmentId>,
    /// The latest check of each signal, by its name.
    checks: HashMap<&'static str, Check>,
    saving: bool,
    saved: bool,
}

pub fn register(app: &mut App) {
    app.insert(Export::default());
}

/// Checks the addresses in use when the page opens.
pub fn start(app: &mut App, _: &mut Tx, environment: &EnvironmentId) {
    let environment = environment.clone();
    let export = Export { environment: Some(environment.clone()), ..Export::default() };
    *app.get_mut::<Export>() = export;
    for signal in &SIGNALS {
        let fixed = fixed(app, &environment, signal).map(|fixed| fixed.url);
        let saved = (signal.saved)(server::settings(app, &environment)).clone();
        check(app, &environment, signal, fixed.unwrap_or(saved));
    }
}

fn running<'a>(app: &'a App, environment: &str, field: &str) -> Option<&'a str> {
    server::config(app, environment)?.get("observability")?.get(field)?.as_str()
}

/// An address the server was started with, which wins over the saved one.
struct Fixed {
    url: String,
    label: String,
    variable: Option<String>,
}

fn fixed(app: &App, environment: &str, signal: &Signal) -> Option<Fixed> {
    let field = |end: &str| running(app, environment, &format!("{}{end}", signal.wire));
    let label = match field("Source")? {
        "environment" => t!(app, "Set by environment"),
        "bootstrap" => t!(app, "Set by desktop"),
        _ => return None,
    };
    let variable = field("Variable").map(str::to_owned);
    Some(Fixed { url: field("Url")?.to_owned(), label, variable })
}

fn is_http(url: &str) -> bool {
    let url = url.to_lowercase();
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty())
}

fn can_check(app: &App, environment: &str) -> bool {
    server::capability(app, environment, "otlpEndpointCheck")
}

fn check(app: &mut App, environment: &EnvironmentId, signal: &'static Signal, url: String) {
    if !is_http(&url) || !can_check(app, environment) {
        return;
    }
    let attempt = Check { url: url.clone(), result: None };
    app.get_mut::<Export>().checks.insert(signal.name, attempt);
    let payload = json!({ "signal": signal.name, "url": url });
    let owner = environment.clone();
    app.call(environment, "server.checkOtlpEndpoint", payload, move |app, tx, answer| {
        let export = app.get_mut::<Export>();
        let current = export.checks.get(signal.name).is_some_and(|check| check.url == url);
        if export.environment.as_ref() != Some(&owner) || !current {
            return;
        }
        match answer.map(serde_json::from_value) {
            Ok(Ok(result)) => {
                export.checks.insert(signal.name, Check { url, result: Some(result) });
            }
            Ok(Err(_)) => drop(export.checks.remove(signal.name)),
            Err(error) => {
                export.checks.remove(signal.name);
                let why = words::why(app, &error);
                toast(app, tx, Toast::error(t!(app, "Something went wrong")).description(why));
            }
        }
    });
}

fn status(app: &App, url: &str, check: Option<&Check>) -> (String, Tone) {
    if url.is_empty() {
        return (t_in(app, "export disabled", "Off", &[]), Tone::Neutral);
    }
    let Some(check) = check.filter(|check| check.url == url) else {
        return (t!(app, "Not checked"), Tone::Neutral);
    };
    match &check.result {
        None => (t!(app, "Checking…"), Tone::Warning),
        Some(Endpoint::Accepted { latency_ms }) => {
            (t!(app, "Connected · {ms} ms", ms = latency_ms.round() as i64), Tone::Success)
        }
        Some(Endpoint::Rejected { status }) => {
            (t!(app, "Rejected · HTTP {status}", status = *status as i64), Tone::Error)
        }
        Some(Endpoint::Unreachable { timed_out: true }) => (t!(app, "Timed out"), Tone::Error),
        Some(Endpoint::Unreachable { timed_out: false }) => (t!(app, "Unreachable"), Tone::Error),
    }
}

fn key(signal: &Signal) -> String {
    format!("export-{}", signal.name)
}

/// What each field holds where it differs from the saved address.
fn changes(app: &App, environment: &str) -> Vec<(&'static Signal, String)> {
    let settings = server::settings(app, environment);
    let changed = SIGNALS.iter().filter_map(|signal| {
        let saved = (signal.saved)(settings);
        let typed = draft(app, &key(signal), saved).text.trim().to_owned();
        (typed != *saved).then_some((signal, typed))
    });
    changed.collect()
}

fn forget_drafts(app: &mut App) {
    let drafts = &mut app.get_mut::<Pages>().drafts;
    for signal in &SIGNALS {
        drafts.take(&key(signal));
    }
}

fn save(app: &mut App, tx: &mut Tx) {
    let Some(environment) = app.get::<Export>().environment.clone() else { return };
    let changes = changes(app, &environment);
    let invalid = changes.iter().any(|(_, url)| !url.is_empty() && !is_http(url));
    if invalid {
        let line = "Enter an HTTP or HTTPS endpoint, or leave empty to disable export.";
        toast(app, tx, Toast::error(t!(app, line)));
        return;
    }
    if changes.is_empty() || app.get::<Export>().saving {
        return;
    }
    let patch =
        changes.into_iter().map(|(signal, url)| (format!("{}Url", signal.wire), url.into()));
    let payload = json!({ "patch": { "observability": Map::<String, Value>::from_iter(patch) } });
    let export = app.get_mut::<Export>();
    (export.saving, export.saved) = (true, false);
    let owner = environment.clone();
    app.call(&environment, "server.updateSettings", payload, move |app, tx, answer| {
        let export = app.get_mut::<Export>();
        if export.environment.as_ref() != Some(&owner) {
            return;
        }
        export.saving = false;
        match answer {
            Ok(_) => {
                export.saved = true;
                forget_drafts(app);
            }
            Err(error) => {
                let why = words::why(app, &error);
                toast(app, tx, Toast::error(t!(app, "Something went wrong")).description(why));
            }
        }
    });
}

fn discard(app: &mut App, _: &mut Tx) {
    let Some(environment) = app.get::<Export>().environment.clone() else { return };
    forget_drafts(app);
    app.get_mut::<Export>().saved = false;
    for signal in &SIGNALS {
        let saved = (signal.saved)(server::settings(app, &environment)).clone();
        let known = app.get::<Export>().checks.get(signal.name).is_some_and(|c| c.url == saved);
        if !known && fixed(app, &environment, signal).is_none() {
            check(app, &environment, signal, saved);
        }
    }
}

pub fn section(app: &App) -> El {
    let section = SettingsSection::new(t!(app, "OpenTelemetry export"));
    let environment =
        scope::environment(app).filter(|_| scope::scope(app).kind == Kind::Environment);
    let Some(environment) = environment else {
        let line = t!(app, "Choose one environment to configure its telemetry exports.");
        let line = el().px(16.0).py(12.0).child(words::faint(app, line));
        return col().key("telemetry-export").child(section.row(line).build(app));
    };
    let export = app.get::<Export>();
    let about = "Send traces, metrics, and logs to an OTLP HTTP receiver. Restart the server to apply. Environment variables override these settings.";
    let fields = SIGNALS.iter().map(|signal| field(app, export, &environment, signal));
    let changed = !changes(app, &environment).is_empty();
    let button = |label: String, key: &str| {
        Button::new(label).key(key).size(ButtonSize::Xs).disabled(!changed || export.saving)
    };
    let label = if export.saving { t!(app, "Saving…") } else { t!(app, "Save") };
    let done = export.saved.then(|| t!(app, "Saved. Restart the server to apply."));
    let actions = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(words::faint(app, done.unwrap_or_default()).role("status").grow(1.0).shrink())
        .child(button(t!(app, "Discard"), "export-discard").on_press(discard).build(app))
        .child(button(label, "export-save").primary().on_press(save).build(app));
    let form = col().w_full().px(16.0).py(14.0).gap(16.0).children(fields).child(actions);
    let section = section.description(t!(app, about)).row(form).build(app);
    col().key("telemetry-export").w_full().child(section)
}

fn field(app: &App, export: &Export, environment: &EnvironmentId, signal: &'static Signal) -> El {
    let c = &app.colors;
    let saved = (signal.saved)(server::settings(app, environment)).clone();
    let edit = draft(app, &key(signal), &saved);
    let fixed = fixed(app, environment, signal);
    let url = fixed.as_ref().map_or_else(|| edit.text.trim().to_owned(), |it| it.url.clone());
    let checks = can_check(app, environment);
    let latest = export.checks.get(signal.name);
    let found = checks.then(|| status(app, &url, latest));
    let found = match (&fixed, found) {
        (Some(fixed), Some((label, tone))) => Some((format!("{} · {label}", fixed.label), tone)),
        (Some(fixed), None) => Some((fixed.label.clone(), Tone::Neutral)),
        (None, found) => found,
    };
    let title = t!(app, signal.label);
    let head = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .children(found.as_ref().map(|(_, tone)| status_dot(tone.color(app), 6.0)))
        .child(text(title.clone()).font(font::SMALL_MEDIUM).color(c.text).shrink())
        .child(el().grow(1.0))
        .children(found.map(|(label, _)| {
            text(label).font(font::SMALL).color(c.text_muted).truncate().shrink()
        }));
    let start = drafting(key(signal), saved.clone());
    let typed = input(&edit, title, FieldSize::Sm)
        .placeholder(format!("http://localhost:4318/v1/{}", signal.name))
        .on_edit(move |app: &mut App| {
            app.get_mut::<Export>().saved = false;
            start(app)
        })
        .on_submit(save)
        .build(&app.kit);
    let waiting = latest.is_some_and(|check| check.url == url && check.result.is_none());
    let test = checks.then(|| {
        let (environment, url) = (environment.clone(), url.clone());
        Button::new(t!(app, "Test"))
            .key(format!("{}-test", key(signal)))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .disabled(waiting || !is_http(&url))
            .on_press(move |app, _| check(app, &environment, signal, url.clone()))
            .build(app)
    });
    let line = row().w_full().gap(8.0).items_center();
    let line = line.child(el().grow(1.0).min_w(0.0).child(typed)).children(test);
    let now = running(app, environment, &format!("{}Url", signal.wire)).unwrap_or_default();
    let variable = fixed.and_then(|fixed| fixed.variable);
    let note = (saved != now || variable.is_some()).then(|| {
        let line = match now {
            "" => t!(app, "Running: Disabled"),
            url => t!(app, "Running: {url}", url = url),
        };
        words::faint(app, variable.map_or(line.clone(), |name| format!("{line} ({name})")))
    });
    col().key(key(signal)).w_full().gap(6.0).child(head).child(line).children(note)
}
