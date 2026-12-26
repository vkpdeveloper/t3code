//! Folds the servers' machine events, and turns what several servers say into one list where
//! each machine appears once.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use t3_core::EnvironmentId;

use crate::model::*;

pub type History = Arc<[HistoryPoint]>;

pub const HOUR: i64 = 60 * 60_000;

/// One server's machines.
#[derive(Clone, Debug, Default)]
pub struct Cards {
    pub cards: Vec<Arc<Card>>,
    /// The last hour by card id, oldest first.
    pub history: HashMap<String, History>,
}

/// The server sends everything first each time it is followed, so news before that is dropped.
pub fn apply(state: &mut Option<Cards>, event: MachinesEvent) {
    if let MachinesEvent::Cards { cards, history } = event {
        *state = Some(Cards {
            cards: cards.into_iter().map(Arc::new).collect(),
            history: history.into_iter().map(|(id, points)| (id, points.into())).collect(),
        });
        return;
    }
    let Some(state) = state else { return };
    match event {
        MachinesEvent::Cards { .. } => {}
        MachinesEvent::Removed { id } => {
            state.cards.retain(|card| card.id != id);
            state.history.remove(&id);
        }
        MachinesEvent::Card { card, history } => {
            if let Some(history) = history {
                state.history.insert(card.id.clone(), history.into());
            }
            match state.cards.iter_mut().find(|known| known.id == card.id) {
                Some(known) => *known = Arc::from(card),
                None => state.cards.push(Arc::from(card)),
            }
        }
        MachinesEvent::Sample { id, snapshot, pressure, latency_ms, point } => {
            if let Some(card) = state.cards.iter_mut().find(|card| card.id == id) {
                let card = Arc::make_mut(card);
                card.snapshot = Some(*snapshot);
                card.pressure = Some(pressure);
                card.latency_ms = latency_ms;
            }
            if let Some(point) = point {
                let history = state.history.entry(id).or_default();
                *history = with_point(history, point);
            }
        }
    }
}

/// The last hour up to and with `point`.
pub fn with_point(history: &[HistoryPoint], point: HistoryPoint) -> History {
    let since = point.sampled_at - HOUR;
    let kept = history.iter().filter(|p| p.sampled_at > since && p.sampled_at < point.sampled_at);
    kept.copied().chain([point]).collect()
}

/// A server that one of ours is linked to.
#[derive(Clone, Debug)]
pub struct Linked {
    pub environment: EnvironmentId,
    pub label: String,
    /// None until it answers, and what it last said while `error` tells why it stopped.
    pub machines: Option<Cards>,
    pub error: Option<String>,
}

pub fn apply_linked(links: &mut Vec<Linked>, event: LinkedEvent) {
    let named =
        |links: &mut Vec<Linked>, id: &str| links.iter().position(|link| &*link.environment == id);
    match event {
        LinkedEvent::Links { links: names } => {
            let mut before = std::mem::take(links);
            links.extend(names.into_iter().map(|name| {
                match named(&mut before, &name.environment_id) {
                    Some(at) => before.swap_remove(at),
                    None => Linked {
                        environment: name.environment_id,
                        label: name.label,
                        machines: None,
                        error: None,
                    },
                }
            }));
        }
        LinkedEvent::Machines { environment_id, event } => {
            if let Some(at) = named(links, &environment_id) {
                apply(&mut links[at].machines, event);
                links[at].error = None;
            }
        }
        LinkedEvent::Unreachable { environment_id, message } => {
            if let Some(at) = named(links, &environment_id) {
                links[at].error = Some(message);
            }
        }
    }
}

/// A server this app connects to, with what it reports.
#[derive(Clone, Debug)]
pub struct Source {
    pub environment: EnvironmentId,
    pub label: String,
    pub connected: bool,
    /// Connected again, but the rest is still from before.
    pub stale: bool,
    pub machines: Option<Cards>,
    pub linked: Vec<Linked>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Environment,
    Ssh,
}

/// One machine.
#[derive(Clone, Debug)]
pub struct Entry {
    /// The same whichever way it is reached.
    pub key: String,
    pub kind: EntryKind,
    pub label: String,
    /// The server that reports it, which runs on it unless it is an SSH machine.
    pub environment: EnvironmentId,
    /// The connected server it is relayed through, by name.
    pub via: Option<String>,
    /// While false, the card and history are the last known ones.
    pub reachable: bool,
    /// The server that reports it, by name, while that one is not connected.
    pub lost_server: Option<String>,
    pub error: Option<String>,
    pub card: Option<Arc<Card>>,
    pub history: History,
}

impl Entry {
    /// The live reading, while the machine answers and its agent reports.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        let card = self.card.as_ref().filter(|_| self.reachable)?;
        card.snapshot.as_ref().filter(|_| card.status == CardStatus::Online)
    }

    fn is_online(&self) -> bool {
        self.reachable && self.card.as_ref().is_some_and(|card| card.status == CardStatus::Online)
    }

    /// The machine a server of ours runs on, reached without another one.
    pub fn is_own(&self) -> bool {
        self.kind == EntryKind::Environment && self.via.is_none()
    }
}

/// `Vaibhav’s-MacBook-Air.local` and the label `Vaibhav’s MacBook Air` name the same machine.
fn machine_name(name: Option<&str>) -> Option<String> {
    let host = name?.split('.').next()?.to_lowercase();
    let host: String = host.chars().filter(char::is_ascii_alphanumeric).collect();
    (!host.is_empty()).then_some(host)
}

fn hostname(entry: &Entry) -> Option<String> {
    machine_name(entry.card.as_ref()?.hostname.as_deref())
}

/// One entry per machine. They match by hostname, or by an environment's label where it has no
/// card, so one reached two ways or served by two environments shows once. Direct beats relayed,
/// and a reporting card beats none.
pub fn merge(sources: &[Source]) -> Vec<Entry> {
    let environments = environment_entries(sources);
    let named = |entry: &Entry| [machine_name(Some(&entry.label)), hostname(entry)];
    let names: HashSet<String> = environments.iter().flat_map(named).flatten().collect();

    // Direct ones come first, so the first live card for a hostname is the one to keep.
    let mut live_first: Vec<&Entry> = environments.iter().collect();
    live_first.sort_by_key(|entry| !entry.reachable);
    let mut reporting: HashMap<String, &Entry> = HashMap::new();
    for entry in live_first.into_iter().filter(|entry| entry.card.is_some()) {
        let name = hostname(entry).unwrap_or_else(|| entry.key.clone());
        reporting.entry(name).or_insert(entry);
    }
    let kept: HashSet<&str> = reporting.values().map(|entry| entry.key.as_str()).collect();
    let mut seen: HashSet<String> =
        reporting.values().flat_map(|entry| named(entry)).flatten().collect();
    let mut entries: Vec<Entry> = environments
        .iter()
        .filter(|entry| {
            if entry.card.is_some() {
                return kept.contains(entry.key.as_str());
            }
            machine_name(Some(&entry.label)).is_none_or(|name| seen.insert(name))
        })
        .cloned()
        .collect();

    let mut chosen: Vec<(String, Entry)> = Vec::new();
    for entry in ssh_entries(sources) {
        let name = hostname(&entry).unwrap_or_else(|| entry.key.clone());
        if names.contains(&name) {
            continue;
        }
        match chosen.iter_mut().find(|(known, _)| *known == name) {
            None => chosen.push((name, entry)),
            Some((_, held)) if entry.is_online() && !held.is_online() => *held = entry,
            Some(_) => {}
        }
    }
    entries.extend(chosen.into_iter().map(|(_, entry)| entry));
    entries
}

fn environment_entries(sources: &[Source]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut add = |entry: Entry, machines: Option<&Cards>| {
        if entries.iter().any(|known| known.environment == entry.environment) {
            return;
        }
        let card = machines.and_then(|it| it.cards.iter().find(|card| card.id == LOCAL)).cloned();
        let history = machines.and_then(|it| it.history.get(LOCAL)).cloned().unwrap_or_default();
        entries.push(Entry { card, history, ..entry });
    };
    let entry = |environment: &EnvironmentId, label: &str| Entry {
        key: format!("environment:{environment}"),
        kind: EntryKind::Environment,
        label: label.to_owned(),
        environment: environment.clone(),
        via: None,
        reachable: false,
        lost_server: None,
        error: None,
        card: None,
        history: History::default(),
    };
    for source in sources {
        let reachable = source.connected && !source.stale;
        let direct = Entry { reachable, ..entry(&source.environment, &source.label) };
        add(direct, source.machines.as_ref());
    }
    for source in sources {
        for link in &source.linked {
            let answers = link.machines.is_some() && link.error.is_none();
            let relayed = Entry {
                via: Some(source.label.clone()),
                reachable: source.connected && !source.stale && answers,
                lost_server: (!source.connected).then(|| source.label.clone()),
                error: link.error.clone(),
                ..entry(&link.environment, &link.label)
            };
            add(relayed, link.machines.as_ref());
        }
    }
    entries
}

fn ssh_entries(sources: &[Source]) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut collect = |status: Entry, machines: Option<&Cards>| {
        let cards = machines.into_iter().flat_map(|it| it.cards.iter().map(move |card| (it, card)));
        for (machines, card) in cards.filter(|(_, card)| card.kind == CardKind::Ssh) {
            entries.push(Entry {
                key: format!("ssh:{}:{}", status.environment, card.id),
                label: card.label.clone(),
                error: card.error.clone(),
                card: Some(card.clone()),
                history: machines.history.get(&card.id).cloned().unwrap_or_default(),
                ..status.clone()
            });
        }
    };
    let status = |environment: &EnvironmentId, via, reachable, lost_server| Entry {
        key: String::new(),
        kind: EntryKind::Ssh,
        label: String::new(),
        environment: environment.clone(),
        via,
        reachable,
        lost_server,
        error: None,
        card: None,
        history: History::default(),
    };
    let reach = |source: &Source| {
        let lost = (!source.connected).then(|| source.label.clone());
        (source.connected && !source.stale, lost)
    };
    // All direct ones first: only those can be removed.
    for source in sources {
        let (reachable, lost) = reach(source);
        collect(status(&source.environment, None, reachable, lost), source.machines.as_ref());
    }
    for source in sources {
        let (reachable, lost) = reach(source);
        for link in &source.linked {
            let lost_link = link.error.as_ref().map(|_| link.label.clone());
            let reachable = reachable && lost_link.is_none();
            let via = Some(source.label.clone());
            let lost = lost.clone().or(lost_link);
            collect(status(&link.environment, via, reachable, lost), link.machines.as_ref());
        }
    }
    entries
}
