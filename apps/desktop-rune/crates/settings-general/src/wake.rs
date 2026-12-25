//! When a snooze choice wakes a thread, and how menus name it. `t3-header` has the same rules for
//! its menu.

use rune::LocalTime;
use t3_core::App;
use t3_prefs::server::{SnoozeDay, SnoozePreset};
use t3_prefs::{t, tr};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60;

/// A time of day here, `ahead` days after the day of `now`. None where the clocks skip it.
fn local_time(now: i64, ahead: i64, hour: u32, minute: u32) -> Option<i64> {
    let from = LocalTime::at(now);
    let midnight = (now + i64::from(from.offset) * 1000).div_euclid(DAY * MINUTE) * DAY * MINUTE;
    let wall = midnight + (ahead * DAY + i64::from(hour * 60 + minute)) * MINUTE;
    let fits = |offset: i32| {
        let at = wall - i64::from(offset) * 1000;
        let shown = LocalTime::at(at);
        (shown.hour == hour && shown.minute == minute).then_some(at)
    };
    let guess = LocalTime::at(wall - i64::from(from.offset) * 1000).offset;
    fits(guess).or_else(|| fits(from.offset))
}

fn weekday(now: i64) -> i64 {
    // 1 January 1970 was a Thursday. Sunday is 0.
    let local = now + i64::from(LocalTime::at(now).offset) * 1000;
    (local.div_euclid(DAY * MINUTE) + 4).rem_euclid(7)
}

fn days_ahead(day: SnoozeDay, today: i64) -> i64 {
    let wanted = match day {
        SnoozeDay::Today => return 0,
        SnoozeDay::Tomorrow => return 1,
        SnoozeDay::Sunday => 0,
        SnoozeDay::Monday => 1,
        SnoozeDay::Tuesday => 2,
        SnoozeDay::Wednesday => 3,
        SnoozeDay::Thursday => 4,
        SnoozeDay::Friday => 5,
        SnoozeDay::Saturday => 6,
    };
    match (wanted - today).rem_euclid(7) {
        0 => 7,
        ahead => ahead,
    }
}

pub fn at(preset: &SnoozePreset, now: i64) -> Option<i64> {
    let at = match preset {
        SnoozePreset::After { minutes } => now + i64::from(*minutes) * MINUTE,
        SnoozePreset::At { day, time } => {
            let (hour, minute) = time.split_once(':')?;
            let ahead = days_ahead(*day, weekday(now));
            local_time(now, ahead, hour.parse().ok()?, minute.parse().ok()?)?
        }
    };
    (at > now).then_some(at)
}

/// The menu's words for a choice that wakes at `at`: its name and the time.
pub fn words(app: &App, preset: &SnoozePreset, at: i64, now: i64) -> (String, String) {
    let (label, names_day) = label(app, preset, now);
    let tr = tr(app);
    let when = if names_day { tr.time(at) } else { tr.upcoming(at, now) };
    (label, when)
}

/// The words for a choice, and whether they already say which day it is.
fn label(app: &App, preset: &SnoozePreset, now: i64) -> (String, bool) {
    let count = |unit: i64, minutes: i64| [("count", (minutes / unit).into())];
    match preset {
        SnoozePreset::After { minutes } => {
            let minutes = i64::from(*minutes);
            let label = if minutes % DAY == 0 {
                let days = "{count, plural, one {In {count} day} other {In {count} days}}";
                t(app, days, &count(DAY, minutes))
            } else if minutes % 60 == 0 {
                let hours = "{count, plural, one {In {count} hour} other {In {count} hours}}";
                t(app, hours, &count(60, minutes))
            } else {
                let few = "{count, plural, one {In {count} minute} other {In {count} minutes}}";
                t(app, few, &count(1, minutes))
            };
            (label, false)
        }
        SnoozePreset::At { day, time } => {
            let ahead = days_ahead(*day, weekday(now));
            let words = match (ahead, day) {
                (0, _) => match time.get(..2).and_then(|hour| hour.parse().ok()) {
                    Some(0..12) => "This morning",
                    Some(12..17) => "This afternoon",
                    _ => "This evening",
                },
                (1, _) => "Tomorrow",
                (_, SnoozeDay::Monday) => return (t(app, "Next week", &[]), false),
                (7, SnoozeDay::Tuesday) => "Next Tuesday",
                (7, SnoozeDay::Wednesday) => "Next Wednesday",
                (7, SnoozeDay::Thursday) => "Next Thursday",
                (7, SnoozeDay::Friday) => "Next Friday",
                (7, SnoozeDay::Saturday) => "Next Saturday",
                (7, _) => "Next Sunday",
                (_, SnoozeDay::Tuesday) => "Tuesday",
                (_, SnoozeDay::Wednesday) => "Wednesday",
                (_, SnoozeDay::Thursday) => "Thursday",
                (_, SnoozeDay::Friday) => "Friday",
                (_, SnoozeDay::Saturday) => "Saturday",
                (..) => "Sunday",
            };
            (t(app, words, &[]), true)
        }
    }
}
