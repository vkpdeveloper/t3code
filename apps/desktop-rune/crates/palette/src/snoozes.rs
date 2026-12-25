//! The times a thread can be snoozed until, from the server's settings.

use rune::LocalTime;
use t3_core::App;
use t3_prefs::server::{self, SnoozeDay, SnoozePreset};
use t3_prefs::{now_ms, t, tr};
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

pub struct Choice {
    pub label: String,
    pub when: String,
    pub until: Timestamp,
}

/// The moment `days` from today that a clock on the wall says `minutes` past midnight.
fn wall_time(now: i64, days: i64, minutes: i64) -> i64 {
    let local = LocalTime::at(now);
    let since_midnight =
        i64::from(local.hour * 3600 + local.minute * 60 + local.second) * 1000 + now % 1000;
    let guess = now - since_midnight + days * DAY + minutes * MINUTE;
    // The clocks may change in between.
    guess + i64::from(local.offset - LocalTime::at(guess).offset) * 1000
}

/// 0 is Sunday.
fn weekday(now: i64) -> i64 {
    let days = (now + i64::from(LocalTime::at(now).offset) * 1000).div_euclid(DAY);
    (days + 4).rem_euclid(7)
}

fn duration(app: &App, minutes: u32) -> String {
    let (one, many, count) = match minutes {
        m if m % (24 * 60) == 0 => ("In {count} day", "In {count} days", m / (24 * 60)),
        m if m % 60 == 0 => ("In {count} hour", "In {count} hours", m / 60),
        m => ("In {count} minute", "In {count} minutes", m),
    };
    t(app, if count == 1 { one } else { many }, &[("count", i64::from(count).into())])
}

const DAYS: [(&str, &str); 7] = [
    ("Sunday", "Next Sunday"),
    ("Monday", "Next Monday"),
    ("Tuesday", "Next Tuesday"),
    ("Wednesday", "Next Wednesday"),
    ("Thursday", "Next Thursday"),
    ("Friday", "Next Friday"),
    ("Saturday", "Next Saturday"),
];

fn day_index(day: SnoozeDay) -> Option<i64> {
    match day {
        SnoozeDay::Today | SnoozeDay::Tomorrow => None,
        SnoozeDay::Sunday => Some(0),
        SnoozeDay::Monday => Some(1),
        SnoozeDay::Tuesday => Some(2),
        SnoozeDay::Wednesday => Some(3),
        SnoozeDay::Thursday => Some(4),
        SnoozeDay::Friday => Some(5),
        SnoozeDay::Saturday => Some(6),
    }
}

fn at(app: &App, now: i64, day: SnoozeDay, time: &str) -> Option<(String, i64)> {
    let (hour, minute) = time.split_once(':')?;
    let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    let ahead = match day_index(day) {
        Some(index) => match (index - weekday(now)).rem_euclid(7) {
            0 => 7,
            days => days,
        },
        None => i64::from(day == SnoozeDay::Tomorrow),
    };
    let until = wall_time(now, ahead, hour * 60 + minute);
    if until <= now {
        return None;
    }
    let label = match (ahead, day_index(day)) {
        (0, _) if hour < 12 => "This morning",
        (0, _) if hour < 17 => "This afternoon",
        (0, _) => "This evening",
        (1, _) => "Tomorrow",
        (_, Some(1)) => "Next week",
        (7, Some(index)) => DAYS[index as usize].1,
        (_, Some(index)) => DAYS[index as usize].0,
        _ => return None,
    };
    Some((t(app, label, &[]), until))
}

/// Soonest first.
pub fn choices(app: &App, environment: &str) -> Vec<Choice> {
    let now = now_ms();
    let presets = &server::settings(app, environment).snooze_presets;
    let mut choices: Vec<(String, i64)> = presets
        .iter()
        .filter_map(|preset| match preset {
            SnoozePreset::After { minutes } => {
                Some((duration(app, *minutes), now + i64::from(*minutes) * MINUTE))
            }
            SnoozePreset::At { day, time } => at(app, now, *day, time),
        })
        .collect();
    choices.sort_by_key(|(_, until)| *until);
    choices.dedup_by_key(|(_, until)| *until / MINUTE);
    let shown = |(label, until): (String, i64)| Choice {
        label,
        when: tr(app).day_time(until, now),
        until: Timestamp(until),
    };
    choices.into_iter().map(shown).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_time_reads_as_asked_on_the_right_day() {
        let now = 1_766_650_000_000;
        let morning = LocalTime::at(wall_time(now, 1, 9 * 60));
        assert_eq!((morning.hour, morning.minute, morning.second), (9, 0, 0));
        let gap = weekday(wall_time(now, 3, 60)) - weekday(now);
        assert_eq!(gap.rem_euclid(7), 3);
        assert_eq!(weekday(1_766_664_000_000), 4, "25 December 2025 is a Thursday");
    }
}
