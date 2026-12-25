//! When a thread is news. Follows `ThreadNotificationCoordinator.logic.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use t3_store::Timestamp;

/// A final answer can follow a progress wake at once, so a wake's completion waits this long.
pub(super) const GRACE: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Input,
    Completion,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Seen {
    /// Status and request, or status and run without one, while the thread needs the user.
    pub attention: Option<String>,
    /// Whether `attention` names a request. Queued messages change the run under one.
    pub has_request: bool,
    /// When the latest run completed, if nothing holds that completion back.
    pub completed_at: Option<Timestamp>,
    /// The latest run answers background work, such as a line from a monitor.
    pub background_wake: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Silence {
    pub archived: bool,
    pub quiet: bool,
    pub snoozed: bool,
}

#[derive(Debug, PartialEq)]
pub(super) enum Verdict {
    Nothing,
    Notify(Kind),
    /// Call [`Gate::released`] with this ticket after [`GRACE`].
    Wait(u64),
}

struct Release {
    at: Timestamp,
    /// None while the server is out of reach.
    ticket: Option<u64>,
}

type Key = Arc<str>;

#[derive(Default)]
pub(super) struct Gate {
    /// The newest completion told, or skipped on purpose.
    handled: HashMap<Key, Timestamp>,
    releases: HashMap<Key, Release>,
    /// Requests told since the thread last stopped needing the user.
    attended: HashMap<Key, HashSet<String>>,
    tickets: u64,
}

impl Gate {
    pub fn observe(
        &mut self,
        key: &Key,
        prior: Option<&Seen>,
        next: &Seen,
        silence: Silence,
    ) -> Verdict {
        let silenced = silence.archived || silence.quiet || silence.snoozed;
        if let Some(release) = self.releases.get(key)
            && Some(release.at) == next.completed_at
            && !silenced
        {
            let (at, running) = (release.at, release.ticket.is_some());
            return if running { Verdict::Nothing } else { self.release(key, at) };
        }
        self.releases.remove(key);
        if prior.is_none() || silenced {
            self.handle(key, next.completed_at);
        }
        let fresh = self.attend(key, prior, next);
        if prior.is_none() || silence.archived {
            return Verdict::Nothing;
        }
        if fresh {
            return Verdict::Notify(Kind::Input);
        }
        let Some(at) = next.completed_at else { return Verdict::Nothing };
        if self.handled.get(key).is_some_and(|handled| at <= *handled) {
            return Verdict::Nothing;
        }
        if next.background_wake {
            return self.release(key, at);
        }
        self.handled.insert(key.clone(), at);
        Verdict::Notify(Kind::Completion)
    }

    /// Whether the wait that `ticket` stands for ended in news.
    pub fn released(&mut self, key: &str, ticket: u64) -> bool {
        let due = |release: &Release| release.ticket == Some(ticket);
        if !self.releases.get(key).is_some_and(due) {
            return false;
        }
        if let Some((key, release)) = self.releases.remove_entry(key) {
            self.handled.insert(key, release.at);
        }
        true
    }

    /// Stops the waits while a server is out of reach. The next look restarts or drops them.
    pub fn pause(&mut self) {
        for release in self.releases.values_mut() {
            release.ticket = None;
        }
    }

    pub fn retain(&mut self, known: impl Fn(&Key) -> bool) {
        self.handled.retain(|key, _| known(key));
        self.releases.retain(|key, _| known(key));
        self.attended.retain(|key, _| known(key));
    }

    fn release(&mut self, key: &Key, at: Timestamp) -> Verdict {
        self.tickets += 1;
        self.releases.insert(key.clone(), Release { at, ticket: Some(self.tickets) });
        Verdict::Wait(self.tickets)
    }

    fn handle(&mut self, key: &Key, at: Option<Timestamp>) {
        let Some(at) = at else { return };
        let handled = self.handled.entry(key.clone()).or_insert(at);
        *handled = (*handled).max(at);
    }

    fn attend(&mut self, key: &Key, prior: Option<&Seen>, next: &Seen) -> bool {
        let Some(attention) = &next.attention else {
            self.attended.remove(key);
            return false;
        };
        if !next.has_request {
            return prior.and_then(|prior| prior.attention.as_ref()) != Some(attention);
        }
        self.attended.entry(key.clone()).or_default().insert(attention.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOUD: Silence = Silence { archived: false, quiet: false, snoozed: false };

    fn done(at: i64) -> Seen {
        Seen { completed_at: Some(Timestamp(at)), ..Seen::default() }
    }

    fn asks(request: &str) -> Seen {
        Seen {
            attention: Some(format!("approval:{request}")),
            has_request: true,
            ..Seen::default()
        }
    }

    fn key() -> Key {
        "thread".into()
    }

    #[test]
    fn a_completion_is_told_once_and_never_on_first_sight() {
        let mut gate = Gate::default();
        assert_eq!(gate.observe(&key(), None, &done(1), LOUD), Verdict::Nothing);
        assert_eq!(gate.observe(&key(), Some(&done(1)), &done(1), LOUD), Verdict::Nothing);
        let told = gate.observe(&key(), Some(&Seen::default()), &done(2), LOUD);
        assert_eq!(told, Verdict::Notify(Kind::Completion));
        assert_eq!(gate.observe(&key(), Some(&done(2)), &done(2), LOUD), Verdict::Nothing);
    }

    #[test]
    fn a_silenced_completion_stays_silent() {
        let mut gate = Gate::default();
        gate.observe(&key(), None, &Seen::default(), LOUD);
        let snoozed = Silence { snoozed: true, ..LOUD };
        assert_eq!(
            gate.observe(&key(), Some(&Seen::default()), &done(3), snoozed),
            Verdict::Nothing
        );
        assert_eq!(gate.observe(&key(), Some(&done(3)), &done(3), LOUD), Verdict::Nothing);
    }

    #[test]
    fn a_request_is_told_once_until_the_thread_moves_on() {
        let mut gate = Gate::default();
        gate.observe(&key(), None, &Seen::default(), LOUD);
        let quiet = Seen::default();
        let told = Verdict::Notify(Kind::Input);
        assert_eq!(gate.observe(&key(), Some(&quiet), &asks("a"), LOUD), told);
        assert_eq!(gate.observe(&key(), Some(&asks("a")), &asks("b"), LOUD), told);
        assert_eq!(gate.observe(&key(), Some(&asks("b")), &asks("a"), LOUD), Verdict::Nothing);
        gate.observe(&key(), Some(&asks("a")), &quiet, LOUD);
        assert_eq!(gate.observe(&key(), Some(&quiet), &asks("a"), LOUD), told);
    }

    #[test]
    fn a_wake_waits_for_the_answer_that_may_follow() {
        let wake = |at| Seen { background_wake: true, ..done(at) };
        let working = Seen::default();
        let mut gate = Gate::default();
        gate.observe(&key(), None, &working, LOUD);
        let Verdict::Wait(first) = gate.observe(&key(), Some(&working), &wake(5), LOUD) else {
            panic!("a wake should wait");
        };
        // The next run starts inside the grace, so the first completion is no news.
        gate.observe(&key(), Some(&wake(5)), &working, LOUD);
        assert!(!gate.released("thread", first));

        let Verdict::Wait(second) = gate.observe(&key(), Some(&working), &wake(9), LOUD) else {
            panic!("a wake should wait");
        };
        gate.pause();
        assert!(!gate.released("thread", second));
        let Verdict::Wait(third) = gate.observe(&key(), Some(&wake(9)), &wake(9), LOUD) else {
            panic!("the wait should start again");
        };
        assert!(gate.released("thread", third));
        assert_eq!(gate.observe(&key(), Some(&wake(9)), &wake(9), LOUD), Verdict::Nothing);
    }
}
