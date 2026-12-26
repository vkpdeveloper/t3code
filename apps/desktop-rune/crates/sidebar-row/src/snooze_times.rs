//! When a snoozed thread comes back: the choices a menu offers and the local clock maths.

use rune::LocalTime;
use rune_i18n::NameWidth;
use t3_prefs::server::{SnoozeDay, SnoozePreset};
use t3_prefs::{Translator, tr};
use t3_store::Timestamp;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// What the server stores for a thread that stays away until someone wakes it.
pub const INDEFINITE: &str = "9999-12-31T23:59:59.000Z";

/// Seconds east of UTC at an instant. Passed in, so tests can pick a place.
type Offset<'a> = &'a dyn Fn(i64) -> i64;

pub fn local_offset(at: i64) -> i64 {
    LocalTime::at(at).offset.into()
}

/// A choice in the snooze menu.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    /// The wake time, or its day too when the label does not name it. Empty for no end.
    pub when: String,
    pub until: Timestamp,
    /// Set for a duration, which counts from the moment it is picked.
    minutes: Option<u32>,
}

impl Choice {
    /// `None` once a set time has passed, which happens in a menu left open.
    pub fn until_from(&self, now: Timestamp) -> Option<Timestamp> {
        let until = self.minutes.map_or(self.until, |minutes| after(now, minutes));
        (until > now).then_some(until)
    }
}

fn after(now: Timestamp, minutes: u32) -> Timestamp {
    now.plus(i64::from(minutes) * MINUTE)
}

/// Days since 1970 on the local calendar. Day 0 was a Thursday.
fn local_day(at: i64, offset: Offset) -> i64 {
    (at + offset(at) * 1000).div_euclid(DAY)
}

/// The instant a local clock shows `minute` of `day`. `None` when the clocks skip over it.
fn instant(day: i64, minute: i64, now: i64, offset: Offset) -> Option<i64> {
    let shown = day * DAY + minute * MINUTE;
    // An hour repeated in autumn has two instants; the first counts until it passes.
    let mut found = [-DAY, DAY].map(|away| shown - offset(shown + away) * 1000);
    found.sort_unstable();
    let real = |at: &i64| at + offset(*at) * 1000 == shown;
    let real = found.into_iter().filter(real);
    real.clone().find(|at| *at > now).or_else(|| real.clone().next())
}

fn clock_minutes(time: &str) -> Option<i64> {
    let (hour, minute) = time.split_once(':')?;
    Some(hour.parse::<i64>().ok()? * 60 + minute.parse::<i64>().ok()?)
}

fn days_ahead(day: SnoozeDay, today: i64) -> i64 {
    let weekday = match day {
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
    match (weekday - (today + 4)).rem_euclid(7) {
        0 => 7,
        days => days,
    }
}

/// Labels follow the real gap, so a Monday option on a Sunday reads "Tomorrow".
fn day_label(tr: &Translator, day: SnoozeDay, ahead: i64, minute: i64) -> String {
    let next = ahead == 7;
    let text = match (ahead, day) {
        (0, _) if minute < 12 * 60 => "This morning",
        (0, _) if minute < 17 * 60 => "This afternoon",
        (0, _) => "This evening",
        (1, _) => "Tomorrow",
        (_, SnoozeDay::Monday) => "Next week",
        (_, SnoozeDay::Tuesday) => ["Tuesday", "Next Tuesday"][usize::from(next)],
        (_, SnoozeDay::Wednesday) => ["Wednesday", "Next Wednesday"][usize::from(next)],
        (_, SnoozeDay::Thursday) => ["Thursday", "Next Thursday"][usize::from(next)],
        (_, SnoozeDay::Friday) => ["Friday", "Next Friday"][usize::from(next)],
        (_, SnoozeDay::Saturday) => ["Saturday", "Next Saturday"][usize::from(next)],
        (_, SnoozeDay::Sunday) => ["Sunday", "Next Sunday"][usize::from(next)],
        (_, SnoozeDay::Today | SnoozeDay::Tomorrow) => return String::new(),
    };
    tr.t(text, &[])
}

fn duration_label(tr: &Translator, minutes: u32) -> String {
    let (count, text) = match minutes {
        m if m % 1440 == 0 => {
            (m / 1440, "{count, plural, one {In {count} day} other {In {count} days}}")
        }
        m if m % 60 == 0 => {
            (m / 60, "{count, plural, one {In {count} hour} other {In {count} hours}}")
        }
        m => (m, "{count, plural, one {In {count} minute} other {In {count} minutes}}"),
    };
    tr.t(text, &[("count", i64::from(count).into())])
}

/// The menu's choices, soonest first, ending with no end at all.
pub fn choices(app: &t3_core::App, environment: &str, now: Timestamp) -> Vec<Choice> {
    let presets = &t3_prefs::server::settings(app, environment).snooze_presets;
    choices_from(&tr(app), presets, now, &local_offset)
}

fn choices_from(
    tr: &Translator,
    presets: &[SnoozePreset],
    now: Timestamp,
    offset: Offset,
) -> Vec<Choice> {
    let mut choices: Vec<Choice> =
        presets.iter().filter_map(|preset| choice(tr, preset, now, offset)).collect();
    // By minute, so a duration and a set time that land together count as one.
    choices.sort_by_key(|choice| choice.until.0 / MINUTE);
    choices.dedup_by_key(|choice| choice.until.0 / MINUTE);
    if let Some(until) = Timestamp::parse(INDEFINITE) {
        let label = tr.t_in("snooze until woken by hand", "Indefinitely", &[]);
        choices.push(Choice { label, when: String::new(), until, minutes: None });
    }
    choices
}

fn choice(
    tr: &Translator,
    preset: &SnoozePreset,
    now: Timestamp,
    offset: Offset,
) -> Option<Choice> {
    let today = local_day(now.0, offset);
    let (label, until, minutes, names_day) = match preset {
        SnoozePreset::After { minutes } => {
            (duration_label(tr, *minutes), after(now, *minutes), Some(*minutes), false)
        }
        SnoozePreset::At { day, time } => {
            let ahead = days_ahead(*day, today);
            let minute = clock_minutes(time)?;
            let until = instant(today + ahead, minute, now.0, offset).filter(|at| *at > now.0)?;
            let names_day = ahead <= 1 || *day != SnoozeDay::Monday;
            (day_label(tr, *day, ahead, minute), Timestamp(until), None, names_day)
        }
    };
    let time = tr.time(until.0);
    let day = local_day(until.0, offset);
    let when = if names_day || day == today {
        time
    } else if day - today < 7 {
        let names = tr.formats().weekday_names(NameWidth::Abbreviated);
        format!("{} {time}", names[(day + 4).rem_euclid(7) as usize])
    } else {
        format!("{} {time}", tr.day_and_month(until.0))
    };
    Some(Choice { label, when, until, minutes })
}

/// How long a snoozed row still sleeps: `45m`, `3h`, `2d`, or a sign for no end.
pub fn wake_label(tr: &Translator, until: Timestamp, now: Timestamp) -> String {
    if Timestamp::parse(INDEFINITE) == Some(until) {
        return "∞".into();
    }
    if until <= now {
        return tr.t_in("relative time", "now", &[]);
    }
    let minutes = wake_minutes(until, now);
    let (context, text, count) = match minutes {
        ..60 => ("minutes, abbreviated", "{count}m", minutes),
        60..1440 => ("hours, abbreviated", "{count}h", minutes.div_ceil(60)),
        _ => ("days, abbreviated", "{count}d", minutes.div_ceil(1440)),
    };
    tr.t_in(context, text, &[("count", (count as i64).into())])
}

/// Whole clock minutes left, so every row that wakes at the same time says the same.
pub fn wake_minutes(until: Timestamp, now: Timestamp) -> u64 {
    (until.0 / MINUTE - now.0 / MINUTE).max(1) as u64
}

/// What the custom snooze dialog holds.
pub enum Custom<'a> {
    Date { year: i32, month: u8, day: u8, minute: i64 },
    Duration { amount: &'a str, unit: i64 },
}

impl Custom<'_> {
    pub fn until(&self, now: Timestamp, offset: Offset) -> Option<Timestamp> {
        let at = match self {
            Custom::Date { year, month, day, minute } => {
                let midnight =
                    Timestamp::parse(&format!("{year:04}-{month:02}-{day:02}T00:00:00Z"));
                instant(midnight?.0.div_euclid(DAY), *minute, now.0, offset)?
            }
            Custom::Duration { amount, unit } => {
                let amount: f64 = amount.trim().replace(',', ".").parse().ok()?;
                let ms = Some(amount * (unit * MINUTE) as f64).filter(|ms| ms.is_finite())?;
                now.0.checked_add(ms as i64)?
            }
        };
        let last = Timestamp::parse(INDEFINITE)?.0;
        (at > now.0 && at < last).then_some(Timestamp(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> Timestamp {
        Timestamp::parse(iso).unwrap()
    }

    /// Berlin in 2026: summer time from March 29th to October 25th, both at 01:00 UTC.
    fn berlin(ms: i64) -> i64 {
        let summer = at("2026-03-29T01:00:00Z").0..at("2026-10-25T01:00:00Z").0;
        if summer.contains(&ms) { 7200 } else { 3600 }
    }

    fn on(date: (i32, u8, u8), time: &str) -> Custom<'static> {
        let (year, month, day) = date;
        Custom::Date { year, month, day, minute: clock_minutes(time).unwrap() }
    }

    #[test]
    fn a_date_is_read_on_the_local_clock() {
        let now = at("2026-03-28T12:00:00Z");
        let until = |date, time| on(date, time).until(now, &berlin);
        assert_eq!(until((2026, 3, 28), "14:00"), Some(at("2026-03-28T13:00:00Z")));
        assert_eq!(until((2026, 3, 30), "14:00"), Some(at("2026-03-30T12:00:00Z")));
        // Clocks jump from 02:00 to 03:00.
        assert_eq!(until((2026, 3, 29), "02:30"), None);
        assert_eq!(until((2026, 3, 28), "12:00"), None);
    }

    #[test]
    fn a_repeated_hour_means_its_first_pass_until_that_is_over() {
        let ask = on((2026, 10, 25), "02:30");
        let until = |now| ask.until(at(now), &berlin);
        assert_eq!(until("2026-10-24T12:00:00Z"), Some(at("2026-10-25T00:30:00Z")));
        assert_eq!(until("2026-10-25T00:45:00Z"), Some(at("2026-10-25T01:30:00Z")));
    }

    #[test]
    fn a_duration_takes_a_decimal_comma() {
        let now = Timestamp(0);
        let until = |amount| Custom::Duration { amount, unit: 60 }.until(now, &berlin);
        assert_eq!(until("1,5"), Some(Timestamp(90 * MINUTE)));
        assert_eq!(until("0"), None);
        assert_eq!(until("inf"), None);
        assert_eq!(until("soon"), None);
    }

    #[test]
    fn choices_are_sorted_merged_and_named_by_the_real_gap() {
        let preset = |day, time: &str| SnoozePreset::At { day, time: time.into() };
        let presets = [
            preset(SnoozeDay::Monday, "09:00"),
            preset(SnoozeDay::Today, "08:00"),
            preset(SnoozeDay::Tomorrow, "09:00"),
            SnoozePreset::After { minutes: 60 },
            preset(SnoozeDay::Sunday, "09:00"),
        ];
        // A Sunday.
        let now = at("2026-06-07T10:00:00Z");
        let translator = Translator::load("en", Default::default());
        let labels: Vec<_> = choices_from(&translator, &presets, now, &berlin)
            .into_iter()
            .map(|choice| choice.label)
            .collect();
        assert_eq!(labels, ["In 1 hour", "Tomorrow", "Next Sunday", "Indefinitely"]);
    }

    #[test]
    fn wake_labels_round_up() {
        let translator = Translator::load("en", Default::default());
        let now = at("2026-06-07T10:00:30Z");
        let label = |until| wake_label(&translator, at(until), now);
        assert_eq!(label("2026-06-07T10:01:00Z"), "1m");
        assert_eq!(label("2026-06-07T12:01:00Z"), "3h");
        assert_eq!(label("2026-06-09T12:00:00Z"), "3d");
        assert_eq!(label(INDEFINITE), "∞");
    }
}
