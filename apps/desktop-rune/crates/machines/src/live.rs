//! Follows every connected server's machines while the page shows, and keeps the verdict on each.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_cloud::Signer;
use t3_core::intent::{Connected, Disconnected};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription};
use t3_prefs::{now_ms, server};
use t3_store::{ShellChanged, Store};
use t3_ui::after;

use crate::add::AddForm;
use crate::details::{self, Details};
use crate::health::{Health, Level, judge};
use crate::model::*;
use crate::state::*;

/// A dropped connection is often back within seconds, so until then the last readings stay.
const RECONNECT_GRACE: i64 = 20_000;
/// The setting of a server that follows machines. T3 Code's own does not.
pub const HOSTS: &str = "machineHosts";
const SAMPLE_EVERY: Duration = Duration::from_secs(15);
const LOOK_AGAIN: Duration = Duration::from_secs(3);

/// A machine in the list.
pub struct Machine {
    pub entry: Entry,
    /// What it looks like: `laptop`, `mac-mini`, `server`.
    pub icon: String,
    pub health: Health,
    /// When its readings last arrived, on this computer's clock.
    seen_at: i64,
}

#[derive(Clone, Default)]
pub struct Groups {
    pub attention: Vec<Arc<Machine>>,
    pub healthy: Vec<Arc<Machine>>,
    /// Offline, connecting, or without live numbers.
    pub silent: Vec<Arc<Machine>>,
}

impl Groups {
    pub fn iter(&self) -> impl Iterator<Item = &Arc<Machine>> {
        self.attention.iter().chain(&self.healthy).chain(&self.silent)
    }
}

#[derive(Default)]
pub struct Machines {
    servers: BTreeMap<EnvironmentId, Server>,
    /// The last verdicts stay while the page is closed, so it opens with them.
    pub groups: Groups,
    /// The column each card of the page stands in.
    pub placed: RefCell<HashMap<String, usize>>,
    pub details: Option<Details>,
    pub adding: AddForm,
    /// Keys of the machines being removed. The server first tries to clean up on the machine
    /// itself, which takes a while when that does not answer.
    pub removing: HashSet<String>,
    showing: bool,
    /// Nobody can see the window, so the servers are not followed.
    hidden: bool,
    recheck_at: Option<i64>,
    rounds: u64,
}

#[derive(Default)]
struct Server {
    label: String,
    connected: bool,
    subscriptions: Vec<Subscription>,
    /// Counts the times it was followed, to tell late events apart.
    following: u64,
    /// It sent its machines since it was followed. Until then these are the last known ones.
    answered: bool,
    answered_at: Option<i64>,
    machines: Option<Cards>,
    linked: Vec<Linked>,
    /// Links as this following has them, with nothing from before.
    incoming_links: Vec<Linked>,
    host: Host,
    grants: Grants,
}

/// The server's own reading of its machine, asked for only where no agent reports.
#[derive(Default)]
struct Host {
    /// Tells a round of asking from the ones before it.
    round: Option<u64>,
    settled: bool,
    sample: Option<HostSample>,
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Grants {
    /// May add and remove machines.
    pub change_settings: bool,
    /// May act on machines.
    pub operate: bool,
}

impl Machines {
    pub fn machine(&self, key: &str) -> Option<&Arc<Machine>> {
        self.groups.iter().find(|machine| machine.entry.key == key)
    }

    pub fn grants(&self, environment: &str) -> Grants {
        self.servers.get(environment).map(|server| server.grants).unwrap_or_default()
    }

    pub(crate) fn linked_from(&self, environment: &str) -> impl Iterator<Item = &str> {
        self.servers.values().filter_map(move |server| {
            let linked = server.linked.iter().any(|link| &*link.environment == environment);
            (server.connected && linked).then_some(server.label.as_str())
        })
    }

    pub(crate) fn linked_to(&self, environment: &str) -> impl Iterator<Item = &str> {
        self.servers
            .get(environment)
            .filter(|it| it.connected)
            .into_iter()
            .flat_map(|it| &it.linked)
            .map(|link| link.label.as_str())
    }

    pub fn is_connected(&self, environment: &str) -> bool {
        self.servers.get(environment).is_some_and(|server| server.connected)
    }
}

pub fn register(app: &mut App) {
    app.insert(Machines::default());
    app.on::<Connected>(|app, tx, Connected(environment)| {
        meet(app, environment);
        follow(app, environment);
        refresh(app, tx);
    });
    app.on::<Disconnected>(|app, tx, Disconnected(environment)| {
        if let Some(server) = app.get_mut::<Machines>().servers.get_mut(environment) {
            server.connected = false;
            unfollow(server);
        }
        refresh(app, tx);
    });
    app.on::<server::ServerConfigChanged>(|app, tx, _| refresh(app, tx));
    app.on::<server::ServerSettingsChanged>(|app, tx, changed| {
        let followed = app.get::<Machines>().servers.get(&changed.environment);
        if followed.is_some_and(|it| it.connected && it.subscriptions.is_empty()) {
            follow(app, &changed.environment);
        }
        refresh(app, tx);
    });
    app.on::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        let gone = app.get::<Store>().shell(environment).is_none();
        if gone && app.get::<Machines>().servers.contains_key(environment) {
            refresh(app, tx);
        }
    });
}

/// The page is on screen: follow every server.
pub fn start(app: &mut App, tx: &mut Tx) {
    app.get_mut::<Machines>().showing = true;
    app.get_mut::<Machines>().hidden = false;
    for environment in app.environments.keys().cloned().collect::<Vec<_>>() {
        if !app.get::<Machines>().is_connected(&environment) {
            meet(app, &environment);
        }
        follow(app, &environment);
    }
    refresh(app, tx);
}

/// The page is gone. Servers stop reaching machines that nobody follows.
pub fn stop(app: &mut App) {
    let machines = app.get_mut::<Machines>();
    machines.showing = false;
    machines.servers.values_mut().for_each(unfollow);
}

/// Stops following while the window is covered or minimised, and looks now and then whether it is
/// back, which no event tells.
fn pause(app: &mut App) {
    let machines = app.get_mut::<Machines>();
    if std::mem::replace(&mut machines.hidden, true) {
        return;
    }
    machines.servers.values_mut().for_each(unfollow);
    wait_for_window(app);
}

fn wait_for_window(app: &App) {
    after(app, LOOK_AGAIN, |app, tx| {
        let machines = app.get::<Machines>();
        if !machines.showing || !machines.hidden {
            return;
        }
        if tx.window_visible() { start(app, tx) } else { wait_for_window(app) }
    });
}

fn meet(app: &mut App, environment: &EnvironmentId) {
    let Some(known) = app.environments.get(environment) else { return };
    let (label, base) = (known.label.clone(), known.http_base.clone());
    let signer = t3_cloud::signer(app, environment);
    let server = app.get_mut::<Machines>().servers.entry(environment.clone()).or_default();
    server.label = label;
    server.connected = true;
    server.grants = Grants::default();
    let (Some(signer), Some(handle)) = (signer, app.handle.clone()) else { return };
    let environment = environment.clone();
    std::thread::spawn(move || {
        let Ok(grants) = read_grants(&base, &signer) else { return };
        handle.update(move |app: &mut App, _: &mut Tx| {
            if let Some(server) = app.get_mut::<Machines>().servers.get_mut(&environment) {
                server.grants = grants;
            }
        });
    });
}

fn read_grants(base: &str, signer: &Signer) -> Result<Grants, ureq::Error> {
    let ask = ureq::get(format!("{}/api/auth/session", base.trim_end_matches('/')));
    let session: Value = signer.sign(ask).call()?.body_mut().read_json()?;
    Ok(Grants {
        change_settings: grants(&session, "settings:write", Some("orchestration:operate")),
        operate: grants(&session, "orchestration:operate", None),
    })
}

/// `parent` is the wider permission that covered this one on servers that did not have it yet.
pub(crate) fn grants(session: &Value, scope: &str, parent: Option<&str>) -> bool {
    let has = |list: &Value, scope: &str| {
        list.as_array().is_some_and(|list| list.iter().any(|it| it == scope))
    };
    if session["authenticated"] != true {
        return false;
    }
    if session["permissions"].is_array() {
        return has(&session["permissions"], scope);
    }
    let is_current = session["auth"]["serverUpdateScope"].is_string();
    has(&session["scopes"], scope)
        || (!is_current && parent.is_some_and(|parent| has(&session["scopes"], parent)))
}

fn unfollow(server: &mut Server) {
    server.subscriptions.clear();
    server.following += 1;
    server.answered = false;
    server.incoming_links.clear();
    server.host = Host::default();
}

fn follow(app: &mut App, environment: &EnvironmentId) {
    let machines = app.get_mut::<Machines>();
    if !machines.showing || machines.hidden {
        return;
    }
    let Some(server) = machines.servers.get_mut(environment) else { return };
    unfollow(server);
    let following = server.following;
    if !server::has_setting(app, environment, HOSTS) {
        return;
    }
    let listen = |method, hear: fn(&mut Server, StreamEvent)| {
        let id = environment.clone();
        app.subscribe(environment, method, json!({}), move |app, tx, event| {
            if !tx.window_visible() {
                return pause(app);
            }
            let server = app.get_mut::<Machines>().servers.get_mut(&id);
            if let Some(server) = server.filter(|server| server.following == following) {
                hear(server, event);
                refresh(app, tx);
            }
        })
    };
    let subscriptions = [
        listen("subscribeMachines", hear_machines),
        listen("subscribeLinkedMachines", hear_linked),
    ];
    if let Some(server) = app.get_mut::<Machines>().servers.get_mut(environment) {
        server.subscriptions = subscriptions.into_iter().flatten().collect();
    }
}

fn hear_machines(server: &mut Server, event: StreamEvent) {
    match event {
        StreamEvent::Values(values) => {
            for event in values.into_iter().filter_map(|it| MachinesEvent::deserialize(it).ok()) {
                server.answered |= matches!(event, MachinesEvent::Cards { .. });
                if server.answered {
                    apply(&mut server.machines, event);
                }
            }
        }
        StreamEvent::End(Err(RpcError::Disconnected(_)) | Ok(())) => {}
        // An older server does not have the method. It is there, but has no machines to show.
        StreamEvent::End(Err(_)) => {
            server.answered = true;
            server.machines = None;
        }
    }
}

fn hear_linked(server: &mut Server, event: StreamEvent) {
    match event {
        StreamEvent::Values(values) => {
            for event in values.into_iter().filter_map(|it| LinkedEvent::deserialize(it).ok()) {
                apply_linked(&mut server.incoming_links, event);
            }
            // A link that has not answered since the connection came back keeps what it last said.
            let last = std::mem::take(&mut server.linked);
            let linked = server.incoming_links.iter().cloned().map(|mut link| {
                if link.machines.is_none() {
                    let known = last.iter().find(|known| known.environment == link.environment);
                    link.machines = known.and_then(|known| known.machines.clone());
                }
                link
            });
            server.linked = linked.collect();
        }
        StreamEvent::End(Err(RpcError::Disconnected(_)) | Ok(())) => {}
        StreamEvent::End(Err(_)) => server.linked.clear(),
    }
}

/// Judges every machine again. Cheap: a few dozen machines at most, a few times a minute.
pub fn refresh(app: &mut App, tx: &mut Tx) {
    if !app.get::<Machines>().showing {
        return;
    }
    let now = now_ms();
    let store = app.get::<Store>();
    let known = &app.get::<Machines>().servers;
    // Disconnected and gone from the store: the person removed it.
    let forgotten =
        |id: &EnvironmentId, server: &Server| !server.connected && store.shell(id).is_none();
    let forgotten: Vec<EnvironmentId> =
        known.iter().filter(|(id, it)| forgotten(id, it)).map(|(id, _)| id.clone()).collect();
    let looks: HashMap<EnvironmentId, Look> =
        known.keys().map(|id| (id.clone(), Look::of(app, id))).collect();

    let machines = app.get_mut::<Machines>();
    machines.servers.retain(|id, _| !forgotten.contains(id));
    let Judgement { recheck_at, unmeasured } = machines.judge(now, &looks);
    for (environment, round) in machines.start_rounds(&unmeasured) {
        ask_for_sample(app, environment, round);
    }
    details::follow_machine(app, tx);
    if let Some(at) = recheck_at.filter(|at| app.get::<Machines>().recheck_at != Some(*at)) {
        app.get_mut::<Machines>().recheck_at = Some(at);
        let delay = Duration::from_millis((at - now).max(0) as u64 + 1);
        after(app, delay, move |app, tx| {
            let machines = app.get_mut::<Machines>();
            if machines.recheck_at == Some(at) {
                machines.recheck_at = None;
                refresh(app, tx);
            }
        });
    }
    tx.animated();
}

/// Asks a server for its own reading, again and again until an agent reports or nobody looks.
fn ask_for_sample(app: &App, environment: EnvironmentId, round: u64) {
    let id = environment.clone();
    app.call(&environment, "server.getHostResources", json!({}), move |app, tx, result| {
        let servers = &mut app.get_mut::<Machines>().servers;
        let host = servers.get_mut(&id).map(|server| &mut server.host);
        let Some(host) = host.filter(|host| host.round == Some(round)) else { return };
        host.settled = true;
        host.sample = result.ok().and_then(|sample| HostSample::deserialize(sample).ok());
        refresh(app, tx);
        after(app, SAMPLE_EVERY, move |app, _| {
            let server = app.get::<Machines>().servers.get(&id);
            if server.is_some_and(|server| server.host.round == Some(round)) {
                ask_for_sample(app, id, round);
            }
        });
    });
}

/// What the settings and config of a server say about its machine.
struct Look {
    icon: String,
    pressure: Option<Pressure>,
}

impl Look {
    fn of(app: &App, environment: &str) -> Self {
        let config = server::config(app, environment);
        let reported = || config?.get("environment")?["platform"]["machine"].as_str();
        let chosen = server::settings(app, environment).environment_icon.map(|icon| icon.as_str());
        let pressure =
            config.and_then(|config| Pressure::deserialize(config.get("hostPressure")?).ok());
        Self { icon: chosen.or_else(reported).unwrap_or("server").to_owned(), pressure }
    }
}

struct Judgement {
    /// When a verdict that rests on old readings has to be looked at again.
    recheck_at: Option<i64>,
    /// Servers that answer but whose own machine nothing measures.
    unmeasured: Vec<EnvironmentId>,
}

impl Machines {
    fn start_rounds(&mut self, unmeasured: &[EnvironmentId]) -> Vec<(EnvironmentId, u64)> {
        let mut started = Vec::new();
        for (id, server) in &mut self.servers {
            if !unmeasured.contains(id) {
                server.host = Host::default();
            } else if server.host.round.is_none() {
                self.rounds += 1;
                server.host.round = Some(self.rounds);
                started.push((id.clone(), self.rounds));
            }
        }
        started
    }

    fn judge(&mut self, now: i64, looks: &HashMap<EnvironmentId, Look>) -> Judgement {
        let mut recheck_at: Option<i64> = None;
        let mut is_recent = |at: i64| {
            let until = at + RECONNECT_GRACE;
            if now >= until {
                return false;
            }
            recheck_at = Some(recheck_at.map_or(until, |at| at.min(until)));
            true
        };

        let mut sources = Vec::new();
        for (environment, server) in &mut self.servers {
            if server.answered {
                server.answered_at = Some(now);
            }
            let recent = !server.answered && server.answered_at.is_some_and(&mut is_recent);
            sources.push(Source {
                environment: environment.clone(),
                label: server.label.clone(),
                connected: server.connected || recent,
                stale: !server.answered && !recent && server.answered_at.is_some(),
                machines: server.machines.clone(),
                linked: server.linked.clone(),
            });
        }
        // Connected ones first: they report their own machines and relay the rest.
        sources.sort_by_cached_key(|source| (!source.connected, source.label.to_lowercase()));

        let mut unmeasured = Vec::new();
        let mut machines = Vec::new();
        for mut entry in merge(&sources) {
            let held = self.groups.iter().find(|machine| machine.entry.key == entry.key);
            let own = entry.is_own().then(|| entry.environment.clone());
            let look = own.as_ref().and_then(|id| looks.get(id));
            let pressure = look.and_then(|look| look.pressure);
            let silent = entry.reachable && entry.snapshot().is_none();
            let host = own
                .as_ref()
                .filter(|_| silent)
                .and_then(|id| self.servers.get(id))
                .filter(|server| server.answered)
                .map(|server| &server.host);
            if let Some(sample) = host.and_then(|host| host.sample.clone()) {
                let last = held.map(|held| held.entry.history.clone()).unwrap_or_default();
                let is_new = last.last().is_none_or(|last| last.sampled_at < sample.sampled_at);
                entry.history = if is_new { with_point(&last, sample.point()) } else { last };
                entry.card = Some(Arc::new(sample.into_card(&entry.label, pressure)));
            } else if silent {
                // A server that just restarted reports its machines before it reaches them again.
                let settling = (own.is_some() && host.is_none_or(|host| !host.settled))
                    || entry.card.as_ref().is_some_and(|card| match card.status {
                        CardStatus::Online => true,
                        CardStatus::Connecting => card.error.is_none(),
                        _ => false,
                    });
                let held = held.filter(|held| settling && held.entry.snapshot().is_some());
                if let Some(held) = held.filter(|held| is_recent(held.seen_at)) {
                    entry.card = held.entry.card.clone();
                    entry.history = held.entry.history.clone();
                }
            }
            if host.is_some() {
                unmeasured.extend(own);
            }
            let health = judge(&entry, held.map(|held| &held.health), pressure);
            let sampled_at = |entry: &Entry| entry.snapshot().map(|it| it.sampled_at);
            let seen_at = held
                .filter(|held| sampled_at(&held.entry) == sampled_at(&entry))
                .map_or(now, |held| held.seen_at);
            let icon = look.map_or_else(|| "server".to_owned(), |look| look.icon.clone());
            machines.push(Arc::new(Machine { entry, icon, health, seen_at }));
        }
        self.groups = group(machines, &self.groups.attention);
        Judgement { recheck_at, unmeasured }
    }
}

/// Red before yellow, then by name. While the same machines need attention they keep their order,
/// so a card does not move away from under the pointer when its level changes.
fn group(mut machines: Vec<Arc<Machine>>, before: &[Arc<Machine>]) -> Groups {
    machines.sort_by_cached_key(|machine| {
        (machine.health.level != Level::Critical, machine.entry.label.to_lowercase())
    });
    let mut groups = Groups::default();
    for machine in machines {
        match machine.health.level {
            Level::Critical | Level::Warning => groups.attention.push(machine),
            Level::Good => groups.healthy.push(machine),
            _ => groups.silent.push(machine),
        }
    }
    let place = |machine: &Arc<Machine>| {
        before.iter().position(|known| known.entry.key == machine.entry.key)
    };
    if groups.attention.len() == before.len()
        && groups.attention.iter().all(|it| place(it).is_some())
    {
        groups.attention.sort_by_key(place);
    }
    groups
}

/// Shows machines as a server would send them, for the example and tests. `events` are those of
/// `subscribeMachines`, `linked` those of `subscribeLinkedMachines`.
#[doc(hidden)]
pub fn feed(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    label: &str,
    events: Vec<Value>,
    linked: Vec<Value>,
) {
    let machines = app.get_mut::<Machines>();
    machines.showing = true;
    let server = machines.servers.entry(environment.into()).or_default();
    server.label = label.into();
    server.connected = true;
    server.grants = Grants { change_settings: true, operate: true };
    hear_machines(server, StreamEvent::Values(events));
    hear_linked(server, StreamEvent::Values(linked));
    refresh(app, tx);
}
