//! Simulators and emulators: whether servers offer them, whether agents may use them, and the
//! machines and services they come from.

mod expo;
mod model;
mod simlock;
mod sources;
mod ssh;

use std::collections::{HashMap, HashSet};

use rune::{Cx, El, ScrollSpec, Tx, col, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, StreamEvent, Subscription};
use t3_device::codec;
use t3_prefs::{t, t_in};
use t3_settings_general::scope;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Popover, SettingsRow, SettingsSection, Toast, Toggle, font,
    separator, text_button, toast,
};

use super::scoped::{Scoped, field};
use super::{on_open, page, words};
use model::{State, Status, Version};

/// What a switch or a version button waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Work {
    Hub,
    Agent,
    Check,
    Update(Tool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Hub,
    Agent,
}

#[derive(Default)]
struct Server {
    _follow: Option<Subscription>,
    state: Option<State>,
}

/// A change on its way to several servers at once.
struct Batch {
    waiting: usize,
    failed: Vec<String>,
}

#[derive(Default)]
struct Devices {
    /// The servers in view, only while the page is open.
    servers: HashMap<EnvironmentId, Server>,
    work: Option<Work>,
    update_error: Option<(Tool, String)>,
    /// Hosts asked to start again, by server and id.
    retrying: HashSet<(EnvironmentId, String)>,
    batch: Option<Batch>,
    checks: ssh::Checks,
    editing: Option<Editing>,
}

enum Editing {
    Ssh(ssh::Draft),
    Expo(expo::Draft),
    Simlock(simlock::Draft),
}

fn devices(app: &App) -> &Devices {
    app.get::<Devices>()
}

fn devices_mut(app: &mut App) -> &mut Devices {
    app.get_mut::<Devices>()
}

pub fn register(app: &mut App) {
    app.insert(Devices::default());
    app.on::<Navigate>(|app, _, to| {
        if to.0 != Route::Settings("devices") {
            *devices_mut(app) = Devices::default();
        }
    });
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    ssh::dialog(app);
    expo::dialog(app);
    simlock::dialog(app);
    let scoped = Scoped::new(app);
    let here = scoped.environments();
    let follow = on_open(format!("devices:{here:?}"), move |app, _| follow(app, &here));
    page([settings(app, &scoped).child(follow), sources::section(app, &scoped), video(app)])
}

fn follow(app: &mut App, environments: &[EnvironmentId]) {
    devices_mut(app).servers.retain(|id, _| environments.contains(id));
    for id in environments {
        if devices(app).servers.contains_key(id) {
            continue;
        }
        let theirs = id.clone();
        let live = app.subscribe(id, "subscribeDeviceState", json!({}), move |app, _, event| {
            let StreamEvent::Values(values) = event else { return };
            let state = values.into_iter().next_back().and_then(|it| State::deserialize(it).ok());
            if let (Some(state), Some(server)) = (state, devices_mut(app).servers.get_mut(&theirs))
            {
                server.state = Some(state);
            }
        });
        let server = Server { _follow: live, state: None };
        devices_mut(app).servers.insert(id.clone(), server);
    }
}

fn state<'a>(app: &'a App, environment: &EnvironmentId) -> Option<&'a State> {
    devices(app).servers.get(environment)?.state.as_ref()
}

/// The server whose versions and problems the first section shows.
fn first(app: &App, scoped: &Scoped) -> Option<EnvironmentId> {
    let all = scoped.environments();
    scope::environment(app).filter(|id| all.contains(id)).or_else(|| all.into_iter().next())
}

fn settings(app: &App, scoped: &Scoped) -> El {
    let first = first(app, scoped);
    let state = first.as_ref().and_then(|id| state(app, id));
    let busy = state.is_some_and(State::is_busy);
    let work = devices(app).work;
    let waits = |app: &App| {
        let words = match state.map(|state| state.host_status) {
            Some(Status::Installing) => "Installing…",
            Some(Status::Starting) => "Starting…",
            _ => "Updating…",
        };
        words::faint(app, t(app, words, &[])).role("status")
    };
    let version = |tool, words: &str| {
        row()
            .gap(4.0)
            .items_center()
            .child(words::faint(app, words.to_owned()))
            .child(tool_version(app, first.as_ref(), state, tool))
    };

    let hub = scoped.shown(app, |settings| settings.enable_device_support);
    let hub_off = scoped.in_project() || state.is_none() || busy || work.is_some();
    let toggle = Toggle::new("device-hub-switch", t(app, "Device hub", &[]), hub.value)
        .mixed(hub.mixed)
        .hide_label()
        .disabled(hub_off)
        .on_change(|app, on, tx| {
            let input = if on {
                json!({"enabled": true, "onboardingCompleted": true})
            } else {
                json!({"enabled": false, "agentAccessEnabled": false})
            };
            configure(app, tx, Work::Hub, &input);
        });
    let title = t(app, "Use devices", &[]);
    let support = field!(enable_device_support);
    let hub_row = scoped
        .row(app, "device-hub", &title, "enableDeviceSupport", support)
        .description(t(app, "Open simulators and emulators in the Device panel.", &[]))
        .status(version(Tool::Hub, "Hub:"))
        .control(
            row()
                .gap(8.0)
                .items_center()
                .children((work == Some(Work::Hub)).then(|| waits(app)))
                .child(toggle.switch(app)),
        );

    let agent = scoped.shown(app, |settings| settings.enable_agent_device_access);
    let any_hub = scoped.read(app, |settings| settings.enable_device_support).contains(&true);
    let not_ready = !scoped.in_project() && (state.is_none() || !any_hub || busy);
    let change = scoped.clone();
    let toggle =
        Toggle::new("agent-device-switch", t(app, "Agent device access", &[]), agent.value)
            .mixed(agent.mixed)
            .hide_label()
            .disabled(not_ready || work.is_some())
            .on_change(move |app, on, tx| {
                if change.in_project() {
                    change.set(app, tx, field!(enable_agent_device_access), on);
                } else {
                    configure(app, tx, Work::Agent, &json!({"agentAccessEnabled": on}));
                }
            });
    let title = t(app, "Agents can use devices", &[]);
    let access = field!(enable_agent_device_access);
    let agent_row = scoped
        .row(app, "agent-device-access", &title, "enableAgentDeviceAccess", access)
        .description(t(app, "New agent sessions can open and drive these devices.", &[]))
        .status(version(Tool::Agent, "agent-device:"))
        .control(
            row()
                .gap(8.0)
                .items_center()
                .children((work == Some(Work::Agent)).then(|| waits(app)))
                .child(toggle.switch(app)),
        );
    let mut section = SettingsSection::new(t(app, "Devices", &[]))
        .row(hub_row.build(app))
        .row(agent_row.build(app));
    if let Some(local) = first.as_ref().zip(state).and_then(|(id, state)| local(app, id, state)) {
        section = section.row(local);
    }
    section.build(app).key("devices")
}

/// Cisco's licence asks for this switch, its credit beside it, and its text.
fn video(app: &App) -> El {
    const TERMS: &str = "openh264-license";
    let license = text_button(app, "openh264-license-open", t(app, "License", &[]), |app, tx| {
        t3_ui::toggle(app, tx, TERMS);
    });
    let license = Popover::new(TERMS).label("OpenH264").width(440.0).build(app, license, || {
        let terms = text(codec::LICENSE).font(font::SMALL).color(app.colors.text_muted).wrap();
        col()
            .key("openh264-license-text")
            .w_full()
            .h(360.0)
            .scroll(ScrollSpec::default())
            .child(terms.selectable(true))
    });
    let title = "Play H.264 video";
    let toggle = Toggle::new("openh264-switch", t(app, title, &[]), codec::is_enabled(app))
        .hide_label()
        .on_change(|app, on, _| codec::set_enabled(app, on));
    let row = SettingsRow::new("openh264", t(app, title, &[]))
        .description(codec::CREDIT)
        .locked(super::scoped::device_locked(app))
        .status(license)
        .control(toggle.switch(app));
    SettingsSection::new(t(app, "Video", &[])).row(row.build(app)).build(app).key("device-video")
}

/// Changes the servers in view. Only the server knows when its hub runs, so its answer decides.
fn configure(app: &mut App, tx: &mut Tx, work: Work, input: &Value) {
    let scoped = Scoped::new(app);
    let offline = offline(app).into_iter().map(|(_, name)| name).collect();
    let environments = scoped.environments();
    let state = devices_mut(app);
    state.work = Some(work);
    state.batch = Some(Batch { waiting: environments.len(), failed: offline });
    tx.animated();
    for environment in environments {
        let name = scope::environment_label(app, &environment);
        app.call(&environment, "device.configure", input.clone(), move |app, tx, result| {
            let Some(failed) = answered(app, result.is_err().then_some(name)) else { return };
            devices_mut(app).work = None;
            if !failed.is_empty() {
                let list = failed.join(", ");
                let title = t(app, "Device settings not saved on all environments", &[]);
                let about =
                    t(app, "Could not update {environments}.", &[("environments", list.into())]);
                toast(app, tx, Toast::error(title).description(about));
            }
            tx.animated();
        });
    }
}

/// Counts one answer of the change on its way, and gives the failures with the last.
fn answered(app: &mut App, failed: Option<String>) -> Option<Vec<String>> {
    let state = devices_mut(app);
    let batch = state.batch.as_mut()?;
    batch.waiting = batch.waiting.saturating_sub(1);
    batch.failed.extend(failed);
    if batch.waiting > 0 { None } else { state.batch.take().map(|batch| batch.failed) }
}

/// Chosen servers that are not connected, with their names.
fn offline(app: &App) -> Vec<(EnvironmentId, String)> {
    let mut found: Vec<(EnvironmentId, String)> = Vec::new();
    for target in &scope::scope(app).targets {
        let id = &target.environment;
        if !scope::is_ready(app, id) && !found.iter().any(|(other, _)| other == id) {
            found.push((id.clone(), scope::environment_label(app, id)));
        }
    }
    found
}

/// Asks a server for its list again; the answer also arrives in its state.
fn list(
    app: &mut App,
    environment: &EnvironmentId,
    input: Value,
    done: impl FnOnce(&mut App, Option<String>) + Send + 'static,
) {
    app.call(environment, "device.list", input, move |app, tx, result| {
        let error = result.err().map(|error| words::why(app, &error));
        done(app, error);
        tx.animated();
    });
}

fn retry(app: &mut App, environment: &EnvironmentId, host: String) {
    let asked = (environment.clone(), host);
    let input = json!({"retryHostId": asked.1});
    devices_mut(app).retrying.insert(asked.clone());
    list(app, environment, input, move |app, _| {
        devices_mut(app).retrying.remove(&asked);
    });
}

fn tool_version(
    app: &App,
    environment: Option<&EnvironmentId>,
    state: Option<&State>,
    tool: Tool,
) -> El {
    let tools = state.and_then(State::local).and_then(|host| host.tools.as_ref());
    let version = tools.map(|tools| match tool {
        Tool::Hub => &tools.hub,
        Tool::Agent => &tools.agent,
    });
    let shown = match version.map(Version::shown) {
        Some(Some(version)) => format!("v{version}"),
        Some(None) => t(app, "Not installed", &[]),
        None => t(app, "Version unknown", &[]),
    };
    let (key, title) = match tool {
        Tool::Hub => ("device-hub-version", "Device hub"),
        Tool::Agent => ("agent-device-version", "Agent device"),
    };
    let title = t(app, title, &[]);
    let trigger = text_button(app, format!("{key}-open"), shown, move |app, tx| {
        t3_ui::toggle(app, tx, key);
    });
    let environment = environment.cloned();
    Popover::new(key).label(title.clone()).width(288.0).build(app, trigger, || {
        let c = &app.colors;
        let mut card = col().w_full().gap(10.0);
        card = card.child(text(title).font(font::BODY_MEDIUM).color(c.text));
        let small = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
        card = card.children(match version {
            Some(version) => {
                let none = || t_in(app, "no versions", "None", &[]);
                let installed = version.installed_versions.join(", ");
                let running = version.running_version.clone();
                let facts = [
                    (
                        t_in(app, "running tool version", "Running", &[]),
                        running.unwrap_or_else(|| t(app, "Not running", &[])),
                    ),
                    (
                        t_in(app, "required tool version", "Required", &[]),
                        version.required_version.clone(),
                    ),
                    (
                        t_in(app, "installed tool versions", "Installed", &[]),
                        if installed.is_empty() { none() } else { installed },
                    ),
                ];
                let fact = |(name, value): (String, String)| {
                    let value = text(value).font(font::SMALL).color(c.text).selectable(true);
                    row().w_full().gap(12.0).child(small(name).grow(1.0)).child(value)
                };
                facts.into_iter().map(fact).collect::<Vec<_>>()
            }
            None => vec![small(t(app, "Versions have not been checked.", &[]))],
        });
        card = card.child(separator(app));
        card =
            card.child(small(t(app, "Tools update automatically on this host when needed.", &[])));
        let Some((state, environment)) = state.zip(environment) else { return card };
        card.children(version_actions(app, &environment, state, version, tool))
    })
}

fn version_actions(
    app: &App,
    environment: &EnvironmentId,
    state: &State,
    version: Option<&Version>,
    tool: Tool,
) -> Vec<El> {
    let work = devices(app).work;
    let off = work.is_some() || state.is_busy();
    let update =
        (state.supports_tool_update && version.is_some_and(Version::is_outdated)).then(|| {
            let running = work == Some(Work::Update(tool));
            let words =
                if running { t(app, "Updating…", &[]) } else { t_in(app, "verb", "Update", &[]) };
            let to = environment.clone();
            Button::new(words)
                .key("device-tool-update")
                .primary()
                .size(ButtonSize::Sm)
                .disabled(off)
                .on_press(move |app, _| {
                    let state = devices_mut(app);
                    state.work = Some(Work::Update(tool));
                    state.update_error = None;
                    let name = if tool == Tool::Hub { "hub" } else { "agent" };
                    list(app, &to, json!({"updateTool": name}), move |app, error| {
                        let state = devices_mut(app);
                        state.work = None;
                        state.update_error = error.map(|error| (tool, error));
                    });
                })
                .build(app)
        });
    let check = state.supports_tool_inspection.then(|| {
        let running = work == Some(Work::Check);
        let words = if running { "Checking…" } else { "Check versions" };
        let to = environment.clone();
        Button::new(t(app, words, &[]))
            .key("device-tool-check")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .disabled(off)
            .on_press(move |app, _| {
                devices_mut(app).work = Some(Work::Check);
                list(app, &to, json!({"inspectOnly": true}), |app, _| {
                    devices_mut(app).work = None;
                });
            })
            .build(app)
    });
    let mut parts = Vec::new();
    if update.is_some() || check.is_some() {
        parts.push(row().gap(8.0).children(update).children(check));
    }
    let failed = devices(app).update_error.as_ref().filter(|(of, _)| *of == tool);
    parts.extend(failed.map(|(_, error)| {
        text(error.clone()).font(font::SMALL).color(app.colors.error).wrap().role("alert")
    }));
    parts
}

/// How the shown server's own simulators are doing while they start, or why they did not.
fn local(app: &App, environment: &EnvironmentId, state: &State) -> Option<El> {
    let c = &app.colors;
    if state.host_status == Status::Disabled {
        return None;
    }
    let host = state.local()?;
    let now = state.host_statuses.get(&host.id)?;
    let words = match now.status {
        Status::Failed => "Device support could not start.",
        Status::Installing => "Installing device tools…",
        Status::Starting => "Starting device tools…",
        _ => return None,
    };
    let failed = now.status == Status::Failed;
    let words = now.detail.clone().unwrap_or_else(|| t(app, words, &[]));
    let advice = failed.then(|| {
        let words = "Check the host connection and network access, then retry. Your device settings are saved.";
        text(t(app, words, &[])).font(font::SMALL).color(c.text_muted).wrap()
    });
    let ink = if failed { c.error } else { c.text_muted };
    let said = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(host.label.clone()).font(font::BODY_MEDIUM).color(c.text))
        .child(text(words).font(font::SMALL).color(ink).wrap())
        .children(advice);
    let again = (failed && state.supports_host_retry).then(|| {
        let asked = (environment.clone(), host.id.clone());
        let running = devices(app).retrying.contains(&asked);
        let words = if running { "Retrying…" } else { "Retry" };
        Button::new(t(app, words, &[]))
            .key("device-local-retry")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .disabled(running)
            .on_press(move |app, _| retry(app, &asked.0, asked.1.clone()))
            .build(app)
    });
    let role = if failed { "alert" } else { "status" };
    Some(
        row()
            .w_full()
            .px(16.0)
            .py(12.0)
            .gap(16.0)
            .items_center()
            .role(role)
            .child(said)
            .children(again),
    )
}

/// A line of a form that explains why it cannot be saved.
fn wrong(app: &App, words: String) -> El {
    text(words).font(font::SMALL).color(app.colors.error).wrap().role("alert")
}

fn note(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::SMALL).color(app.colors.text_muted).wrap()
}

/// Several fields side by side, wrapping when there is no room.
fn beside(fields: impl IntoIterator<Item = El>) -> El {
    let each = |field: El| col().min_w(112.0).w(0.0).grow(1.0).child(field);
    row().w_full().gap(12.0).items_start().flex_wrap().children(fields.into_iter().map(each))
}
