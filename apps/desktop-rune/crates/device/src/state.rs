//! Device hosts and lists per environment, and which device each thread shows.

use std::collections::{HashMap, HashSet};

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{
    App, EnvironmentId, ThreadRef,
    intent::{Connected, Disconnected},
};
use t3_rpc::{RpcError, StreamEvent, Subscription};
use t3_ui::Toast;

use crate::live::Live;
use crate::model::{self, Device, DeviceKey, HostStatus, ServiceState, Session};

/// The setup dialog's key.
pub const SETUP: &str = "device-setup";

#[derive(Default)]
pub struct Devices {
    environments: HashMap<EnvironmentId, Environment>,
    threads: HashMap<ThreadRef, Thread>,
    /// The device on screen in each thread that shows one.
    pub live: HashMap<ThreadRef, Live>,
}

/// What setup is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupWork {
    Hub,
    Check,
    Agent,
    Complete,
}

#[derive(Default)]
pub struct Environment {
    updates: Option<Subscription>,
    pub state: ServiceState,
    pub loaded: bool,
    pub error: Option<String>,
    /// Asking for the list also starts the hub, so it happens once each time a panel appears.
    listed: bool,
    seen: HashSet<Session>,
    pub stopping: HashSet<DeviceKey>,
    pub stop_error: Option<String>,
    /// The discovery warning closed for each host. A different one shows again.
    pub dismissed: HashMap<String, String>,
    pub retrying: HashSet<String>,
    pub setup_step: usize,
    pub setup_work: Option<SetupWork>,
}

#[derive(Default)]
pub struct Thread {
    pub shown: bool,
    target: Option<DeviceKey>,
    pub opening: Option<Device>,
    pub error: Option<String>,
    /// Counts opens, so an answer to an old one changes nothing.
    operation: u64,
    pub fields: Fields,
}

/// What is typed in the tools drawer.
#[derive(Default)]
pub struct Fields {
    pub url: TextEdit,
    pub launch: TextEdit,
    pub latitude: TextEdit,
    pub longitude: TextEdit,
    pub app: TextEdit,
    pub permission: Option<&'static str>,
    pub push: TextEdit,
}

impl Environment {
    /// Devices wait until the person has looked at what they need and turned the hub on.
    pub fn needs_setup(&self) -> bool {
        self.loaded
            && (!self.state.onboarding_completed || self.state.host_status == HostStatus::Disabled)
    }
}

pub fn register(app: &mut App) {
    app.insert(Devices::default());
    app.on(|app, _, Connected(id): &Connected| {
        if is_shown(app, id) {
            follow(app, id);
        }
    });
    app.on(|app, _, Disconnected(id): &Disconnected| {
        if let Some(environment) = app.get_mut::<Devices>().environments.get_mut(id) {
            environment.updates = None;
        }
    });
}

pub fn environment<'a>(app: &'a App, id: &str) -> Option<&'a Environment> {
    app.get::<Devices>().environments.get(id)
}

pub fn environment_mut<'a>(app: &'a mut App, id: &EnvironmentId) -> &'a mut Environment {
    app.get_mut::<Devices>().environments.entry(id.clone()).or_default()
}

pub fn thread<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Thread> {
    app.get::<Devices>().threads.get(thread)
}

pub fn thread_mut<'a>(app: &'a mut App, thread: &ThreadRef) -> &'a mut Thread {
    app.get_mut::<Devices>().threads.entry(thread.clone()).or_default()
}

/// The device `thread` shows: the one picked for it, while the server keeps it open.
pub fn active<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Device> {
    let target = self::thread(app, thread)?.target.as_ref()?;
    let state = &environment(app, &thread.environment)?.state;
    let open = |session: &Session| {
        session.thread_id == *thread.thread
            && session.host_id == target.0
            && session.device_id == target.1
    };
    state.sessions.iter().any(open).then(|| state.devices.iter().find(|d| d.is(target)))?
}

/// Runs when a thread's device panel appears.
pub fn shown(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    thread_mut(app, thread).shown = true;
    let environment = environment_mut(app, &thread.environment);
    environment.listed = false;
    if environment.updates.is_none() {
        follow(app, &thread.environment);
    }
    list_once(app, &thread.environment);
    if environment_mut(app, &thread.environment).needs_setup() {
        t3_ui::open(app, tx, SETUP);
    }
}

pub fn hidden(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    thread_mut(app, thread).shown = false;
    environment_mut(app, &thread.environment).setup_step = 0;
    t3_ui::close(app, tx, SETUP);
}

fn is_shown(app: &App, id: &EnvironmentId) -> bool {
    let threads = &app.get::<Devices>().threads;
    threads.iter().any(|(thread, state)| state.shown && thread.environment == *id)
}

/// Subscribes to the environment's device state, again if it already was.
pub fn follow(app: &mut App, id: &EnvironmentId) {
    let theirs = id.clone();
    let updates =
        app.subscribe(id, "subscribeDeviceState", json!({}), move |app, tx, event| match event {
            StreamEvent::Values(values) => {
                if let Some(value) = values.into_iter().next_back() {
                    update(app, tx, &theirs, value);
                }
            }
            StreamEvent::End(Err(error)) => {
                environment_mut(app, &theirs).error = Some(model::error_text(&error));
            }
            StreamEvent::End(Ok(_)) => {}
        });
    let environment = environment_mut(app, id);
    environment.updates = updates;
    environment.error = None;
}

fn update(app: &mut App, tx: &mut Tx, id: &EnvironmentId, value: Value) {
    let environment = environment_mut(app, id);
    let set_up = !environment.needs_setup();
    match ServiceState::read(value) {
        Ok(state) => {
            environment.state = state;
            environment.loaded = true;
            environment.error = None;
        }
        Err(error) => {
            environment.error = Some(error.to_string());
            return;
        }
    }
    let sessions: HashSet<Session> = environment.state.sessions.iter().cloned().collect();
    let mut new: Vec<Session> = sessions.difference(&environment.seen).cloned().collect();
    new.sort_by(|a, b| a.opened_at.cmp(&b.opened_at));
    environment.seen = sessions;
    // A device an agent or another window opened takes the panel when nothing else has it.
    for session in new {
        let of = ThreadRef { environment: id.clone(), thread: session.thread_id.as_str().into() };
        if active(app, &of).is_none() {
            let thread = thread_mut(app, &of);
            if thread.opening.is_none() {
                thread.target = Some((session.host_id, session.device_id));
            }
        }
    }
    tx.animated();
    list_once(app, id);
    let needs_setup = environment_mut(app, id).needs_setup();
    if is_shown(app, id) && needs_setup == set_up {
        if needs_setup { t3_ui::open(app, tx, SETUP) } else { t3_ui::close(app, tx, SETUP) }
    }
}

fn list_once(app: &mut App, id: &EnvironmentId) {
    let environment = environment_mut(app, id);
    let off = environment.state.host_status == HostStatus::Disabled;
    if off {
        environment.listed = false;
    } else if environment.loaded && !std::mem::replace(&mut environment.listed, true) {
        app.call(id, "device.list", json!({}), |_, _, _| {});
    }
}

pub fn refresh(app: &mut App, id: &EnvironmentId) {
    app.call(id, "device.list", json!({}), |_, _, _| {});
}

/// Asks one host for its devices again, or to start again after it failed.
pub fn retry_host(app: &mut App, id: &EnvironmentId, host: &str, failed: bool) {
    environment_mut(app, id).retrying.insert(host.to_owned());
    let (theirs, host) = (id.clone(), host.to_owned());
    let payload = if failed { json!({ "retryHostId": host }) } else { json!({}) };
    app.call(id, "device.list", payload, move |app, tx, result| {
        environment_mut(app, &theirs).retrying.remove(&host);
        if let (true, Err(error)) = (failed, result) {
            report(app, tx, &error);
        }
    });
}

fn report(app: &mut App, tx: &mut Tx, error: &RpcError) {
    t3_ui::toast(app, tx, Toast::error(model::error_text(error)));
}

pub fn open(app: &mut App, thread: &ThreadRef, device: Device) {
    let payload = json!({
        "threadId": &*thread.thread,
        "hostId": device.host_id,
        "deviceId": device.id,
        "platform": device.platform.wire(),
    });
    let state = thread_mut(app, thread);
    state.operation += 1;
    let operation = state.operation;
    state.opening = Some(device);
    state.error = None;
    let of = thread.clone();
    app.call(&thread.environment, "device.open", payload, move |app, tx, result| {
        let state = thread_mut(app, &of);
        if state.operation != operation {
            return;
        }
        state.opening = None;
        match result {
            Ok(session) => {
                let id = |name: &str| session[name].as_str().unwrap_or_default().to_owned();
                state.target = Some((id("hostId"), id("deviceId")));
            }
            Err(error) => state.error = Some(model::error_text(&error)),
        }
        tx.animated();
    });
}

/// Back to the list. The device keeps running and stays open for the thread.
pub fn close(app: &mut App, thread: &ThreadRef) {
    thread_mut(app, thread).target = None;
}

pub fn power_off(app: &mut App, thread: &ThreadRef) {
    let state = thread_mut(app, thread);
    let Some((host, device)) = state.target.clone() else { return };
    state.operation += 1;
    let operation = state.operation;
    state.error = None;
    let payload = json!({
        "threadId": &*thread.thread, "hostId": host, "deviceId": device, "shutdown": true,
    });
    let of = thread.clone();
    app.call(&thread.environment, "device.close", payload, move |app, tx, result| {
        let state = thread_mut(app, &of);
        if state.operation == operation {
            match result {
                Ok(_) => state.target = None,
                Err(error) => state.error = Some(model::error_text(&error)),
            }
            tx.animated();
        }
    });
}

/// Shuts devices down for every thread.
pub fn stop(app: &mut App, id: &EnvironmentId, devices: Vec<Device>) {
    environment_mut(app, id).stop_error = None;
    for device in devices {
        let key = device.key();
        if !environment_mut(app, id).stopping.insert(key.clone()) {
            continue;
        }
        let payload = json!({
            "hostId": device.host_id, "deviceId": device.id, "platform": device.platform.wire(),
        });
        let theirs = id.clone();
        app.call(id, "device.shutdown", payload, move |app, tx, result| {
            let environment = environment_mut(app, &theirs);
            environment.stopping.remove(&key);
            if let Err(error) = result {
                environment.stop_error.get_or_insert(model::error_text(&error));
            }
            tx.animated();
        });
    }
}

pub fn configure(app: &mut App, id: &EnvironmentId, work: SetupWork, payload: Value) {
    environment_mut(app, id).setup_work = Some(work);
    let theirs = id.clone();
    app.call(id, "device.configure", payload, move |app, tx, result| {
        environment_mut(app, &theirs).setup_work = None;
        if let Err(error) = result {
            report(app, tx, &error);
        }
    });
}

pub fn check_support(app: &mut App, id: &EnvironmentId) {
    environment_mut(app, id).setup_work = Some(SetupWork::Check);
    let theirs = id.clone();
    app.call(id, "device.list", json!({}), move |app, _, _| {
        environment_mut(app, &theirs).setup_work = None;
    });
}
