//! Every client once, however many environments let it in, in the order the list shows them.

use t3_prefs::Translator;
use t3_prefs::server::EnvironmentIcon;

use super::live::{Env, Read};
use super::model::{Client, ConnectDevice, DeviceType, PairingLink, Session};

/// In list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Waits for approval.
    Request,
    /// This app.
    Me,
    /// One device key.
    Device,
    /// Sessions without a key that look alike, and may still be different devices.
    Sessions,
    /// A pairing link nobody has used yet.
    Link,
}

/// What one environment says about a client.
#[derive(Clone, Debug)]
pub struct Place<'a> {
    pub env: &'a Env<'a>,
    /// The one connected last comes first.
    pub sessions: Vec<&'a Session>,
    /// A T3 Connect approval, which lets a device in even while it has no session.
    pub approved: Option<&'a ConnectDevice>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// No access there.
    Absent,
    Unknown,
    Waiting,
    /// Has access and has never connected.
    Allowed,
    Now,
    /// When it was last there, or how long a link still works.
    Time(String),
}

#[derive(Clone, Debug)]
pub struct Row<'a> {
    pub key: String,
    pub kind: Kind,
    pub name: String,
    pub detail: Option<String>,
    pub device: DeviceType,
    /// Set for a row that is another machine linked to these.
    pub machine: Option<EnvironmentIcon>,
    pub proof_key: Option<&'a str>,
    pub places: Vec<Place<'a>>,
    pub link: Option<&'a PairingLink>,
    /// One per column, in the order of [`columns`].
    pub states: Vec<State>,
}

/// The environments that get a column: reachable, and willing to say who has access.
pub fn columns<'a>(envs: &'a [Env<'a>]) -> Vec<&'a Env<'a>> {
    envs.iter().filter(|env| env.online && env.read != Read::Denied).collect()
}

pub fn build<'a>(tr: &Translator, envs: &'a [Env<'a>], now: i64) -> Vec<Row<'a>> {
    let columns = columns(envs);
    let states = |state: &dyn Fn(&Env) -> State| -> Vec<State> {
        let known =
            |env: &&Env<'a>| if env.read == Read::Ready { state(env) } else { State::Unknown };
        columns.iter().map(known).collect()
    };
    let mut rows = Vec::new();
    let mut groups: Vec<(String, Kind, Option<&str>, Vec<Place>)> = Vec::new();
    for env in &columns {
        let Some(lists) = env.lists else { continue };
        for (kind, proof_key, place) in clients(env) {
            let key = match (kind, proof_key) {
                (Kind::Me, _) => "self".to_owned(),
                (_, Some(proof_key)) => format!("device:{proof_key}"),
                _ => format!("sessions:{:?}", look(place.sessions[0])),
            };
            match groups.iter_mut().find(|group| group.0 == key) {
                Some(group) => group.3.push(place),
                None => groups.push((key, kind, proof_key, vec![place])),
            }
        }
        let place = || vec![Place { env, sessions: Vec::new(), approved: None }];
        for link in lists.requests(now) {
            let client = link.connect_device_request.as_ref().and_then(|ask| ask.client.as_ref());
            rows.push(Row {
                key: format!("request:{}:{}", env.id, link.id),
                kind: Kind::Request,
                name: device_name(tr, client),
                detail: Some(tr.t("Wants access", &[])),
                device: client.map(|client| client.device_type).unwrap_or_default(),
                machine: None,
                proof_key: None,
                places: place(),
                link: Some(link),
                states: states(&|column| {
                    if column.id == env.id { State::Waiting } else { State::Absent }
                }),
            });
        }
        for link in lists.open_links(now) {
            rows.push(Row {
                key: link_key(&env.id, &link.id),
                kind: Kind::Link,
                name: link.label.clone().unwrap_or_else(|| tr.t("Pairing link", &[])),
                detail: Some(tr.t("Pairing link open", &[])),
                device: DeviceType::Unknown,
                machine: None,
                proof_key: None,
                places: place(),
                link: Some(link),
                states: states(&|column| {
                    if column.id != env.id {
                        return State::Absent;
                    }
                    State::Time(link_left(tr, link.expires_at - now))
                }),
            });
        }
    }
    rows.extend(groups.into_iter().map(|(key, kind, proof_key, places)| {
        let best = places.iter().max_by_key(|place| recency(place)).unwrap_or(&places[0]);
        let client = best.sessions.first().map(|session| &session.client);
        let client = client.or(best.approved.and_then(|device| device.client.as_ref()));
        let linked = places[0].sessions.first().and_then(|session| linked_machine(session));
        let linked = linked.filter(|_| kind == Kind::Sessions);
        let machine = linked.map(|name| {
            let known = envs.iter().find(|env| env.label == name);
            known.map_or(EnvironmentIcon::Server, |env| env.machine)
        });
        Row {
            name: linked.map_or_else(|| reported_name(tr, &places), str::to_owned),
            detail: detail(tr, kind, linked.is_some(), &places),
            device: client.map(|client| client.device_type).unwrap_or_default(),
            machine,
            proof_key,
            link: None,
            states: states(&|column| {
                let here = places.iter().filter(|place| place.env.id == column.id);
                here.max_by_key(|place| recency(place))
                    .map_or(State::Absent, |place| place_state(tr, place, now))
            }),
            key,
            kind,
            places,
        }
    }));
    rows.sort_by_cached_key(|row| (row.kind, row.name.to_lowercase(), row.key.clone()));
    rows
}

pub fn link_key(environment: &str, link: &str) -> String {
    format!("link:{environment}:{link}")
}

/// An environment's clients. Sessions are one client only when they share a device key. This app
/// signs in without one, so its own session is the only thing known to be itself.
fn clients<'a>(env: &'a Env<'a>) -> Vec<(Kind, Option<&'a str>, Place<'a>)> {
    let Some(lists) = env.lists else { return Vec::new() };
    let mut clients = Vec::new();
    let mut keys: Vec<&str> = Vec::new();
    for session in &lists.client_sessions {
        let kind = if session.current { Kind::Me } else { Kind::Sessions };
        match session.proof_key_thumbprint.as_deref() {
            Some(key) if !session.current => {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            _ => clients.push((kind, None, Place { env, sessions: vec![session], approved: None })),
        }
    }
    let approvals = lists.connect_devices.as_deref().unwrap_or_default();
    for device in approvals {
        if !keys.contains(&device.proof_key_thumbprint.as_str()) {
            keys.push(&device.proof_key_thumbprint);
        }
    }
    clients.extend(keys.into_iter().map(|key| {
        let of_key = |session: &&Session| {
            !session.current && session.proof_key_thumbprint.as_deref() == Some(key)
        };
        let mut sessions: Vec<_> = lists.client_sessions.iter().filter(of_key).collect();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.recency()));
        let approved = approvals.iter().find(|device| device.proof_key_thumbprint == key);
        (Kind::Device, Some(key), Place { env, sessions, approved })
    }));
    clients
}

fn recency(place: &Place) -> i64 {
    place.sessions.first().map_or(i64::MIN, |session| session.recency())
}

pub fn place_state(tr: &Translator, place: &Place, now: i64) -> State {
    if place.sessions.iter().any(|session| session.is_live()) {
        return State::Now;
    }
    match place.sessions.first().and_then(|session| session.last_connected_at) {
        Some(at) => State::Time(tr.ago(at, now)),
        None => State::Allowed,
    }
}

pub fn place_name(tr: &Translator, place: &Place) -> String {
    match place.sessions.first() {
        Some(session) => session.name(),
        None => device_name(tr, place.approved.and_then(|device| device.client.as_ref())),
    }
}

/// What a T3 Connect device calls itself.
pub fn device_name(tr: &Translator, client: Option<&Client>) -> String {
    let name = client.and_then(|client| {
        client.label.as_ref().or(client.os.as_ref()).or(client.browser.as_ref()).cloned()
    });
    name.unwrap_or_else(|| tr.t("Unknown device", &[]))
}

/// The machine a session says it is, for one signed in with the machine-to-machine flow. Only for
/// display: outside agents use the same flow, and any of them can take such a name.
pub fn linked_machine(session: &Session) -> Option<&str> {
    let label = session.client.label.as_deref()?;
    let name = label.strip_prefix("T3 Code · ")?.trim();
    (session.subject == "mcp-client" && !name.is_empty()).then_some(name)
}

/// Sessions that agree on all of this look like the same client.
fn look(session: &Session) -> impl std::fmt::Debug + use<'_> {
    let Client { device_type, os, browser, .. } = &session.client;
    (linked_machine(session).is_some(), session.name(), device_type, os, browser)
}

fn detail(tr: &Translator, kind: Kind, linked: bool, places: &[Place]) -> Option<String> {
    if kind == Kind::Me {
        return Some(tr.t("This device", &[]));
    }
    let mut marks = Vec::new();
    if linked {
        marks.push(tr.t("Linked machine", &[]));
    } else if kind == Kind::Sessions && places.len() > 1 {
        marks.push(session_count(tr, places.len()));
    }
    let mut sessions = places.iter().flat_map(|place| &place.sessions).peekable();
    let operates = |session: &&Session| {
        let scopes = session.scopes();
        scopes.iter().any(|scope| scope == "terminal:operate" || scope == "orchestration:operate")
    };
    if sessions.peek().is_some() && !sessions.any(operates) {
        marks.push(tr.t_in("a client with few permissions", "Limited", &[]));
    }
    (!marks.is_empty()).then(|| marks.join(" · "))
}

pub fn session_count(tr: &Translator, count: usize) -> String {
    let words = "{count, plural, one {{count} session} other {{count} sessions}}";
    tr.t(words, &[("count", count.into())])
}

/// The name most environments report, and among equals the one from the latest connection.
fn reported_name(tr: &Translator, places: &[Place]) -> String {
    let mut names: Vec<(String, usize, i64)> = Vec::new();
    for place in places {
        let (name, last) = (place_name(tr, place), recency(place));
        match names.iter_mut().find(|known| known.0 == name) {
            Some(known) => {
                known.1 += 1;
                known.2 = known.2.max(last);
            }
            None => names.push((name, 1, last)),
        }
    }
    let best = names.into_iter().max_by_key(|(_, count, last)| (*count, *last));
    best.map(|(name, ..)| name).unwrap_or_default()
}

/// How long a link still works, in whole minutes, hours or days.
pub fn link_left(tr: &Translator, left: i64) -> String {
    const CONTEXT: &str = "a pairing link's remaining time, short";
    let minutes = left / 60_000;
    match minutes {
        ..1 => tr.t_in(CONTEXT, "<1m left", &[]),
        1..60 => tr.t_in(CONTEXT, "{count}m left", &[("count", minutes.into())]),
        60..2880 => tr.t_in(CONTEXT, "{count}h left", &[("count", (minutes / 60).into())]),
        _ => tr.t_in(CONTEXT, "{count}d left", &[("count", (minutes / 1440).into())]),
    }
}

/// Names of environments in a sentence.
pub fn labels<'a>(envs: impl IntoIterator<Item = &'a Env<'a>>) -> String {
    envs.into_iter().map(|env| env.label).collect::<Vec<_>>().join(", ")
}

/// What the list has to explain: where it cannot look, and what an empty one means.
pub fn notes(tr: &Translator, envs: &[Env], empty: bool) -> Vec<String> {
    let some = |envs: Vec<&Env>, words: &str| {
        (!envs.is_empty()).then(|| {
            let names = envs.iter().map(|env| env.label).collect::<Vec<_>>().join(", ");
            tr.t(words, &[("environments", names.into())])
        })
    };
    let hidden = envs.iter().filter(|env| env.online && env.read == Read::Denied).collect();
    let hidden = some(hidden, "Can't see clients on {environments}.");
    let offline = envs.iter().filter(|env| !env.online).collect();
    let no_links =
        envs.iter().filter(|env| env.online && env.can_write && !env.can_create_link).collect();
    let columns = columns(envs);
    let lead = if !empty {
        None
    } else if columns.iter().any(|env| env.read == Read::Pending) {
        Some(tr.t("Checking…", &[]))
    } else if !envs.iter().any(|env| env.online) {
        Some(tr.t("No connected environments.", &[]))
    } else if hidden.is_none() && columns.iter().all(|env| env.read == Read::Ready) {
        Some(tr.t("No authorized clients.", &[]))
    } else {
        None
    };
    [
        lead,
        hidden,
        some(offline, "Not shown while offline: {environments}"),
        some(no_links, "Pairing links are off by policy on {environments}."),
    ]
    .into_iter()
    .flatten()
    .collect()
}
