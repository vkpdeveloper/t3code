//! Scheduled tasks as the server sends them, and the rules for a schedule.

use rune::LocalTime;
use serde::Deserialize;
use serde_json::Value;
use t3_core::App;
use t3_prefs::types::ModelSelection;
use t3_prefs::{now_ms, parse_time, tr};

use super::webhook;
use crate::common::t;

const MINUTE: i64 = 60_000;
pub const SHORTEST_INTERVAL: i64 = MINUTE;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Feed {
    pub tasks: Vec<Value>,
    /// The IANA zone fixed times run in. Older servers leave it out.
    pub time_zone: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Schedule {
    Interval {
        every_ms: i64,
    },
    FixedTime {
        time_of_day: String,
        #[serde(default)]
        weekdays: Option<Vec<u8>>,
    },
    Once {
        run_at: String,
    },
    Webhook(webhook::Settings),
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Workspace {
    Root,
    ExistingWorktree {
        worktree_path: String,
    },
    Worktree {
        base_ref: String,
        #[serde(default)]
        start_from_origin: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadMode {
    NewThread,
    Continue,
    FreshSession,
}

impl ThreadMode {
    pub const ALL: [Self; 3] = [Self::NewThread, Self::Continue, Self::FreshSession];

    pub fn id(self) -> &'static str {
        match self {
            Self::NewThread => "new_thread",
            Self::Continue => "continue",
            Self::FreshSession => "fresh_session",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub path: String,
    pub url: Option<String>,
    #[serde(default)]
    pub has_secret: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub enabled: bool,
    pub schedule: Schedule,
    pub project_id: String,
    pub thread_id: Option<String>,
    thread_mode: Option<ThreadMode>,
    /// `queue`, or `auto` to steer the turn that runs.
    send_mode: Option<String>,
    pub workspace_strategy: Workspace,
    pub model_selection: ModelSelection,
    pub runtime_mode: String,
    pub interaction_mode: String,
    /// The thread whose agent scheduled it.
    pub created_from: Option<Value>,
    pub next_run_at: Option<String>,
    last_run_status: String,
    pub last_run_error: Option<String>,
    #[serde(default)]
    last_run_queued: bool,
    #[serde(default)]
    last_run_in_progress: bool,
    pub gate_script: Option<String>,
    pub webhook: Option<Endpoint>,
    pub blocked_by_policy: Option<String>,
}

impl Task {
    pub fn thread_mode(&self) -> ThreadMode {
        let old =
            if self.thread_id.is_none() { ThreadMode::NewThread } else { ThreadMode::Continue };
        self.thread_mode.unwrap_or(old)
    }

    pub fn send_mode(&self) -> &str {
        self.send_mode.as_deref().unwrap_or("queue")
    }

    pub fn is_webhook(&self) -> bool {
        matches!(self.schedule, Schedule::Webhook(_))
    }

    /// The last run's state. A run the server accepted may still wait behind another turn.
    pub fn run_status(&self) -> &str {
        match &*self.last_run_status {
            "succeeded" if self.last_run_queued => "queued",
            "succeeded" if self.last_run_in_progress => "running",
            status => status,
        }
    }
}

/// `Ok("Every day")`, or `Err("2 hours 30 minutes")` to put after "Every".
fn interval_label(every_ms: i64, say: &dyn Fn(&str, i64) -> String) -> Result<String, String> {
    const UNITS: [(i64, &str, &str); 6] = [
        (7 * 24 * 60 * MINUTE, "Every week", "week"),
        (24 * 60 * MINUTE, "Every day", "day"),
        (60 * MINUTE, "Every hour", "hour"),
        (MINUTE, "Every minute", "minute"),
        (1000, "Every second", "second"),
        (1, "Every millisecond", "millisecond"),
    ];
    let mut left = every_ms;
    let mut parts = Vec::new();
    for (size, every, unit) in UNITS {
        let count = left / size;
        if count == 1 && every_ms == size {
            return Ok(say(every, 1));
        }
        if count > 0 {
            let source =
                format!("{{count, plural, one {{{{count}} {unit}}} other {{{{count}} {unit}s}}}}");
            parts.push(say(&source, count));
        }
        left %= size;
    }
    Err(parts.join(" "))
}

/// Sunday is 0, as on the wire.
pub fn weekday(app: &App, day: u8) -> String {
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    t(app, DAYS[usize::from(day % 7)], &[])
}

/// The server's zone in as few words as it takes.
pub fn zone(name: &str) -> &str {
    if matches!(name, "Etc/UTC" | "UTC" | "GMT") { "UTC" } else { name }
}

pub fn schedule_label(app: &App, schedule: &Schedule, time_zone: Option<&str>) -> String {
    let (time, weekdays) = match schedule {
        Schedule::Webhook(_) => return t(app, "On webhook", &[]),
        Schedule::Once { run_at } => {
            let at = parse_time(run_at).map(|at| tr(app).date_time(at));
            return t(app, "Once, {time}", &[("time", &at.unwrap_or_default())]);
        }
        Schedule::Interval { every_ms } => {
            let say =
                |source: &str, count: i64| t3_prefs::t(app, source, &[("count", count.into())]);
            let label = interval_label(*every_ms, &say);
            return label
                .unwrap_or_else(|units| t(app, "Every {duration}", &[("duration", &units)]));
        }
        Schedule::FixedTime { time_of_day, weekdays } => {
            (tr(app).time_of_day(time_of_day), weekdays)
        }
    };
    let mut days: Vec<u8> = weekdays.iter().flatten().copied().filter(|day| *day < 7).collect();
    days.sort_unstable();
    days.dedup();
    let zone = time_zone.map(zone).unwrap_or_default();
    let named: Vec<String> = days.iter().map(|day| weekday(app, *day)).collect();
    let named = named.join(", ");
    let source = match (&days[..], zone) {
        ([] | [_, _, _, _, _, _, _], "") => "Daily at {time}",
        ([] | [_, _, _, _, _, _, _], _) => "Daily at {time} {zone}",
        ([1, 2, 3, 4, 5], "") => "Weekdays at {time}",
        ([1, 2, 3, 4, 5], _) => "Weekdays at {time} {zone}",
        (_, "") => "{days} at {time}",
        _ => "{days} at {time} {zone}",
    };
    t(app, source, &[("days", &named), ("time", &time), ("zone", zone)])
}

/// "in 5m" for a time to come, "5m ago" for one that passed.
pub fn relative(app: &App, at: &str) -> String {
    let Some(at) = parse_time(at) else { return String::new() };
    let now = now_ms();
    if at <= now {
        return tr(app).ago(at, now);
    }
    match time_until(at - now) {
        (0, _) => t(app, "in under a minute", &[]),
        (count, unit) => {
            let source = format!("in {{count}}{unit}");
            t3_prefs::t(app, &source, &[("count", count.into())])
        }
    }
}

fn time_until(ms: i64) -> (i64, &'static str) {
    let minutes = (ms + MINUTE - 1) / MINUTE;
    let hours = (minutes + 30) / 60;
    match (minutes, hours) {
        (..2, _) => (0, "m"),
        (..60, _) => (minutes, "m"),
        (_, ..24) => (hours, "h"),
        _ => ((hours + 12) / 24, "d"),
    }
}

/// A date and time on a wall clock, without its zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wall {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

impl Wall {
    pub fn of(local: LocalTime) -> Self {
        let LocalTime { year, month, day, hour, minute, .. } = local;
        Self { year, month, day, hour, minute }
    }

    /// The instant this clock shows it in UTC.
    fn as_utc(self) -> i64 {
        // Days since 1970 of a proleptic Gregorian date, from Howard Hinnant's `days_from_civil`.
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let (era, month) = (year.div_euclid(400), i64::from(self.month));
        let year_of_era = year.rem_euclid(400);
        let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(self.day) - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        (days * 1440 + i64::from(self.hour * 60 + self.minute)) * MINUTE
    }

    /// When a clock in this machine's zone shows it, `None` in the gap where clocks go forward. In
    /// the hour that repeats when they go back, `saved` decides which one, else the first.
    pub fn instant(self, saved: Option<i64>, local: &dyn Fn(i64) -> LocalTime) -> Option<i64> {
        let (utc, day) = (self.as_utc(), 24 * 60 * MINUTE);
        let near = [saved, Some(utc - day), Some(utc + day)];
        let mut found =
            near.into_iter().flatten().map(|near| utc - i64::from(local(near).offset) * 1000);
        found.find(|at| Self::of(local(*at)) == self)
    }
}

/// The next full hour here, which a new one-time task starts from.
pub fn next_hour(now: i64) -> i64 {
    // Zones differ by quarters of an hour, so this finds a full one within the next hour.
    let quarter = 15 * MINUTE;
    let first = (now.div_euclid(quarter) + 1) * quarter;
    (0..8).map(|n| first + n * quarter).find(|at| LocalTime::at(*at).minute == 0).unwrap_or(first)
}

pub fn iso(at: i64) -> String {
    let LocalTime { year, month, day, hour, minute, second, .. } = LocalTime::at_offset(at, 0);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(source: &str, count: i64) -> String {
        let unit = source.split("one {{count} ").nth(1).and_then(|rest| rest.split('}').next());
        match unit {
            Some(unit) => format!("{count} {unit}{}", if count == 1 { "" } else { "s" }),
            None => source.to_owned(),
        }
    }

    #[test]
    fn an_interval_reads_in_its_largest_units() {
        assert_eq!(interval_label(60 * MINUTE, &say), Ok("Every hour".into()));
        assert_eq!(interval_label(150 * MINUTE, &say), Err("2 hours 30 minutes".into()));
        assert_eq!(interval_label(61_000, &say), Err("1 minute 1 second".into()));
    }

    #[test]
    fn a_time_to_come_rounds_the_way_the_list_shows_it() {
        assert_eq!(time_until(59_000).0, 0);
        assert_eq!(time_until(5 * MINUTE), (5, "m"));
        assert_eq!(time_until(90 * MINUTE), (2, "h"));
        assert_eq!(time_until(47 * 60 * MINUTE), (2, "d"));
    }

    /// Berlin in autumn 2026: UTC+2 until 25 October, 01:00 UTC, then UTC+1.
    fn berlin(at: i64) -> LocalTime {
        let summer = at < parse_time("2026-10-25T01:00:00Z").unwrap();
        LocalTime::at_offset(at, if summer { 7200 } else { 3600 })
    }

    #[test]
    fn a_repeated_hour_keeps_the_one_that_was_saved() {
        let wall = Wall { year: 2026, month: 10, day: 25, hour: 2, minute: 30 };
        let second = parse_time("2026-10-25T01:30:00Z").unwrap();
        assert_eq!(wall.instant(None, &berlin).map(iso).unwrap(), "2026-10-25T00:30:00.000Z");
        assert_eq!(wall.instant(Some(second), &berlin), Some(second));
    }

    #[test]
    fn a_skipped_hour_has_no_instant() {
        // Clocks jump from 02:00 to 03:00 on 29 March 2026, 01:00 UTC.
        let spring = |at| {
            let summer = at >= parse_time("2026-03-29T01:00:00Z").unwrap();
            LocalTime::at_offset(at, if summer { 7200 } else { 3600 })
        };
        let wall = Wall { year: 2026, month: 3, day: 29, hour: 2, minute: 30 };
        assert_eq!(wall.instant(None, &spring), None);
        let later = Wall { hour: 3, ..wall };
        assert_eq!(later.instant(None, &spring).map(iso).unwrap(), "2026-03-29T01:30:00.000Z");
    }

    #[test]
    fn a_task_the_server_sends_is_read() {
        let task: Task = serde_json::from_value(serde_json::json!({
            "id": "t", "title": "T", "prompt": "P", "enabled": true,
            "schedule": {"type": "fixed_time", "timeOfDay": "9:05", "weekdays": [1]},
            "projectId": "p", "threadId": "a", "sendMode": "queue",
            "workspaceStrategy": {"type": "worktree", "baseRef": "main"},
            "modelSelection": {"instanceId": "codex", "model": "m"},
            "runtimeMode": "full-access", "interactionMode": "default",
            "nextRunAt": null, "lastRunAt": null, "lastRunStatus": "succeeded",
            "lastRunError": null, "lastRunQueued": true, "runCount": 1,
        }))
        .unwrap();
        assert_eq!(task.thread_mode(), ThreadMode::Continue);
        assert_eq!(task.run_status(), "queued");
        assert!(!task.is_webhook());
    }
}
