//! What one thread's row says right now, gathered once per frame so the row can be memoised on it.

use std::sync::Arc;

use rune::Color;
use t3_core::{App, ThreadRef};
use t3_prefs::{next_ago_change, t, t_in, tr};
use t3_store::{Project, Store, Thread, ThreadStatus, Timestamp};
use t3_ui::Icon;

use crate::snooze_times::{wake_label, wake_minutes};

const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;

pub struct Facts<'a> {
    pub thread: &'a Arc<Thread>,
    pub project: Option<&'a Arc<Project>>,
    pub status: ThreadStatus,
    pub unread: bool,
    pub woke: bool,
    pub snoozed: bool,
    pub can_snooze: bool,
    pub now: Timestamp,
}

/// The words in a row's corner while it has something to say. Otherwise the corner shows a time.
pub struct Mark {
    pub icon: Icon,
    pub color: Color,
    pub label: String,
    /// Where a running duration after the label counts from.
    pub since: Option<Timestamp>,
}

pub fn facts<'a>(app: &'a App, target: &ThreadRef) -> Option<Facts<'a>> {
    let store = app.get::<Store>();
    let shell = store.shell(&target.environment)?;
    let thread = store.thread(target)?;
    let now = Timestamp::now();
    let seen_since = |at: Timestamp| {
        [thread.last_visited_at, thread.latest_run_completed_at]
            .into_iter()
            .flatten()
            .any(|it| it >= at)
    };
    let woke = shell.woke_at(thread, now).is_some_and(|at| !thread.is_settled() && !seen_since(at));
    Some(Facts {
        thread,
        project: shell.project(&thread.project_id),
        status: shell.status(thread),
        unread: thread.is_unread(),
        woke,
        snoozed: shell.is_snoozed(thread, now),
        can_snooze: shell.can_snooze(thread, now),
        now,
    })
}

impl Facts<'_> {
    pub fn mark(&self, app: &App) -> Option<Mark> {
        let c = &app.colors;
        let status = |context: &str, label: &str| t_in(app, context, label, &[]);
        let plain = |label: &str| status("thread status", label);
        let goal = self.thread.goal.as_ref().is_some_and(|goal| &*goal.status == "active");
        let (icon, color, label) = match self.status {
            ThreadStatus::Preparing => (Icon::CircleDashed, c.link, t(app, "Setting up", &[])),
            ThreadStatus::Working if goal => {
                (Icon::CircleDashed, c.link, status("thread status: working on a goal", "Goal"))
            }
            ThreadStatus::Working => (Icon::CircleDashed, c.link, plain("Working")),
            ThreadStatus::Waiting => (Icon::CircleDotDashed, c.text_muted, plain("Waiting")),
            ThreadStatus::Approval => {
                let label = status("thread status: needs approval", "Approval");
                (Icon::ShieldQuestion, c.attention, label)
            }
            ThreadStatus::Input => {
                let label = status("thread status: needs user input", "Input");
                (Icon::CircleHelp, c.attention, label)
            }
            ThreadStatus::Action => {
                let context = "thread status: the agent waits until the user does something outside the thread";
                (Icon::UserExclamation, c.attention, status(context, "Needs you"))
            }
            ThreadStatus::Request => {
                let label = status("thread status: guest request", "Request");
                (Icon::User, c.attention, label)
            }
            ThreadStatus::Limited => {
                let label = status("thread status: usage limited", "Limited");
                (Icon::CircleAlert, c.attention, label)
            }
            ThreadStatus::Failed => (Icon::CircleAlert, c.error, plain("Failed")),
            ThreadStatus::Offline => (Icon::Unplug, c.text_muted, t(app, "Offline", &[])),
            ThreadStatus::Ready if self.woke => {
                let label = status("thread status: woke from snooze", "Woke");
                (Icon::AlarmClock, c.link, label)
            }
            ThreadStatus::Ready if self.unread => (Icon::CircleCheck, c.success, plain("Done")),
            ThreadStatus::Ready => return None,
        };
        Some(Mark { icon, color, label, since: self.since() })
    }

    fn since(&self) -> Option<Timestamp> {
        match self.status {
            ThreadStatus::Preparing | ThreadStatus::Working => self.thread.working_since(),
            ThreadStatus::Waiting => self.thread.latest_run_completed_at,
            _ => None,
        }
    }

    fn has_mark(&self) -> bool {
        self.status != ThreadStatus::Ready || self.woke || self.unread
    }

    /// Rows that ask for nothing step back until the pointer is on them.
    pub fn recedes(&self) -> bool {
        match self.status {
            ThreadStatus::Preparing | ThreadStatus::Working | ThreadStatus::Waiting => true,
            ThreadStatus::Ready | ThreadStatus::Approval => !self.unread && !self.woke,
            _ => false,
        }
    }

    /// When the thread last did something, or settled.
    fn time(&self) -> Timestamp {
        let settled = self.thread.settled_at.filter(|_| self.thread.is_settled());
        settled.unwrap_or_else(|| self.thread.active_at())
    }

    pub fn ago(&self, app: &App) -> String {
        tr(app).ago_short(self.time().0, self.now.0)
    }

    pub fn duration(&self, app: &App, since: Timestamp) -> String {
        tr(app).working(self.now.0 - since.0)
    }

    pub fn wakes_in(&self, app: &App) -> Option<String> {
        let until = self.thread.snoozed_until.filter(|_| self.snoozed)?;
        Some(wake_label(&tr(app), until, self.now))
    }

    /// Changes exactly when the time on the row reads differently, with how long until it does.
    pub fn tick(&self) -> (i64, Option<i64>) {
        if let Some(until) = self.thread.snoozed_until.filter(|_| self.snoozed) {
            let left = wake_minutes(until, self.now);
            let shown = match left {
                ..60 => left,
                ..1440 => left.div_ceil(60) + 100,
                _ => left.div_ceil(1440) + 1000,
            };
            return (shown as i64, Some(MINUTE - self.now.0.rem_euclid(MINUTE)));
        }
        if let Some(since) = self.since() {
            let past = (self.now.0 - since.0).max(0);
            let unit = if past < MINUTE { SECOND } else { MINUTE };
            return (past / unit + if unit == MINUTE { 100 } else { 0 }, Some(unit - past % unit));
        }
        if self.has_mark() && !self.thread.is_settled() {
            return (0, None);
        }
        let at = self.time().0;
        let wait = next_ago_change(at, self.now.0);
        ((self.now.0 - at + wait) / MINUTE, Some(wait))
    }
}

/// How urgent a member is for the heading of a folded group, lowest first.
pub fn urgency(facts: &Facts) -> Option<u8> {
    Some(match facts.status {
        ThreadStatus::Input | ThreadStatus::Action => 0,
        ThreadStatus::Approval => 1,
        ThreadStatus::Request | ThreadStatus::Limited => 2,
        ThreadStatus::Failed => 3,
        ThreadStatus::Preparing | ThreadStatus::Working => 4,
        ThreadStatus::Waiting => 5,
        ThreadStatus::Ready if facts.unread => 6,
        ThreadStatus::Ready | ThreadStatus::Offline => return None,
    })
}
