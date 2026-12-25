//! What a row says between an action on it and the host's next answer, and which actions a row
//! takes.

use std::collections::HashMap;

use crate::hosts;
use crate::model::{Entry, Provider, Row, State, Summary};

/// A host that still disagrees after this long is believed again.
const TRUSTED_FOR: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    Merge,
    Ready,
    Reopen,
}

impl Action {
    pub fn wire(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::Merge => "merge",
            Self::Ready => "ready",
            Self::Reopen => "reopen",
        }
    }
}

/// The actions a row's state allows and its host can do.
pub fn actions(row: &Entry, providers: &[Provider]) -> Vec<Action> {
    let fitting: &[Action] = match row.state {
        State::Merged => &[],
        State::Closed => &[Action::Reopen],
        State::Open if row.is_draft => &[Action::Close, Action::Ready],
        State::Open => &[Action::Close, Action::Merge],
    };
    let reported = providers.iter().find(|p| p.host.eq_ignore_ascii_case(&row.host));
    let can = |action: &Action| match reported.and_then(|provider| provider.actions.as_ref()) {
        Some(reported) => reported.iter().any(|name| name == action.wire()),
        None => hosts::actions_when_unreported(&row.provider).contains(&action.wire()),
    };
    fitting.iter().copied().filter(can).collect()
}

#[derive(Clone, Debug)]
pub struct Change {
    state: State,
    is_draft: Option<bool>,
    updated: Option<i64>,
    observed: Option<i64>,
    /// The host said so, rather than the app assuming it.
    confirmed: bool,
    at: i64,
}

impl Change {
    pub fn assumed(row: &Entry, action: Action, now: i64) -> Self {
        let (state, is_draft) = match action {
            Action::Close => (State::Closed, None),
            Action::Merge => (State::Merged, None),
            Action::Reopen => (State::Open, None),
            Action::Ready => (row.state, Some(false)),
        };
        Self { state, is_draft, updated: Some(now), observed: None, confirmed: false, at: now }
    }

    pub fn answered(summary: &Summary, now: i64) -> Self {
        Self {
            state: summary.state,
            is_draft: summary.is_draft,
            updated: t3_prefs::parse_time(&summary.updated_at),
            observed: summary.observed_at,
            confirmed: true,
            at: now,
        }
    }

    /// The row was read after the reply this change came from.
    fn older_than(&self, row: &Entry) -> bool {
        if !self.confirmed {
            return false;
        }
        if row.state == State::Merged && self.state != State::Merged {
            return true;
        }
        match (row.updated, self.updated) {
            (Some(row), Some(reply)) if row != reply => reply < row,
            _ => self.observed < row.observed_at,
        }
    }

    fn agrees(&self, row: &Entry) -> bool {
        row.state == self.state && self.is_draft.is_none_or(|draft| row.is_draft == draft)
    }
}

pub type Changes = HashMap<String, Change>;

pub fn apply(row: &Row, changes: &Changes) -> Row {
    let Some(change) = changes.get(&row.key()).filter(|change| !change.older_than(row)) else {
        return row.clone();
    };
    let mut entry = Entry::clone(row);
    entry.state = change.state;
    entry.is_draft = change.is_draft.unwrap_or(entry.is_draft);
    entry.updated = change.updated.or(entry.updated);
    entry.into()
}

/// Forgets the changes the hosts now agree with.
pub fn settle(changes: &mut Changes, answered: &[Row], now: i64) {
    for row in answered {
        let key = row.key();
        if changes.get(&key).is_some_and(|c| c.agrees(row) || now - c.at > TRUSTED_FOR) {
            changes.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(state: State, updated: i64) -> Row {
        Entry {
            number: 1,
            provider: "github".into(),
            state,
            updated: Some(updated),
            ..Entry::default()
        }
        .into()
    }

    #[test]
    fn an_action_shows_until_the_host_agrees_or_time_runs_out() {
        let open = row(State::Open, 10);
        let mut changes =
            Changes::from([(open.key(), Change::assumed(&open, Action::Close, 1_000))]);
        assert_eq!(apply(&open, &changes).state, State::Closed);
        settle(&mut changes, std::slice::from_ref(&open), 2_000);
        assert_eq!(changes.len(), 1);
        settle(&mut changes, &[row(State::Closed, 20)], 2_000);
        assert!(changes.is_empty());

        changes.insert(open.key(), Change::assumed(&open, Action::Close, 1_000));
        settle(&mut changes, &[open], 1_001 + TRUSTED_FOR);
        assert!(changes.is_empty());
    }

    #[test]
    fn a_reply_older_than_the_row_is_ignored() {
        let reply = |state| Summary {
            state,
            is_draft: None,
            updated_at: "1970-01-01T00:00:00.020Z".into(),
            observed_at: None,
        };
        let shown = |row: Row, state| {
            let changes = Changes::from([(row.key(), Change::answered(&reply(state), 0))]);
            apply(&row, &changes).state
        };
        assert_eq!(shown(row(State::Open, 10), State::Closed), State::Closed);
        assert_eq!(shown(row(State::Open, 30), State::Closed), State::Open);
        assert_eq!(shown(row(State::Merged, 10), State::Open), State::Merged);
    }

    #[test]
    fn actions_follow_the_host_and_the_state() {
        use Action::{Close, Merge, Reopen};
        let provider = |actions: Option<&[&str]>| Provider {
            actions: actions.map(|names| names.iter().map(|n| (*n).to_owned()).collect()),
            ..Provider::default()
        };
        let open = row(State::Open, 0);
        assert_eq!(actions(&open, &[provider(Some(&["close"]))]), [Close]);
        assert_eq!(actions(&open, &[provider(None)]), [Close, Merge]);
        assert_eq!(actions(&row(State::Closed, 0), &[]), [Reopen]);
        assert_eq!(actions(&row(State::Merged, 0), &[]), []);
        let elsewhere = Entry { provider: "gitlab".into(), ..Entry::default() };
        assert_eq!(actions(&elsewhere, &[]), []);
    }
}
