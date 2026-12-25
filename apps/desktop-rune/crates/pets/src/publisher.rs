//! Works out what the desktop pet shows and keeps its window told. Port of
//! `apps/web/src/components/bots/desktopPets/DesktopPetsPublisher.tsx`.

use std::collections::HashMap;
use std::time::Duration;

use rune::Tx;
use t3_core::App;
use t3_prefs::{client, server, t, tr, ui_state};
use t3_store::{Store, Timestamp};

use crate::bots::{self, Entry};
use crate::moments::{self, Memory};
use crate::overlay;
use crate::presence::{self, Presence};
use crate::sheets::{self, Art};
use crate::snapshot::*;
use crate::speech::{self, CallPhase};
use crate::talk::{self, Talk};
use crate::wire::Calling;

const MOMENTS: &str = "t3code:bot-pet-moments:v1";
const BRIEF_SEEN: &str = "t3code:desktop-pet:brief-seen:v1";

#[derive(Default)]
pub struct Publisher {
    overlay: Option<overlay::Handle>,
    shown: Option<Snapshot>,
    /// The bots' wins and losses already played. `None` until first read.
    memories: Option<HashMap<String, Memory>>,
    /// Names of bots seen since launch, so one that went away can still be named.
    names: HashMap<String, String>,
    pub brief: Option<String>,
    pub dismissed_call: Option<String>,
    /// Stays known after the answer clears it, so the reply can show who helped.
    last_call: Option<(String, Calling)>,
    /// Counts refreshes that asked for a later one, so only the last asks.
    timer: u64,
}

/// One bot as its pet shows it.
struct Summary {
    entry: Entry,
    key: String,
    machine: String,
    art: Option<Art>,
    presence: Presence,
    /// It waits on the person for a session, not in its own chat.
    for_session: bool,
    updated: Timestamp,
    latest_run: Option<String>,
    line: Option<Line>,
    /// Its newest message, whatever it answers.
    said: Option<String>,
}

/// The newest thing it has to say out loud.
struct Line {
    at: Timestamp,
    text: String,
    read: bool,
}

/// The bot the desktop shows: the chosen one, else the first on this computer's server.
pub fn master(app: &App, bots: &[Entry]) -> Option<Entry> {
    let chosen = client::settings(app).desktop_pet_key.as_deref();
    let home = server::primary_environment(app);
    let is_home = |entry: &&Entry| Some(&entry.environment) == home.as_ref();
    let chosen = bots.iter().find(|entry| Some(entry.key().as_str()) == chosen);
    chosen.or_else(|| bots.iter().find(is_home)).or(bots.first()).cloned()
}

/// A bot's name, with its machine when there are bots on several.
pub fn label(app: &App, entry: &Entry, bots: &[Entry]) -> String {
    let spans = bots.iter().any(|other| other.environment != entry.environment);
    match app.environments.get(&entry.environment).filter(|_| spans) {
        Some(home) => t(
            app,
            "{name} on {machine}",
            &[("name", (&entry.bot.name).into()), ("machine", (&home.label).into())],
        ),
        None => entry.bot.name.clone(),
    }
}

/// Brings the pet up to date. Cheap when nothing it shows changed, so call it on any news.
pub fn refresh(app: &mut App, tx: &mut Tx) {
    // The app's own window shows none of this; whoever changed something it shows says so.
    let bots = bots::entries(app);
    let master = client::settings(app).desktop_pets_enabled.then(|| master(app, &bots)).flatten();
    let Some(master) = master else {
        let publisher = app.get_mut::<Publisher>();
        publisher.shown = None;
        publisher.timer += 1;
        if let Some(overlay) = publisher.overlay.take() {
            overlay.close();
        }
        return;
    };
    bots::follow_cards(app, &master);
    let now = Timestamp(tx.unix_ms());
    let Some((snapshot, again)) = snapshot(app, &bots, &master, now) else { return };
    look_again(app, now, again);
    if app.get::<Publisher>().shown.as_ref() == Some(&snapshot) {
        return;
    }
    let (words, colors) = (tr(app), app.colors);
    app.get_mut::<Publisher>().shown = Some(snapshot.clone());
    match &app.get::<Publisher>().overlay {
        Some(overlay) => overlay.show(snapshot, words),
        None => {
            let overlay = overlay::open(app, snapshot, words, colors);
            app.get_mut::<Publisher>().overlay = overlay;
        }
    }
}

/// Refreshes when the clock alone changes what the pet shows.
fn look_again(app: &mut App, now: Timestamp, at: Option<Timestamp>) {
    let publisher = app.get_mut::<Publisher>();
    publisher.timer += 1;
    let timer = publisher.timer;
    let Some(at) = at else { return };
    let wait = Duration::from_millis((at.0 - now.0).max(1) as u64);
    t3_ui::after(app, wait, move |app, tx| {
        // Nothing in the app's own window follows this clock.
        tx.live_only();
        if app.get::<Publisher>().timer == timer {
            refresh(app, tx);
        }
    });
}

fn summary(app: &mut App, entry: &Entry, now: Timestamp) -> (Summary, Option<Timestamp>) {
    let key = entry.key();
    let bot = &entry.bot;
    let art = sheets::art(app, &entry.environment, &bot.pet);
    let store = app.get::<Store>();
    let thread = store.thread(&entry.thread()).cloned();
    let sessions: Vec<_> = bot
        .sessions
        .iter()
        .filter_map(|it| Some((it, store.thread(&moments::session_ref(&entry.environment, it))?)))
        .collect();
    let for_session = sessions.iter().any(|(_, it)| it.wants_approval() || it.wants_input());
    let watched = sessions.iter().filter(|(session, _)| session.watching).map(|(_, it)| &***it);
    let running =
        thread.as_deref().into_iter().chain(watched).filter(|it| it.active_run_id.is_some());
    let working_since = running.filter_map(|thread| thread.activity_run_started_at).min();
    let events = moments::events(store, &entry.environment, bot, thread.as_deref());
    let status = store.status(&entry.thread());

    let mut changes = Vec::new();
    if thread.is_some() {
        play(app, &key, &events, now);
    }
    let memory = app.get::<Publisher>().memories.as_ref().and_then(|all| all.get(&key));
    changes.extend(memory.and_then(|memory| memory.until(now)));
    let reactions = bots::home(app, &entry.environment).map(|home| home.reactions.as_slice());
    let mut reactions = reactions.into_iter().flatten();
    let reaction = reactions.find(|it| it.bot_id == bot.id).map(|it| it.state_id.as_str());
    let motions = art.as_ref().map(|art| art.motions.clone()).unwrap_or_default();
    let presence = presence::resolve(&presence::Input {
        bot,
        thread: thread.as_deref().map(|thread| (thread, status)),
        reaction,
        now,
        local_hour: speech::local_hour(now),
        sessions_need_you: for_session,
        working_since,
        learned: &motions,
        events: &events,
        moment: memory.and_then(|memory| memory.playing(now)),
    });
    changes.extend(presence::changes_at(&bot.id, &presence, now));

    let latest_run = thread.as_ref().and_then(|thread| thread.latest_run_id.as_deref());
    // A reply still being written is not a line yet.
    let said = bot.last_reply.as_ref().filter(|_| presence.status != "talking");
    let line = said.filter(|said| match said.answers.as_deref() {
        // The answer to something typed in a chat stays there.
        Some("chat") => false,
        Some("self") => speech::speaks_up(bot, latest_run, said.at),
        _ => true,
    });
    let visited = thread.as_ref().and_then(|thread| thread.last_visited_at);
    let summary = Summary {
        machine: app.environments.get(&entry.environment).map_or("", |it| &it.label).to_owned(),
        art,
        for_session,
        updated: thread.as_ref().map_or(bot.updated_at, |thread| thread.updated_at),
        latest_run: latest_run.map(str::to_owned),
        line: line.map(|line| Line {
            at: line.at,
            text: line.text.clone(),
            read: visited >= Some(line.at),
        }),
        said: said.map(|said| said.text.clone()),
        presence,
        entry: entry.clone(),
        key,
    };
    (summary, changes.into_iter().min())
}

/// Starts a bot's next win or loss, and remembers it so no restart plays it again.
fn play(app: &mut App, key: &str, events: &[moments::Event], now: Timestamp) {
    if app.get::<Publisher>().memories.is_none() {
        let stored = ui_state::get(app, MOMENTS).unwrap_or_default();
        app.get_mut::<Publisher>().memories = Some(stored);
    }
    let memories = app.get_mut::<Publisher>().memories.get_or_insert_default();
    let changed = match memories.get_mut(key) {
        Some(memory) => memory.play(events, now),
        None => {
            memories.insert(key.to_owned(), Memory::first_seen(events));
            true
        }
    };
    if changed {
        let memories = memories.clone();
        ui_state::set(app, MOMENTS, &memories);
    }
}

fn call_text(app: &App, call: &Calling, phase: CallPhase) -> String {
    let name = ("name", (&call.name).into());
    let machine = call.machine.as_ref();
    match (phase, machine, call.reason.as_deref()) {
        (CallPhase::Calling, None, _) => t(app, "Calling {name}", &[name]),
        (CallPhase::Calling, Some(machine), _) => {
            t(app, "Calling {name} on {machine}", &[name, ("machine", machine.into())])
        }
        (CallPhase::Answering, ..) => t(app, "{name} is on it", &[name]),
        (CallPhase::Slow, ..) => {
            t(app, "{name} is still on it. I'll tell you when they're back.", &[name])
        }
        (CallPhase::Failed, _, Some("not-found")) => t(app, "I couldn't find {name}.", &[name]),
        (CallPhase::Failed, _, Some("paused")) => t(app, "{name} is paused.", &[name]),
        (CallPhase::Failed, Some(machine), Some("unreachable")) => {
            let args = [("machine", machine.into()), name];
            t(app, "{machine} is asleep. I couldn't reach {name}.", &args)
        }
        (CallPhase::Failed, ..) => t(app, "I couldn't reach {name}.", &[name]),
    }
}

fn relay_text(app: &App, needing: &[&Summary]) -> Option<String> {
    let name = |at: usize| (&needing[at].entry.bot.name).into();
    Some(match needing {
        [] => return None,
        [one] if one.for_session => t(app, "{name} needs an answer", &[("name", name(0))]),
        [_] => t(app, "{name} needs you", &[("name", name(0))]),
        [_, _] => {
            t(app, "{first} and {second} need you", &[("first", name(0)), ("second", name(1))])
        }
        [_, others @ ..] => {
            let count = others.len() as i64;
            t(
                app,
                "{first} and {count} others need you",
                &[("first", name(0)), ("count", count.into())],
            )
        }
    })
}

/// What to show, and when the clock changes it. `None` until the pet can be drawn.
fn snapshot(
    app: &mut App,
    bots: &[Entry],
    master: &Entry,
    now: Timestamp,
) -> Option<(Snapshot, Option<Timestamp>)> {
    let mut changes = Vec::new();
    let mut summaries = Vec::new();
    for entry in bots {
        app.get_mut::<Publisher>().names.insert(entry.key(), entry.bot.name.clone());
        let (summary, at) = summary(app, entry, now);
        changes.extend(at);
        summaries.push(summary);
    }
    let bot = &master.bot;
    let key = master.key();
    let own = summaries.iter().find(|summary| summary.key == key)?;
    let art = own.art.clone()?;

    // Its call to another bot. The last one is kept for the reply it brings.
    if let Some(calling) = &bot.calling {
        app.get_mut::<Publisher>().last_call = Some((key.clone(), calling.clone()));
        changes.extend(speech::call_changes_at(calling, now));
    }
    let last_call = app.get::<Publisher>().last_call.clone();
    let last_call = last_call.filter(|(of, _)| *of == key).map(|(_, call)| call);
    let callee = last_call.as_ref().and_then(|call| {
        summaries.iter().find(|it| {
            let here = match &call.machine {
                None => it.entry.environment == master.environment,
                Some(machine) => it.machine == *machine,
            };
            it.key != key && it.entry.bot.name.to_lowercase() == call.name.to_lowercase() && here
        })
    });
    let callee_art = callee.and_then(|callee| callee.art.clone());
    // A bot this app does not see, such as one on a machine it is not connected to.
    let callee_art = callee_art.or_else(|| {
        let pet = last_call.as_ref()?.pet.as_deref()?;
        sheets::art(app, &master.environment, pet)
    });
    let phase = bot.calling.as_ref().and_then(|call| {
        let phase = speech::call_phase(call, now)?;
        Some((format!("{}:{}", call.name, call.since.0), phase, call_text(app, call, phase)))
    });
    let dismissed = app.get::<Publisher>().dismissed_call.clone();
    let call = phase
        .clone()
        .filter(|(id, phase, _)| *phase != CallPhase::Failed && Some(id) != dismissed.as_ref());
    let call = call.map(|(id, phase, text)| Call { id, phase, art: callee_art.clone(), text });
    let failure = phase.filter(|(_, phase, _)| *phase == CallPhase::Failed);

    // Other bots that need the person, the longest waiting first; plain news is only a badge.
    let others = || summaries.iter().filter(|it| it.key != key && !it.entry.bot.muted);
    let mut needing: Vec<_> = others().filter(|it| it.presence.status == "needs-you").collect();
    needing.sort_by_key(|it| it.updated);
    let news: Vec<_> = others().filter(|it| it.presence.unread > 0).collect();
    let relay_text = relay_text(app, &needing);
    let relay = needing.first().or(news.first()).and_then(|first| {
        Some(Relay {
            count: if needing.is_empty() { news.len() } else { needing.len() },
            needs: !needing.is_empty(),
            open: first.key.clone(),
            art: first.art.clone()?,
        })
    });

    let caller = summaries.iter().find_map(|it| {
        let call = it.entry.bot.calling.as_ref().filter(|call| call.phase != "failed")?;
        let here = match &call.machine {
            None => it.entry.environment == master.environment,
            Some(machine) => own.machine == *machine,
        };
        let me = call.name.to_lowercase() == bot.name.to_lowercase();
        (it.key != key && me && here).then_some((it, call))
    });
    let asked = call.as_ref().and_then(|call| {
        let id = format!("asked:{}", call.id);
        let name = last_call.as_ref()?.name.clone();
        Some(Visitor { id, name, art: call.art.clone()?, asks: false })
    });
    let visitor = asked.or_else(|| {
        let (caller, call) = caller?;
        let id = format!("asks:{}:{}", caller.key, call.since.0);
        Some(Visitor {
            id,
            name: caller.entry.bot.name.clone(),
            art: caller.art.clone()?,
            asks: true,
        })
    });

    // It plays another bot's need when it has nothing of its own going on.
    let resting = matches!(own.presence.status, "idle" | "sleeping");
    let over = if relay_text.is_some() && resting {
        Some("needs-you")
    } else if call.is_some() {
        Some("calling")
    } else if visitor.as_ref().is_some_and(|visitor| visitor.asks) {
        Some("answering")
    } else {
        failure.as_ref().map(|_| "oops")
    };

    let mut bubbles = Vec::new();
    let mut note = |id: String, text: String, kind: Kind, from: Option<Art>| {
        bubbles.push(Bubble { id, text, kind, from });
    };
    let chosen = client::settings(app).desktop_pet_key.clone();
    if let Some(missing) = chosen.filter(|chosen| *chosen != key) {
        let text = match app.get::<Publisher>().names.get(&missing) {
            Some(name) => t(app, "{name} is away. I'm filling in.", &[("name", name.into())]),
            None => t(app, "Your pet is away. I'm filling in.", &[]),
        };
        note(format!("notice:{missing}"), text, Kind::Note, None);
    }
    if let (Some(text), Some(relay)) = (relay_text, &relay) {
        let keys: Vec<_> = needing.iter().map(|it| it.key.as_str()).collect();
        let kind = Kind::Relay(relay.open.clone());
        note(format!("relay:{}", keys.join(",")), text, kind, Some(relay.art.clone()));
    }
    if let Some(call) = call.as_ref().filter(|call| call.phase == CallPhase::Slow) {
        let kind = Kind::Relay(callee.map_or(&key, |callee| &callee.key).clone());
        note(format!("call-slow:{}", call.id), call.text.clone(), kind, callee_art.clone());
    }
    if let Some((id, _, text)) = &failure {
        note(format!("call-failed:{id}"), text.clone(), Kind::Note, callee_art.clone());
    }
    let seen: Option<String> = ui_state::get(app, BRIEF_SEEN);
    let brief =
        speech::unseen_brief(&bot.recent_runs, own.latest_run.as_deref(), seen.as_deref(), now);
    let talk = app.get::<Talk>();
    // A brief still being written holds back what it will replace.
    if let Some(line) = own.line.as_ref().filter(|_| brief.as_ref().is_none_or(|it| it.ready)) {
        let asked = talk.asked.as_ref().filter(|asked| asked.key == key);
        let asked = asked.filter(|asked| asked.after != Some(line.at));
        let helped = asked.zip(last_call.as_ref());
        let helped = helped.is_some_and(|(asked, call)| call.since.0 >= asked.at.0 - 1_000);
        let kind = match brief {
            Some(_) => Kind::Brief,
            None => Kind::Message { answers: asked.is_some(), read: line.read },
        };
        let from = callee_art.filter(|_| helped);
        note(line.at.to_iso(), line.text.clone(), kind, from);
    }

    let question = talk::question(bot);
    let cards = bots::home(app, &master.environment).map(|home| home.cards(&bot.thread_id));
    let card = cards.into_iter().flatten().find(|card| card.answered_at.is_none());
    let snapshot = Snapshot {
        name: bot.name.clone(),
        art,
        state: over.unwrap_or(&own.presence.state).to_owned(),
        status: over.unwrap_or(own.presence.status).to_owned(),
        flourish: over.is_none() && own.presence.flourish,
        celebrating: over.is_none() && own.presence.celebrating,
        unread: own.presence.unread,
        chat: Chat {
            text: question.and_then(|notice| notice.detail.clone()).or_else(|| own.said.clone()),
            card: card.map(|card| Card {
                id: card.id.clone(),
                title: card.title.clone(),
                detail: card.detail.clone(),
            }),
        },
        visitor,
        scale: client::settings(app).desktop_pet_scale as f32,
        voice: talk::voice(app),
        transcript: talk.transcript.clone(),
        error: talk::error(app),
        bubbles,
        relay,
        call,
        bots: bots.iter().map(|entry| (entry.key(), label(app, entry, bots))).collect(),
        language: tr(app).code(),
        key,
    };
    app.get_mut::<Publisher>().brief = brief.map(|brief| brief.run);
    Some((snapshot, changes.into_iter().filter(|at| *at > now).min()))
}

/// The person saw the brief: it does not come back after a restart either.
pub fn brief_seen(app: &mut App) {
    if let Some(run) = app.get_mut::<Publisher>().brief.take() {
        ui_state::set(app, BRIEF_SEEN, &run);
    }
}

/// The newest line of the bot shown now, which a question just asked did not cause.
pub fn newest_line(app: &App, key: &str) -> Option<Timestamp> {
    let shown = app.get::<Publisher>().shown.as_ref().filter(|shown| shown.key == key)?;
    let line = shown.bubbles.iter().find(|bubble| bubble.kind.is_message())?;
    Timestamp::parse(&line.id)
}
