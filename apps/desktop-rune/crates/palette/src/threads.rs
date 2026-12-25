//! Finding threads: by title, pull request, branch, project and machine, with the ones used often
//! and lately first.

use std::cmp::Ordering;
use std::collections::HashMap;

use t3_core::{App, EnvironmentId, ThreadRef};
use t3_store::{Id, Store, Thread, Timestamp};

use crate::rank::{Field, Folded, Match, Query, class, match_fields};

const DAY: f64 = 86_400_000.0;
/// How long what was typed to find a thread keeps bringing it up.
const PICKS_COUNT: f64 = 21.0 * DAY;
/// The server keeps this much of what was typed.
const PICK_LENGTH: usize = 32;

/// A thread's words, prepared once and kept until the thread changes.
struct Entry {
    revision: u64,
    title: Folded,
    numbers: Folded,
    pull_requests: Folded,
    branch: Folded,
}

#[derive(Default)]
pub struct Index {
    entries: HashMap<ThreadRef, Entry>,
    projects: HashMap<(EnvironmentId, Id), (u64, Folded)>,
}

/// Why a thread matched, when its title does not show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Hint {
    pub label: &'static str,
    pub text: String,
}

pub struct Hit {
    pub thread: ThreadRef,
    pub found: Match,
    pub hint: Option<Hint>,
    pub order: Order,
}

/// What decides a thread's place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Order {
    class: u8,
    /// When it was last picked after typing just this.
    exact_pick: f64,
    pick: f64,
    whole_words: usize,
    score: f32,
    settled: bool,
    usage: f32,
}

impl Order {
    fn compare(&self, other: &Self) -> Ordering {
        other
            .exact_pick
            .total_cmp(&self.exact_pick)
            .then(other.class.cmp(&self.class))
            .then(other.pick.total_cmp(&self.pick))
            .then(other.whole_words.cmp(&self.whole_words))
            .then(other.score.total_cmp(&self.score))
            .then(self.settled.cmp(&other.settled))
            .then(other.usage.total_cmp(&self.usage))
    }
}

/// How much a thread is used: 1 for one long forgotten.
pub fn usage(thread: &Thread, now: Timestamp) -> f32 {
    let now = now.0 as f64;
    let half_life = |at: f64| 0.5_f64.powf(((now - at) / (14.0 * DAY)).max(0.0));
    let opened = thread.opens.as_ref();
    let last = (thread.active_at().0 as f64).max(opened.map_or(0.0, |opens| opens.opened_at));
    let opens = opened
        .map_or(0.0, |opens| opens.score * half_life(opens.scored_at.unwrap_or(opens.opened_at)));
    let mut usage = 1.0 + half_life(last) + 0.5 * (1.0 + opens).log2();
    if thread.is_pinned() {
        usage += 0.15;
    }
    if thread.is_settled() {
        usage -= 0.15;
    }
    usage as f32
}

fn picked(thread: &Thread, typed: &str, now: Timestamp) -> (f64, f64) {
    let typed: String = typed.to_lowercase().chars().take(PICK_LENGTH).collect();
    let (mut exact, mut near) = (0.0_f64, 0.0_f64);
    for pick in thread.opens.iter().flat_map(|opens| &opens.picks) {
        if now.0 as f64 - pick.at > PICKS_COUNT {
            continue;
        }
        let before = pick.query.to_lowercase();
        if before == typed {
            exact = exact.max(pick.at);
        }
        let long = before.chars().count().min(typed.chars().count()) >= 3;
        if before == typed || long && (before.starts_with(&typed) || typed.starts_with(&before)) {
            near = near.max(pick.at);
        }
    }
    (exact, near)
}

fn entry(thread: &Thread) -> Entry {
    let joined = |parts: Vec<String>| Folded::new(&parts.join(" "));
    let numbers = thread.shown_pull_requests().map(|pr| format!("#{}", pr.number)).collect();
    let titles = thread
        .shown_pull_requests()
        .filter_map(|pr| pr.snapshot.as_ref().map(|snapshot| snapshot.title.clone()))
        .collect();
    Entry {
        revision: thread.revision,
        title: Folded::new(&thread.title),
        numbers: joined(numbers),
        pull_requests: joined(titles),
        branch: Folded::new(thread.branch.as_deref().unwrap_or_default()),
    }
}

impl Index {
    /// Brings the prepared words up to date. Cheap when nothing changed.
    pub fn update(&mut self, store: &Store) {
        let mut seen = 0;
        for (environment, thread) in store.threads() {
            let key = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
            seen += 1;
            if self.entries.get(&key).is_none_or(|held| held.revision != thread.revision) {
                self.entries.insert(key, entry(thread));
            }
        }
        if seen != self.entries.len() {
            self.entries.retain(|key, _| {
                store.thread(key).is_some_and(|thread| thread.is_listed() && !thread.is_archived())
            });
        }
        for (environment, project) in store.projects() {
            let key = (environment.clone(), project.id.clone());
            if self.projects.get(&key).is_none_or(|(held, _)| *held != project.revision) {
                self.projects.insert(key, (project.revision, Folded::new(&project.title)));
            }
        }
    }

    /// Every thread that matches, best first.
    pub fn search(&self, app: &App, query: &Query, typos: bool) -> Vec<Hit> {
        let store = app.get::<Store>();
        let now = Timestamp::now();
        let several = app.environments.len() > 1;
        let machines: HashMap<&EnvironmentId, Folded> = app
            .environments
            .iter()
            .filter(|_| several)
            .map(|(id, environment)| (id, Folded::new(&environment.label)))
            .collect();
        let none = Folded::default();
        let mut hits = Vec::new();
        let bots = t3_bots::chat_threads(app);
        for (environment, thread) in store.threads() {
            let key = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
            if bots.contains(&key) {
                continue;
            }
            let Some(entry) = self.entries.get(&key) else { continue };
            let home = (environment.clone(), thread.project_id.clone());
            let project = self.projects.get(&home).map_or(&none, |(_, title)| title);
            let fields = [
                Field::new(&entry.title, 1.0),
                Field::new(&entry.numbers, 1.0),
                Field::new(&entry.pull_requests, 0.5),
                Field::new(&entry.branch, 0.6),
                Field::context(project, 0.25),
                Field::context(machines.get(environment).unwrap_or(&none), 0.25),
            ];
            let Some(found) = match_fields(query, &fields, typos) else { continue };
            let usage = usage(thread, now);
            let (exact_pick, pick) = picked(thread, &query.text, now);
            let order = Order {
                class: class(found.quality).min(2),
                exact_pick,
                pick,
                whole_words: found.whole_words,
                score: found.quality * usage.min(2.5),
                settled: thread.is_settled(),
                usage,
            };
            let hint = found.elsewhere.first().and_then(|field| hint(thread, *field));
            hits.push(Hit { thread: key, found, hint, order });
        }
        hits.sort_by(|a, b| a.order.compare(&b.order));
        hits
    }
}

fn hint(thread: &Thread, field: usize) -> Option<Hint> {
    let (label, text) = match field {
        1 | 2 => {
            let pr = thread.shown_pull_requests().next()?;
            let title = pr.snapshot.as_ref().map(|snapshot| snapshot.title.as_str());
            ("PR", format!("#{} {}", pr.number, title.unwrap_or_default()).trim().to_owned())
        }
        3 => ("Branch", thread.branch.clone()?.to_string()),
        // The line below the title says its project and machine already.
        _ => return None,
    };
    Some(Hint { label, text })
}

/// A message that has the words, as `orchestration.searchThreads` found it.
#[derive(Clone, Debug)]
pub struct MessageHit {
    pub thread: ThreadRef,
    pub from_user: bool,
    pub snippet: String,
    pub at: i64,
    pub quality: f32,
    pub hits: f32,
    pub item: Option<Id>,
}

/// Orders message hits: whole phrases, then good matches, each by how used the thread is.
pub fn rank_messages(app: &App, query: &Query, hits: &mut Vec<MessageHit>) {
    let store = app.get::<Store>();
    let now = Timestamp::now();
    hits.retain(|hit| {
        store.thread(&hit.thread).is_some_and(|it| it.is_listed() && !it.is_archived())
    });
    let key = |hit: &MessageHit| {
        let usage = store.thread(&hit.thread).map_or(1.0, |thread| usage(thread, now));
        let own = if hit.from_user { 1.35 } else { 1.0 };
        let whole = query.is_phrase_in(&hit.snippet);
        let tier = if whole { 2 } else { u8::from(hit.quality >= 0.8) };
        (tier, (1.0 + (1.0 + hit.hits).log2()) * usage * own)
    };
    hits.sort_by_cached_key(|hit| {
        let (tier, weight) = key(hit);
        let steps = |value: f32| (value * 1000.0) as i64;
        std::cmp::Reverse((tier, steps(hit.quality), steps(weight), hit.at))
    });
}
