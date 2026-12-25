//! The wins and losses a pet reacts to, each once.

use serde::{Deserialize, Serialize};
use t3_core::ThreadRef;
use t3_store::{PullRequestLink, PullRequestState, Status, Store, Thread, Timestamp};

use crate::wire::Bot;

pub const MOMENT_MS: i64 = 4_000;
/// Older news than this is not news: an app that was closed does not replay its day.
const FRESH_MS: i64 = 15 * 60_000;
const KEPT: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Win,
    Loss,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub id: String,
    pub kind: Kind,
    pub at: Timestamp,
    /// Plays only right after this pull request's checks failed: green after red.
    after_failed_checks: Option<String>,
}

impl Event {
    fn new(id: String, kind: Kind, at: Timestamp) -> Self {
        Self { id, kind, at, after_failed_checks: None }
    }
}

fn checks_prefix(url: &str) -> String {
    format!("pr:{url}:checks-")
}

fn pull_request_event(link: &PullRequestLink) -> Option<Event> {
    let snapshot = link.snapshot.as_ref()?;
    if snapshot.state == PullRequestState::Merged {
        let merged = snapshot.merged_at.as_deref().and_then(Timestamp::parse);
        let at = merged.unwrap_or(snapshot.synced_at);
        return Some(Event::new(format!("pr:{}:merged", link.url), Kind::Win, at));
    }
    if snapshot.state != PullRequestState::Open {
        return None;
    }
    // A new push is a new head; checks that go red again on it react again.
    let watched = [&link.watch, &link.ended_watch]
        .into_iter()
        .find_map(|watch| Some(watch.as_ref()?.get("headSha")?.as_str()?.to_owned()));
    let head = watched
        .or_else(|| snapshot.updated_at.map(Timestamp::to_iso))
        .unwrap_or_else(|| snapshot.head_branch.clone());
    let prefix = checks_prefix(&link.url);
    match snapshot.checks_state.as_deref()? {
        "failing" => {
            Some(Event::new(format!("{prefix}failing:{head}"), Kind::Loss, snapshot.synced_at))
        }
        "passing" => Some(Event {
            after_failed_checks: Some(link.url.clone()),
            ..Event::new(format!("{prefix}passing:{head}"), Kind::Win, snapshot.synced_at)
        }),
        _ => None,
    }
}

pub fn session_ref(home: &str, session: &crate::wire::Session) -> ThreadRef {
    let environment = session.environment_id.clone().unwrap_or_else(|| home.into());
    ThreadRef { environment, thread: session.thread_id.clone() }
}

/// What a bot's pet could react to now.
pub fn events(store: &Store, home: &str, bot: &Bot, thread: Option<&Thread>) -> Vec<Event> {
    let mut events = Vec::new();
    for run in &bot.recent_runs {
        if run.notice.as_ref().is_some_and(|notice| notice.tag == "goal_met") {
            events.push(Event::new(format!("goal:{}", run.run_id), Kind::Win, run.at));
        }
    }
    let links = |thread: &Thread| thread.pull_requests.clone().unwrap_or_default();
    let own = thread.map(links).unwrap_or_default();
    let watched = own.iter().filter(|link| link.watch.is_some() || link.ended_watch.is_some());
    events.extend(watched.filter_map(pull_request_event));

    for session in bot.sessions.iter().filter(|s| s.started_by_bot || s.watching) {
        let Some(thread) = store.thread(&session_ref(home, session)) else { continue };
        events.extend(links(thread).iter().filter_map(pull_request_event));
        let (Some(run), Some(at)) = (&thread.latest_run_id, thread.latest_run_completed_at) else {
            continue;
        };
        let waits = thread.wants_approval() || thread.wants_input();
        match thread.status {
            Status::Failed => {
                events.push(Event::new(format!("session:{run}:failed"), Kind::Loss, at));
            }
            // One with a goal celebrates when the goal is met, not at every stop.
            Status::Completed if session.goal.is_none() && !waits => {
                events.push(Event::new(format!("session:{run}:done"), Kind::Win, at));
            }
            _ => {}
        }
    }
    events
}

/// What one bot's pet already played, oldest first, and what it plays now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Memory {
    played: Vec<String>,
    playing: Option<Playing>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Playing {
    kind: Kind,
    started_at_ms: i64,
}

impl Memory {
    /// Everything that was already there when the bot is first seen counts as played.
    pub fn first_seen(events: &[Event]) -> Self {
        let mut memory = Self::default();
        memory.played.extend(events.iter().map(|event| event.id.clone()));
        memory.trim();
        memory
    }

    pub fn playing(&self, now: Timestamp) -> Option<Kind> {
        self.until(now).and(self.playing).map(|playing| playing.kind)
    }

    /// When what plays now ends.
    pub fn until(&self, now: Timestamp) -> Option<Timestamp> {
        let end = Timestamp(self.playing?.started_at_ms + MOMENT_MS);
        (now < end).then_some(end)
    }

    /// Starts the newest event not played yet. Returns whether one started.
    pub fn play(&mut self, events: &[Event], now: Timestamp) -> bool {
        if self.playing(now).is_some() {
            return false;
        }
        let fresh = |event: &&Event| now.0 - event.at.0 < FRESH_MS && self.is_playable(event);
        let Some(next) = events.iter().rev().filter(fresh).max_by_key(|event| event.at) else {
            return false;
        };
        self.playing = Some(Playing { kind: next.kind, started_at_ms: now.0 });
        self.played.push(next.id.clone());
        self.trim();
        true
    }

    fn is_playable(&self, event: &Event) -> bool {
        if self.played.contains(&event.id) {
            return false;
        }
        let Some(url) = &event.after_failed_checks else { return true };
        let prefix = checks_prefix(url);
        let last = self.played.iter().rev().find_map(|id| id.strip_prefix(&prefix));
        last.is_some_and(|outcome| outcome.starts_with("failing:"))
    }

    fn trim(&mut self) {
        let extra = self.played.len().saturating_sub(KEPT);
        self.played.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(id: &str, kind: Kind, at: i64) -> Event {
        Event::new(id.into(), kind, Timestamp(at))
    }

    fn checks(state: &str, head: &str, at: i64) -> Event {
        let id = format!("{}{state}:{head}", checks_prefix("pr"));
        match state {
            "failing" => event(&id, Kind::Loss, at),
            _ => Event { after_failed_checks: Some("pr".into()), ..event(&id, Kind::Win, at) },
        }
    }

    #[test]
    fn plays_each_event_once_and_only_while_fresh() {
        let old = [event("old", Kind::Win, 0)];
        let mut memory = Memory::first_seen(&old);
        assert!(!memory.play(&old, Timestamp(10)));

        let both = [event("a", Kind::Win, 100), event("b", Kind::Loss, 200)];
        assert!(memory.play(&both, Timestamp(300)));
        assert_eq!(memory.playing(Timestamp(301)), Some(Kind::Loss));
        // The next waits for this one to end.
        assert!(!memory.play(&both, Timestamp(400)));
        assert!(memory.play(&both, Timestamp(300 + MOMENT_MS)));
        assert_eq!(memory.playing(Timestamp(300 + MOMENT_MS)), Some(Kind::Win));

        let stale = [event("late", Kind::Win, 0)];
        assert!(!memory.play(&stale, Timestamp(FRESH_MS + MOMENT_MS)));
    }

    #[test]
    fn passing_checks_are_a_win_only_after_they_failed() {
        let mut memory = Memory::first_seen(&[]);
        assert!(!memory.play(&[checks("passing", "1", 0)], Timestamp(1)));
        assert!(memory.play(&[checks("failing", "2", 2)], Timestamp(3)));
        let later = Timestamp(3 + MOMENT_MS);
        assert!(memory.play(&[checks("passing", "3", 4)], later));
        assert_eq!(memory.playing(later), Some(Kind::Win));
    }
}
