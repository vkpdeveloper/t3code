//! What the hosts and the last actions have to say, above the devices.

use rune::{Color, El, ScrollSpec, Tx, col, row, text};
use t3_core::{App, EnvironmentId, ThreadRef, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Placement, Popover, font, icon};

use crate::model::{Diagnostic, Host, HostStatus};
use crate::state::{self, Environment};

pub fn view(app: &App, thread: &ThreadRef, environment: &Environment, active: bool) -> El {
    let id = &thread.environment;
    let mut all = Vec::new();
    if !active {
        let found = environment.state.diagnostics();
        all.extend(found.iter().filter_map(|it| warning(app, id, environment, it)));
    }
    all.extend(host_updates(app, id, environment));
    all.extend(booting(app, thread, environment));
    if let Some(error) = state::thread(app, thread).and_then(|state| state.error.as_ref()) {
        let of = thread.clone();
        all.push(failure(app, "device-error", error, move |app| {
            state::thread_mut(app, &of).error = None;
        }));
    }
    if let Some(error) = &environment.stop_error {
        let id = id.clone();
        all.push(failure(app, "device-stop-error", error, move |app| {
            state::environment_mut(app, &id).stop_error = None;
        }));
    }
    col().key("device-notices").w_full().fill(app.colors.canvas).children(all)
}

fn strip(app: &App, key: String) -> El {
    row()
        .key(key)
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .items_start()
        .border_sides([0.0, 0.0, 1.0, 0.0], app.colors.hairline)
        .transition(motion::rise())
}

/// Level with the first line of the words beside it.
fn mark(color: Color) -> El {
    row()
        .h(font::SMALL.line_height)
        .items_center()
        .child(icon(Icon::CircleAlert, 14.0).color(color))
}

fn cause(found: &Diagnostic) -> String {
    let platforms: Vec<&str> = found.incomplete.iter().map(|platform| platform.wire()).collect();
    format!("{}\0{}", platforms.join(","), found.detail)
}

fn warning(
    app: &App,
    id: &EnvironmentId,
    environment: &Environment,
    found: &Diagnostic,
) -> Option<El> {
    let c = &app.colors;
    let cause = cause(found);
    if environment.dismissed.get(&found.host_id) == Some(&cause) {
        return None;
    }
    let host = found.label.as_str();
    let message = match found.incomplete.as_slice() {
        [first, second] => t!(
            app,
            "{first} and {second} lists on {host} may be incomplete.",
            first = first.name(),
            second = second.name(),
            host = host
        ),
        [platform] => t!(
            app,
            "{platform} list on {host} may be incomplete.",
            platform = platform.name(),
            host = host
        ),
        _ => t!(app, "Device discovery on {host} reported a warning.", host = host),
    };
    let small = |button: Button| button.kind(ButtonKind::Ghost).size(ButtonSize::Micro);
    let retry = (!found.incomplete.is_empty()).then(|| {
        let retrying = environment.retrying.contains(&found.host_id);
        let (id, host_id) = (id.clone(), found.host_id.clone());
        small(Button::new(t(app, if retrying { "Retrying…" } else { "Retry" }, &[])))
            .key(format!("retry-discovery-{}", found.host_id))
            .disabled(retrying)
            .tooltip(t!(app, "Retry device discovery on {host}", host = host))
            .on_press(move |app, _| state::retry_host(app, &id, &host_id, false))
            .build(app)
    });
    let details = small(Button::new(t(app, "Details", &[])))
        .key(format!("discovery-details-{}", found.host_id))
        .build(app);
    let details = Popover::new(format!("discovery-{}", found.host_id))
        .label(t!(app, "Details for {host}", host = host))
        .placement(Placement::BottomEnd)
        .width(384.0)
        .padding(12.0)
        .build(app, details, || {
            text(found.detail.clone()).font(font::MONO).color(c.text_muted).wrap().selectable(true)
        });
    let (id, host_id) = (id.clone(), found.host_id.clone());
    let dismiss = Button::icon(Icon::X, t!(app, "Dismiss device warning for {host}", host = host));
    let dismiss = small(dismiss)
        .key(format!("dismiss-discovery-{}", found.host_id))
        .on_press(move |app, _| {
            let environment = state::environment_mut(app, &id);
            environment.dismissed.insert(host_id.clone(), cause.clone());
        })
        .build(app);
    let words = row()
        .grow(1.0)
        .w(224.0)
        .shrink()
        .gap(8.0)
        .items_start()
        .child(mark(c.attention))
        .child(text(message).font(font::SMALL).color(c.text_muted).wrap().shrink());
    let actions = row().gap(2.0).items_center().children(retry).child(details).child(dismiss);
    Some(
        strip(app, format!("discovery-warning-{}", found.host_id))
            .role("status")
            .flex_wrap()
            .items_center()
            .child(words)
            .child(actions),
    )
}

/// Hosts that are getting ready, and hosts that could not. Setup shows them too.
pub fn host_updates(app: &App, id: &EnvironmentId, environment: &Environment) -> Vec<El> {
    let c = &app.colors;
    let state = &environment.state;
    if state.host_status == HostStatus::Disabled {
        return Vec::new();
    }
    let update = |host: &Host| {
        let status = state.host_statuses.get(&host.id)?;
        let fallback = match status.status {
            HostStatus::Failed => "Device support could not start.",
            HostStatus::Installing => "Installing device tools…",
            HostStatus::Starting => "Starting device tools…",
            _ => return None,
        };
        let failed = status.status == HostStatus::Failed;
        let detail = status.detail.clone().unwrap_or_else(|| t(app, fallback, &[]));
        let small = |line: String| text(line).font(font::SMALL).color(c.text_muted).wrap();
        let mut words = col()
            .grow(1.0)
            .w(0.0)
            .gap(2.0)
            .child(text(host.label.clone()).font(font::SMALL_MEDIUM).color(c.text).truncate())
            .child(small(detail));
        if failed {
            words = words.child(small(t(
                app,
                "Check the host connection and network access, then retry. Your device settings are saved.",
                &[],
            )));
        }
        let retry = (failed && state.supports_host_retry).then(|| {
            let retrying = environment.retrying.contains(&host.id);
            let (id, host) = (id.clone(), host.id.clone());
            Button::new(t(app, if retrying { "Retrying…" } else { "Retry" }, &[]))
                .key(format!("retry-host-{host}"))
                .size(ButtonSize::Compact)
                .disabled(!environment.retrying.is_empty())
                .on_press(move |app, _| state::retry_host(app, &id, &host, true))
                .build(app)
        });
        let role = if failed { "alert" } else { "status" };
        let strip = strip(app, format!("host-update-{}", host.id)).role(role).gap(12.0);
        Some(strip.child(words).children(retry))
    };
    state.hosts.iter().filter_map(update).collect()
}

fn booting(app: &App, thread: &ThreadRef, environment: &Environment) -> Option<El> {
    let booting = environment.state.booting_devices.iter();
    let names: Vec<&str> = booting
        .filter(|device| *device.thread_id == *thread.thread)
        .map(|device| device.name.as_str())
        .collect();
    (!names.is_empty()).then(|| {
        let names = names.join(", ");
        let line = t!(app, "Starting {names}… This can take a minute.", names = names.as_str());
        strip(app, "device-booting".into())
            .role("status")
            .child(text(line).font(font::SMALL).color(app.colors.text_muted).wrap().shrink())
    })
}

fn failure(app: &App, key: &str, error: &str, dismiss: impl Fn(&mut App) + 'static) -> El {
    let c = &app.colors;
    let words = col()
        .key("message")
        .grow(1.0)
        .w(0.0)
        .max_h(128.0)
        .scroll(ScrollSpec::default())
        .child(text(error.to_owned()).font(font::SMALL).color(c.error).wrap().selectable(true));
    let dismiss = Button::icon(Icon::X, t(app, "Dismiss device error", &[]))
        .key(format!("dismiss-{key}"))
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Micro)
        .on_press(move |app: &mut App, _: &mut Tx| dismiss(app))
        .build(app);
    strip(app, key.to_owned())
        .role("alert")
        .fill(c.error.alpha(0.05))
        .child(mark(c.error))
        .child(words)
        .child(dismiss)
}
