//! The machines and bots an `@` can name: linked environments and every environment's bots.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, StreamEvent, Subscription, ThreadRef};
use t3_prefs::server;

use crate::fold::lower;
use crate::state::{Menus, refresh};
use crate::trigger::Kind;

#[derive(Default)]
pub struct Links {
    /// What each environment calls the ones it is linked to.
    names: HashMap<EnvironmentId, Vec<Machine>>,
    bots: HashMap<EnvironmentId, Vec<Bot>>,
    linked_bots: HashMap<EnvironmentId, Vec<LinkedBots>>,
    feeds: HashMap<EnvironmentId, Option<Subscription>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Machine {
    #[serde(rename = "environmentId")]
    pub id: EnvironmentId,
    pub label: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Bot {
    id: String,
    name: String,
    pet: Value,
    thread_id: Option<String>,
    paused: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkedBots {
    environment_id: EnvironmentId,
    machine: String,
    #[serde(default)]
    bots: Vec<Bot>,
}

/// A bot that can be tagged.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub environment: EnvironmentId,
    pub id: String,
    pub name: String,
    pub pet: Value,
    /// Its machine's name, unless that is the thread's own.
    pub machine: Option<String>,
    /// Reached through the thread's server rather than this app.
    pub via_link: bool,
}

/// Whether `environment` can work with other machines.
pub fn offered(app: &App, environment: &str) -> bool {
    let allowed = server::config(app, environment).is_none_or(|config| {
        config.get("managedPolicy").is_none_or(|p| p["limits"]["linkedEnvironments"] != false)
    });
    server::capability(app, environment, "peerLinks") && allowed
}

/// Follows the bots of every connected environment and asks which ones `environment` is linked to.
pub fn load(app: &mut App, environment: &EnvironmentId) {
    let mut unheard: Vec<EnvironmentId> = app.environments.keys().cloned().collect();
    let feeds = &app.get::<Menus>().links.feeds;
    unheard.retain(|id| !feeds.contains_key(id) && server::capability(app, id, "bots"));
    for id in unheard {
        let from = id.clone();
        let feed = app.subscribe(&id, "bots.subscribe", json!({}), move |app, _, event| {
            let StreamEvent::Values(values) = event else { return };
            if let Some(bots) = values.into_iter().next_back().map(|value| list(value, "bots")) {
                app.get_mut::<Menus>().links.bots.insert(from.clone(), bots);
                refresh(app, Kind::Mention);
            }
        });
        app.get_mut::<Menus>().links.feeds.insert(id, feed);
    }
    if !offered(app, environment) {
        return;
    }
    let from = environment.clone();
    app.call(environment, "peerLinks.names", json!({}), move |app, _, reply| {
        if let Ok(reply) = reply {
            app.get_mut::<Menus>().links.names.insert(from, list(reply, "links"));
            refresh(app, Kind::Mention);
        }
    });
    if server::capability(app, environment, "bots") {
        let from = environment.clone();
        app.call(environment, "bots.linkedList", json!({}), move |app, _, reply| {
            if let Ok(reply) = reply {
                app.get_mut::<Menus>().links.linked_bots.insert(from, list(reply, "machines"));
                refresh(app, Kind::Mention);
            }
        });
    }
}

/// Entries this build cannot read are left out.
pub fn list<T: serde::de::DeserializeOwned>(mut reply: Value, field: &str) -> Vec<T> {
    let Value::Array(entries) = reply[field].take() else { return Vec::new() };
    entries.into_iter().filter_map(|entry| serde_json::from_value(entry).ok()).collect()
}

pub fn disconnected(app: &mut App, environment: &EnvironmentId) {
    let links = &mut app.get_mut::<Menus>().links;
    links.feeds.remove(environment);
    links.bots.remove(environment);
}

impl Links {
    fn linked(&self, environment: &str) -> &[Machine] {
        self.names.get(environment).map_or(&[], Vec::as_slice)
    }

    pub fn is_linked(&self, environment: &str, other: &str) -> bool {
        self.linked(environment).iter().any(|machine| &*machine.id == other)
    }
}

/// The name of a machine other than the thread's own.
pub fn machine_label(app: &App, environment: &str, other: &str) -> Option<String> {
    if let Some(connected) = app.environments.get(other) {
        return Some(connected.label.clone());
    }
    let linked = app.get::<Menus>().links.linked(environment);
    linked.iter().find(|machine| &*machine.id == other).map(|machine| machine.label.clone())
}

/// Other machines whose name holds `query`: those this app is connected to, then those only the
/// thread's server is.
pub fn machines(app: &App, environment: &str, query: &str) -> Vec<Machine> {
    let connected = app.environments.iter().map(|(id, e)| (id.clone(), e.label.clone()));
    let mut found: Vec<Machine> = connected.map(|(id, label)| Machine { id, label }).collect();
    found.sort_by(|a, b| crate::rank::collate(&a.label, &b.label));
    for linked in app.get::<Menus>().links.linked(environment) {
        if !app.environments.contains_key(&linked.id) {
            found.push(linked.clone());
        }
    }
    let query = lower(query);
    found.retain(|machine| &*machine.id != environment && lower(&machine.label).contains(&query));
    found
}

/// What a machine is, for its icon.
pub fn machine_kind(app: &App, environment: &str) -> String {
    let chosen = server::settings(app, environment).environment_icon;
    let config = server::config(app, environment);
    let platform = config.and_then(|config| config.get("environment"));
    let reported = platform.and_then(|e| e["platform"]["machine"].as_str());
    chosen.map(|icon| icon.as_str()).or(reported).unwrap_or("server").to_owned()
}

/// The bots of this machine and the ones it can reach, its own first.
pub fn bots(app: &App, thread: &ThreadRef) -> Vec<Candidate> {
    let links = &app.get::<Menus>().links;
    let mut found: Vec<Candidate> = Vec::new();
    for (environment, bots) in &links.bots {
        let own = *environment == thread.environment;
        let machine = app.environments.get(environment).filter(|_| !own);
        let mine =
            |bot: &&Bot| !bot.paused && !(own && bot.thread_id.as_deref() == Some(&*thread.thread));
        found.extend(bots.iter().filter(mine).map(|bot| Candidate {
            environment: environment.clone(),
            id: bot.id.clone(),
            name: bot.name.clone(),
            pet: bot.pet.clone(),
            machine: machine.map(|machine| machine.label.clone()),
            via_link: false,
        }));
    }
    for linked in links.linked_bots.get(&thread.environment).into_iter().flatten() {
        for bot in linked.bots.iter().filter(|bot| !bot.paused) {
            found.retain(|other| other.environment != linked.environment_id || other.id != bot.id);
            found.push(Candidate {
                environment: linked.environment_id.clone(),
                id: bot.id.clone(),
                name: bot.name.clone(),
                pet: bot.pet.clone(),
                machine: Some(linked.machine.clone()),
                via_link: true,
            });
        }
    }
    found.sort_by(|a, b| {
        (a.machine.is_some().cmp(&b.machine.is_some()))
            .then_with(|| crate::rank::collate(&a.name, &b.name))
            .then_with(|| (&a.environment, &a.id).cmp(&(&b.environment, &b.id)))
    });
    found
}
