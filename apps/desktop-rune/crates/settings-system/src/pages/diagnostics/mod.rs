//! Diagnostics: what T3 Code uses on a server, its processes, its traces and where it sends
//! telemetry. Everything is asked for only while the page shows.

mod data;
mod export;
mod format;
mod monitor;
mod processes;
mod table;
mod traces;

use std::collections::HashSet;
use std::time::Duration;

use rune::{Cx, El, Tx, col};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_rpc::{StreamEvent, Subscription};
use t3_settings_general::scope;
use t3_ui::{Button, ButtonSize, Confirm, Empty, Icon, Toast, confirm, toast};

use super::{on_open, page, words};
use data::{Identity, Live, Past, Signalled, Snapshot, Timeline, Traces};

const MINUTE: u32 = 60_000;
/// How far back the resource timeline goes and how wide its bars are, in milliseconds.
const TIMELINE: [(u32, u32); 4] =
    [(5 * MINUTE, 15_000), (15 * MINUTE, 30_000), (30 * MINUTE, MINUTE), (60 * MINUTE, 2 * MINUTE)];
const PAST: [(u32, u32); 4] = [
    (5 * MINUTE, 30_000),
    (15 * MINUTE, MINUTE),
    (30 * MINUTE, 2 * MINUTE),
    (60 * MINUTE, 5 * MINUTE),
];
const HISTORY_EVERY: Duration = Duration::from_secs(5);

struct Asked<T> {
    data: Option<T>,
    error: Option<String>,
    pending: bool,
}

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self { data: None, error: None, pending: false }
    }
}

struct Diagnostics {
    /// The server the page shows. `None` while the page is closed.
    environment: Option<EnvironmentId>,
    /// Counts openings, so answers and timers of an earlier one are dropped.
    opening: u64,
    follow: Option<Subscription>,
    snapshot: Asked<Snapshot>,
    timeline: Asked<Timeline>,
    timeline_window: usize,
    live: Asked<Live>,
    past: Asked<Past>,
    past_window: usize,
    traces: Asked<Traces>,
    collapsed: HashSet<Identity>,
    signalling: HashSet<Identity>,
    retrying: bool,
    opening_logs: bool,
    logs_error: Option<String>,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            environment: None,
            opening: 0,
            follow: None,
            snapshot: Asked::default(),
            timeline: Asked::default(),
            timeline_window: 1,
            live: Asked::default(),
            past: Asked::default(),
            past_window: 1,
            traces: Asked::default(),
            collapsed: HashSet::new(),
            signalling: HashSet::new(),
            retrying: false,
            opening_logs: false,
            logs_error: None,
        }
    }
}

pub fn register(app: &mut App) {
    app.insert(Diagnostics::default());
    export::register(app);
}

fn state(app: &App) -> &Diagnostics {
    app.get::<Diagnostics>()
}

fn state_mut(app: &mut App) -> &mut Diagnostics {
    app.get_mut::<Diagnostics>()
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    let Some(environment) = scope::environment(app) else {
        let nothing = t!(app, "Connect an environment to see diagnostics.");
        return Empty::new(nothing).icon(Icon::Server).build(app);
    };
    let ready = scope::is_ready(app, &environment);
    let open = {
        let environment = environment.clone();
        on_open(format!("diagnostics:{environment}:{ready}"), move |app, tx| {
            if ready {
                start(app, tx, &environment);
            }
        })
    };
    let leave = {
        let environment = environment.clone();
        col().key(format!("diagnostics-close:{environment}")).absolute(0.0, 0.0).on_unmount(
            move |app: &mut App, _: &mut Tx| {
                let diagnostics = state_mut(app);
                if diagnostics.environment.as_ref() == Some(&environment) {
                    diagnostics.environment = None;
                    diagnostics.follow = None;
                    diagnostics.opening += 1;
                }
            },
        )
    };
    let watch = col().child(open).child(leave);
    if !ready {
        let away = Empty::new(t!(app, "This environment is not connected.")).build(app);
        return page([away, watch]);
    }
    let sections = monitor::sections(app)
        .into_iter()
        .chain(processes::sections(app))
        .chain(traces::sections(app, &environment))
        .chain([export::section(app), watch]);
    page(sections)
}

fn start(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let before = std::mem::take(state_mut(app));
    *state_mut(app) = Diagnostics {
        environment: Some(environment.clone()),
        opening: before.opening + 1,
        timeline_window: before.timeline_window,
        past_window: before.past_window,
        ..Diagnostics::default()
    };
    follow(app);
    refresh_live(app);
    refresh_traces(app);
    keep_history(app);
    export::start(app, tx, environment);
}

fn follow(app: &mut App) {
    let Some(environment) = state(app).environment.clone() else { return };
    let opening = state(app).opening;
    let on = move |app: &mut App, _: &mut Tx, event| {
        let diagnostics = state_mut(app);
        if diagnostics.opening != opening {
            return;
        }
        let snapshot = &mut diagnostics.snapshot;
        snapshot.pending = false;
        match event {
            StreamEvent::Values(mut values) => {
                match values.pop().map(serde_json::from_value).transpose() {
                    Ok(Some(value)) => (snapshot.data, snapshot.error) = (Some(value), None),
                    Ok(None) => {}
                    Err(error) => snapshot.error = Some(error.to_string()),
                }
            }
            StreamEvent::End(Err(error)) => {
                let why = words::why(app, &error);
                state_mut(app).snapshot.error = Some(why);
            }
            StreamEvent::End(Ok(())) => {}
        }
    };
    state_mut(app).snapshot.pending = true;
    let follow = app.subscribe(&environment, "subscribeResourceTelemetry", json!({}), on);
    state_mut(app).follow = follow;
}

fn ask<T: DeserializeOwned + 'static>(
    app: &mut App,
    method: &str,
    payload: Value,
    at: fn(&mut Diagnostics) -> &mut Asked<T>,
) {
    let Some(environment) = state(app).environment.clone() else { return };
    let opening = state(app).opening;
    at(state_mut(app)).pending = true;
    app.call(&environment, method, payload, move |app, _, answer| {
        if state(app).opening != opening {
            return;
        }
        let answer = answer.map_err(|error| words::why(app, &error));
        let answer = answer.and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()));
        let asked = at(state_mut(app));
        asked.pending = false;
        match answer {
            Ok(data) => (asked.data, asked.error) = (Some(data), None),
            Err(why) => asked.error = Some(why),
        }
    });
}

fn refresh_live(app: &mut App) {
    ask(app, "server.getProcessDiagnostics", json!({}), |d| &mut d.live);
}

fn refresh_traces(app: &mut App) {
    ask(app, "server.getTraceDiagnostics", json!({}), |d| &mut d.traces);
}

fn span((window, bucket): (u32, u32)) -> Value {
    json!({ "windowMs": window, "bucketMs": bucket })
}

fn refresh_timeline(app: &mut App) {
    let payload = span(TIMELINE[state(app).timeline_window]);
    ask(app, "server.getResourceTelemetryHistory", payload, |d| &mut d.timeline);
}

fn refresh_past(app: &mut App) {
    let payload = span(PAST[state(app).past_window]);
    ask(app, "server.getProcessResourceHistory", payload, |d| &mut d.past);
}

/// Asks for both histories now and every few seconds until the page closes.
fn keep_history(app: &mut App) {
    refresh_timeline(app);
    refresh_past(app);
    let opening = state(app).opening;
    t3_ui::after(app, HISTORY_EVERY, move |app, _| {
        if state(app).opening == opening {
            keep_history(app);
        }
    });
}

fn retry_monitor(app: &mut App, _: &mut Tx) {
    let Some(environment) = state(app).environment.clone() else { return };
    let opening = state(app).opening;
    state_mut(app).retrying = true;
    app.call(&environment, "server.retryResourceTelemetry", json!({}), move |app, tx, answer| {
        if state(app).opening != opening {
            return;
        }
        state_mut(app).retrying = false;
        match answer {
            Ok(_) => {
                follow(app);
                refresh_timeline(app);
            }
            Err(error) => {
                let why = words::why(app, &error);
                let title = t!(app, "Could not restart resource monitor");
                toast(app, tx, Toast::error(title).description(why));
            }
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
enum Signal {
    Interrupt,
    Kill,
}

impl Signal {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Interrupt => "SIGINT",
            Self::Kill => "SIGKILL",
        }
    }
}

/// The two buttons that end a process.
fn signals(app: &App, key: &str, identity: Identity) -> El {
    let busy = state(app).signalling.contains(&identity);
    let button = |label: &str, signal: Signal| {
        let name = signal.as_str();
        let button = Button::new(label)
            .key(format!("{key}-{label}"))
            .size(ButtonSize::Micro)
            .tooltip(t!(app, "Send {signal}", signal = name))
            .disabled(busy)
            .on_press(move |app, tx| match signal {
                Signal::Interrupt => send(app, identity, signal),
                Signal::Kill => ask_to_kill(app, tx, identity),
            });
        match signal {
            Signal::Interrupt => button.ghost(),
            Signal::Kill => button.kind(t3_ui::ButtonKind::GhostDanger),
        }
        .build(app)
    };
    rune::row().gap(2.0).child(button("INT", Signal::Interrupt)).child(button("KILL", Signal::Kill))
}

fn ask_to_kill(app: &mut App, tx: &mut Tx, identity: Identity) {
    let opening = state(app).opening;
    let question = t!(
        app,
        "Send SIGKILL to process {pid}? This cannot be handled by the process.",
        pid = i64::from(identity.pid)
    );
    let question = Confirm::new(question)
        .action(t!(app, "Kill"))
        .cancel_label(t!(app, "Cancel"))
        .danger()
        .on_confirm(move |app, _| {
            if state(app).opening == opening {
                send(app, identity, Signal::Kill);
            }
        });
    confirm(app, tx, question);
}

/// The server refuses a process whose start time differs, so one that ended meanwhile and gave its
/// number to another is never hit.
fn send(app: &mut App, identity: Identity, signal: Signal) {
    let Some(environment) = state(app).environment.clone() else { return };
    if !state_mut(app).signalling.insert(identity) {
        return;
    }
    let name = signal.as_str();
    let payload =
        json!({ "pid": identity.pid, "startTimeMs": identity.start_time_ms, "signal": name });
    app.call(&environment, "server.signalProcess", payload, move |app, tx, answer| {
        state_mut(app).signalling.remove(&identity);
        refresh_live(app);
        let why = match answer.map(serde_json::from_value::<Signalled>) {
            Ok(Ok(Signalled { signaled: true, .. })) => return,
            Ok(Ok(Signalled { message, .. })) => message,
            Ok(Err(error)) => Some(error.to_string()),
            Err(error) => Some(words::why(app, &error)),
        };
        if why.as_ref().is_some_and(|why| why.contains("not a live descendant")) {
            let title = t!(app, "Process already exited");
            let about =
                "The process is not a child of the T3 Server. It might already have exited.";
            toast(app, tx, Toast::info(title).description(t!(app, about)));
            return;
        }
        let why = why.unwrap_or_else(|| t!(app, "Failed to send {signal}.", signal = name));
        let title = t!(app, "Could not send {signal}", signal = name);
        toast(app, tx, Toast::error(title).description(why));
    });
}

fn toggle(app: &mut App, identity: Identity) {
    let collapsed = &mut state_mut(app).collapsed;
    if !collapsed.remove(&identity) {
        collapsed.insert(identity);
    }
}
