//! Every connected server's bots and pets, kept current by its streams.

use std::collections::HashMap;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use t3_core::intent::Connected;
use t3_core::{App, EnvironmentId, StreamEvent, Subscription};
use t3_prefs::server::{self, ServerSettingsChanged};
use t3_store::Id;

use crate::publisher;
use crate::wire::{Bot, Live, OkCard, PetList, Reaction, known_in};

#[derive(Default)]
pub struct Home {
    bots: Vec<Bot>,
    live: Vec<Live>,
    pub reactions: Vec<Reaction>,
    pub pets: PetList,
    /// The finished drawings the pet list was last read for.
    drawn: Option<String>,
    cards: Option<(Id, Vec<OkCard>, Option<Subscription>)>,
    streams: Vec<Subscription>,
    /// Made up by an example, which has no server to turn bots on.
    made_up: bool,
}

impl Home {
    /// The bots with what they do this moment laid over them.
    fn bots(&self) -> impl Iterator<Item = Bot> {
        self.bots.iter().map(|bot| {
            let mut bot = bot.clone();
            if let Some(live) = self.live.iter().find(|live| live.bot_id == bot.id) {
                bot.calling = live.calling.clone().or(bot.calling);
                bot.last_reply = live.last_reply.clone().or(bot.last_reply);
            }
            bot
        })
    }

    pub fn cards(&self, thread: &str) -> &[OkCard] {
        self.cards.as_ref().filter(|(id, ..)| **id == *thread).map_or(&[], |(_, cards, _)| cards)
    }
}

#[derive(Default)]
pub struct Bots {
    homes: HashMap<EnvironmentId, Home>,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub environment: EnvironmentId,
    pub bot: Bot,
}

/// Names one bot across servers, as the `desktopPetKey` setting does.
pub fn key(environment: &str, bot: &str) -> String {
    format!("{environment}:{bot}")
}

impl Entry {
    pub fn key(&self) -> String {
        key(&self.environment, &self.bot.id)
    }

    pub fn thread(&self) -> t3_core::ThreadRef {
        t3_core::ThreadRef {
            environment: self.environment.clone(),
            thread: self.bot.thread_id.clone(),
        }
    }
}

/// Every bot, in each server's own order, where the server's owner turned bots on.
pub fn entries(app: &App) -> Vec<Entry> {
    let homes = &app.get::<Bots>().homes;
    let mut environments: Vec<_> = homes.keys().collect();
    environments.sort();
    let on = environments
        .into_iter()
        .filter(|id| homes[*id].made_up || server::settings(app, id).bots_enabled);
    on.flat_map(|id| homes[id].bots().map(|bot| Entry { environment: id.clone(), bot })).collect()
}

pub fn home<'a>(app: &'a App, environment: &str) -> Option<&'a Home> {
    app.get::<Bots>().homes.get(environment)
}

pub fn register(app: &mut App) {
    app.insert(Bots::default());
    app.on::<Connected>(|app, _, Connected(environment)| {
        at(app, environment).streams.clear();
        follow(app, environment);
    });
    app.on::<ServerSettingsChanged>(|app, _, changed| follow(app, &changed.environment));
    let connected: Vec<_> = app.environments.keys().cloned().collect();
    for environment in connected {
        follow(app, &environment);
    }
}

fn list<T: DeserializeOwned>(value: &mut Value, name: &str) -> Option<Vec<T>> {
    match value.get_mut(name)?.take() {
        Value::Array(list) => Some(known_in(list)),
        _ => None,
    }
}

/// Follows a stream whose every message replaces the one before. A server too old to have it ends
/// it at once, which leaves the pet without that part.
fn latest(
    app: &App,
    environment: &EnvironmentId,
    method: &str,
    payload: Value,
    take: fn(&mut App, &EnvironmentId, Value),
) -> Option<Subscription> {
    let home = environment.clone();
    app.subscribe(environment, method, payload, move |app, tx, event| {
        let StreamEvent::Values(mut values) = event else { return };
        let Some(value) = values.pop() else { return };
        take(app, &home, value);
        publisher::refresh(app, tx);
    })
}

fn at<'a>(app: &'a mut App, environment: &EnvironmentId) -> &'a mut Home {
    app.get_mut::<Bots>().homes.entry(environment.clone()).or_default()
}

/// Only where bots are on, which T3 Code's own server does not have.
fn follow(app: &mut App, environment: &EnvironmentId) {
    let on = server::settings(app, environment).bots_enabled;
    if !on || !at(app, environment).streams.is_empty() {
        return;
    }
    let stream = |method, take| latest(app, environment, method, json!({}), take);
    let streams = [
        stream("bots.subscribe", |app, home, mut value| {
            if let Some(bots) = list(&mut value, "bots") {
                at(app, home).bots = bots;
            }
        }),
        stream("bots.subscribeLive", |app, home, mut value| {
            if let Some(live) = list(&mut value, "bots") {
                at(app, home).live = live;
            }
        }),
        stream("bots.subscribeReactions", |app, home, value| {
            if let Value::Array(reactions) = value {
                at(app, home).reactions = known_in(reactions);
            }
        }),
        stream("botPets.subscribeJobs", |app, home, value| {
            let drawn = finished_drawings(&value);
            if at(app, home).drawn.replace(drawn.clone()).is_none_or(|before| before != drawn) {
                read_pets(app, home);
            }
        }),
    ];
    // A new connection starts every stream over; what they last said stays until then.
    let home = at(app, environment);
    home.streams = streams.into_iter().flatten().collect();
    home.drawn = None;
    home.cards = None;
    read_pets(app, environment);
}

/// Changes whenever there is new art: a learned motion, or one more image of a new pet.
fn finished_drawings(jobs: &Value) -> String {
    let jobs = jobs.as_array().into_iter().flatten().filter_map(|job| {
        let id = job["id"].as_str()?;
        match job["kind"].as_str() {
            Some("create-pet") => Some(format!("{id}:{}", job["progress"]["done"])),
            _ => (job["status"] == "ready").then(|| id.to_owned()),
        }
    });
    jobs.collect::<Vec<_>>().join(",")
}

fn read_pets(app: &App, environment: &EnvironmentId) {
    let home = environment.clone();
    app.call(environment, "botPets.list", json!({}), move |app, tx, result| {
        let pets = result.ok().and_then(|value| serde_json::from_value(value).ok());
        if let Some(pets) = pets {
            at(app, &home).pets = pets;
            publisher::refresh(app, tx);
        }
    });
}

/// Follows the cards that wait on the person in one bot's chat, the only ones a pet shows.
pub fn follow_cards(app: &mut App, entry: &Entry) {
    let thread = entry.bot.thread_id.clone();
    let wanted = entry.bot.pending_oks > 0;
    let following = match &at(app, &entry.environment).cards {
        Some((id, ..)) => *id == thread,
        None => false,
    };
    if following == wanted {
        return;
    }
    if !wanted {
        at(app, &entry.environment).cards = None;
        return;
    }
    let payload = json!({ "threadId": thread });
    let stream = latest(
        app,
        &entry.environment,
        "bots.subscribeOkCards",
        payload,
        |app, home, mut value| {
            let Some(cards) = list(&mut value, "cards") else { return };
            if let Some((_, known, _)) = &mut at(app, home).cards {
                *known = cards;
            }
        },
    );
    at(app, &entry.environment).cards = Some((thread, Vec::new(), stream));
}

/// What a server's streams would have said, for examples and tests.
pub fn set_fixture(app: &mut App, environment: &EnvironmentId, bots: Value, cards: Value) {
    let (mut bots, mut cards) = (json!({ "bots": bots }), json!({ "cards": cards }));
    let home = at(app, environment);
    home.made_up = true;
    home.bots = list(&mut bots, "bots").unwrap_or_default();
    let thread = home.bots.iter().find(|bot| bot.pending_oks > 0).map(|bot| bot.thread_id.clone());
    home.cards = thread.map(|id| (id, list(&mut cards, "cards").unwrap_or_default(), None));
}
