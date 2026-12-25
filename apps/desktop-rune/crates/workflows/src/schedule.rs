//! When an automation runs: the schedule itself, how it reads, and when it is next due.

use std::collections::BTreeSet;

use rune::LocalTime;
use rune_i18n::{CivilDateTime, Disambiguation, IanaTimeZone, NameWidth};
use serde::{Deserialize, Serialize};
use t3_prefs::{Translator, parse_time};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", rename_all_fields = "camelCase")]
pub enum Schedule {
    Interval {
        every_ms: i64,
    },
    FixedTime {
        time_of_day: String,
        /// 0 is Sunday. None or empty means every day.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weekdays: Option<Vec<u8>>,
    },
    Once {
        run_at: String,
    },
    Webhook(WebhookSchedule),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WebhookSchedule {
    pub signature: Option<Signature>,
    pub max_delivery_age_minutes: Option<i64>,
    pub dedupe: Option<Dedupe>,
    pub filters: Option<Vec<Filter>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signature {
    pub header: String,
    pub encoding: String,
    pub prefix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Dedupe {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replay_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coalesce_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub coalesce_window_seconds: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Filter {
    Equals { path: String, value: String },
    NotEquals { path: String, value: String },
    In { path: String, value: Vec<String> },
    StartsWith { path: String, value: String },
    Exists { path: String },
}

impl Schedule {
    pub fn is_webhook(&self) -> bool {
        matches!(self, Self::Webhook(_))
    }

    /// The next run after `from`, or None when nothing is due by the clock. `zone` is the server's.
    /// `due` is when an interval was due last, so a late run does not shift the ones after it.
    pub fn next_run(&self, from: i64, zone: &IanaTimeZone, due: Option<i64>) -> Option<i64> {
        match self {
            Self::Webhook(_) => None,
            Self::Once { run_at } => parse_time(run_at).filter(|at| *at > from),
            Self::Interval { every_ms } => {
                let every = (*every_ms).max(MINUTE);
                Some(match due {
                    None => from + every,
                    Some(due) if from < due => due,
                    Some(due) => from + (every - (from - due) % every),
                })
            }
            Self::FixedTime { time_of_day, weekdays } => {
                let (hour, minute) = parse_time_of_day(time_of_day)?;
                let today = zone.to_local_ms(from).ok()?;
                let today = CivilDateTime::new(today.year, today.month, today.day, 0, 0, 0).ok()?;
                let midnight = today.to_unix_secs().ok()?;
                (-1..=7).find_map(|offset| {
                    let day = CivilDateTime::from_unix_secs(midnight + offset * 86_400).ok()?;
                    let weekday = weekday(midnight.div_euclid(86_400) + offset);
                    let picked = weekdays.as_deref().unwrap_or_default();
                    if !picked.is_empty() && !picked.contains(&weekday) {
                        return None;
                    }
                    let at =
                        CivilDateTime::new(day.year, day.month, day.day, hour, minute, 0).ok()?;
                    let at = zone.to_epoch_ms(at, Disambiguation::Compatible).ok()?;
                    (at > from).then_some(at)
                })
            }
        }
    }

    /// "Weekdays at 9:00 AM PST". `run_at` picks the zone's name in summer or winter.
    pub fn label(&self, tr: &Translator, zone: Option<&str>, run_at: Option<i64>) -> String {
        let (time_of_day, weekdays) = match self {
            Self::Webhook(_) => return tr.t("On webhook", &[]),
            Self::Once { run_at } => {
                let time = parse_time(run_at).map_or_else(|| run_at.clone(), |at| tr.date_time(at));
                return tr.t("Once, {time}", &[("time", time.into())]);
            }
            Self::Interval { every_ms } => return interval_label(tr, *every_ms),
            Self::FixedTime { time_of_day, weekdays } => (time_of_day, weekdays),
        };
        let days: BTreeSet<u8> =
            weekdays.iter().flatten().copied().filter(|day| *day <= 6).collect();
        let time = tr.time_of_day(time_of_day);
        let zone = zone.and_then(|zone| zone_label(zone, run_at));
        let mut args = vec![("time", time.into())];
        let zoned = zone.is_some();
        args.extend(zone.map(|zone| ("zone", zone.into())));
        let text = match (days.len(), zoned) {
            (0 | 7, false) => "Daily at {time}",
            (0 | 7, true) => "Daily at {time} {zone}",
            (5, false) if days.iter().all(|day| (1..=5).contains(day)) => "Weekdays at {time}",
            (5, true) if days.iter().all(|day| (1..=5).contains(day)) => {
                "Weekdays at {time} {zone}"
            }
            _ => {
                let names: Vec<_> = days.iter().map(|day| weekday_label(tr, *day)).collect();
                args.push(("days", names.join(", ").into()));
                if zoned { "{days} at {time} {zone}" } else { "{days} at {time}" }
            }
        };
        tr.t(text, &args)
    }
}

/// `9:05` and `09:05`, from 0:00 to 23:59.
pub fn parse_time_of_day(text: &str) -> Option<(u8, u8)> {
    let (hour, minute) = text.trim().split_once(':')?;
    let digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !digits(hour) || !digits(minute) {
        return None;
    }
    let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

/// 0 is Sunday; day 0 of the epoch was a Thursday.
fn weekday(days: i64) -> u8 {
    (days + 4).rem_euclid(7) as u8
}

pub fn weekday_label(tr: &Translator, day: u8) -> String {
    tr.formats().weekday_names(NameWidth::Abbreviated)[usize::from(day % 7)].clone()
}

/// "Every day", "Every 2 hours 30 minutes".
fn interval_label(tr: &Translator, every_ms: i64) -> String {
    let units = [
        (7 * DAY, "Every week", "{count, plural, one {{count} week} other {{count} weeks}}"),
        (DAY, "Every day", "{count, plural, one {{count} day} other {{count} days}}"),
        (HOUR, "Every hour", "{count, plural, one {{count} hour} other {{count} hours}}"),
        (MINUTE, "Every minute", "{count, plural, one {{count} minute} other {{count} minutes}}"),
        (1_000, "Every second", "{count, plural, one {{count} second} other {{count} seconds}}"),
        (
            1,
            "Every millisecond",
            "{count, plural, one {{count} millisecond} other {{count} milliseconds}}",
        ),
    ];
    let mut left = every_ms;
    let mut parts = Vec::new();
    for (size, every, amount) in units {
        if every_ms == size {
            return tr.t(every, &[]);
        }
        let count = left / size;
        if count > 0 {
            parts.push(tr.t(amount, &[("count", count.into())]));
            left %= size;
        }
    }
    tr.t("Every {duration}", &[("duration", parts.join(" ").into())])
}

/// The short name of the zone a fixed time is in: `PT`, or `PST` and `PDT` for a given run.
/// Zones English has no short name for read as their offset, as in the web app.
pub fn zone_label(id: &str, run_at: Option<i64>) -> Option<String> {
    if matches!(id, "UTC" | "Etc/UTC" | "GMT") {
        return Some("UTC".into());
    }
    let zone = IanaTimeZone::parse(id).ok()?;
    let offset = zone.offset_secs_at_ms(run_at.unwrap_or_else(t3_prefs::now_ms)).ok()?;
    // Generic, winter and summer names, and the winter offset in hours.
    let named = match id {
        "America/New_York" | "America/Toronto" | "America/Detroit" | "US/Eastern" => {
            Some(("ET", "EST", "EDT", -5))
        }
        "America/Chicago" | "America/Winnipeg" | "US/Central" => Some(("CT", "CST", "CDT", -6)),
        "America/Denver" | "America/Boise" | "America/Edmonton" | "US/Mountain" => {
            Some(("MT", "MST", "MDT", -7))
        }
        "America/Phoenix" => Some(("MST", "MST", "MST", -7)),
        "America/Los_Angeles" | "America/Vancouver" | "US/Pacific" => {
            Some(("PT", "PST", "PDT", -8))
        }
        "America/Anchorage" => Some(("AKT", "AKST", "AKDT", -9)),
        "Pacific/Honolulu" => Some(("HST", "HST", "HST", -10)),
        _ => None,
    };
    if let Some((generic, winter, summer, hours)) = named {
        let name = match run_at {
            None => generic,
            Some(_) if offset == hours * 3600 => winter,
            Some(_) => summer,
        };
        return Some(name.into());
    }
    let (sign, minutes) = (if offset < 0 { '-' } else { '+' }, offset.abs() / 60);
    Some(match (minutes / 60, minutes % 60) {
        (0, 0) => "GMT".into(),
        (hours, 0) => format!("GMT{sign}{hours}"),
        (hours, minutes) => format!("GMT{sign}{hours}:{minutes:02}"),
    })
}

/// "in 12m" for a run still to come, "5m ago" for one that is late.
pub fn relative_run(tr: &Translator, at: Option<i64>, now: i64) -> String {
    let Some(at) = at else {
        return tr.t("Not scheduled", &[]);
    };
    if at <= now {
        return tr.ago(at, now);
    }
    let minutes = (at - now + MINUTE - 1) / MINUTE;
    let hours = (minutes + 30) / 60;
    match minutes {
        ..2 => tr.t("in under a minute", &[]),
        2..60 => tr.t("in {minutes}m", &[("minutes", minutes.into())]),
        _ if hours < 24 => tr.t("in {hours}h", &[("hours", hours.into())]),
        _ => tr.t("in {days}d", &[("days", ((hours + 12) / 24).into())]),
    }
}

/// The wall clock here, to the minute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl WallTime {
    pub fn at(ms: i64) -> Self {
        Self::of(LocalTime::at(ms))
    }

    fn of(time: LocalTime) -> Self {
        Self {
            year: time.year,
            month: time.month as u8,
            day: time.day as u8,
            hour: time.hour as u8,
            minute: time.minute as u8,
        }
    }

    /// The moment this clock shows the time, in the zone `offset_at` describes. When clocks go back
    /// it shows it twice: `like` keeps that moment's offset, otherwise the first one counts. None
    /// for a time the clocks skip.
    fn resolve(self, like: Option<i64>, offset_at: impl Fn(i64) -> i32) -> Option<i64> {
        let utc =
            CivilDateTime::new(self.year, self.month, self.day, self.hour, self.minute, 0).ok()?;
        let utc = utc.to_unix_secs().ok()? * 1000;
        let offsets = like.into_iter().chain([utc - DAY, utc + DAY]).map(&offset_at);
        let moments = offsets.map(|offset| utc - i64::from(offset) * 1000);
        let mut shown =
            moments.filter(|at| Self::of(LocalTime::at_offset(*at, offset_at(*at))) == self);
        shown.next()
    }

    pub fn moment(self, like: Option<i64>) -> Option<i64> {
        self.resolve(like, |at| LocalTime::at(at).offset)
    }
}

/// The next full hour on the clock here.
pub fn next_hour(now: i64) -> i64 {
    // Quarter hours are full hours somewhere, and clock changes land on them.
    let quarter = 15 * MINUTE;
    let first = (now.div_euclid(quarter) + 1) * quarter;
    let mut candidates = (0..12).map(|step| first + step * quarter);
    candidates.find(|at| LocalTime::at(*at).minute == 0).unwrap_or(now + HOUR)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> i64 {
        parse_time(iso).unwrap()
    }

    fn zone(id: &str) -> IanaTimeZone {
        IanaTimeZone::parse(id).unwrap()
    }

    fn fixed(time: &str, weekdays: &[u8]) -> Schedule {
        let weekdays = (!weekdays.is_empty()).then(|| weekdays.to_vec());
        Schedule::FixedTime { time_of_day: time.into(), weekdays }
    }

    fn english() -> Translator {
        Translator::load("en", Default::default())
    }

    #[test]
    fn fixed_times_follow_the_servers_calendar() {
        let next = |schedule: &Schedule, from: &str, id: &str| {
            schedule.next_run(at(from), &zone(id), None).unwrap()
        };
        let weekdays = fixed("09:00", &[1, 2, 3, 4, 5]);
        let friday = next(&weekdays, "2026-07-03T10:00:00-07:00", "America/Los_Angeles");
        assert_eq!(friday, at("2026-07-06T09:00:00-07:00"));
        let saturday = next(&fixed("9:00", &[6]), "2026-03-28T01:30:00Z", "America/Nuuk");
        assert_eq!(saturday, at("2026-03-28T11:00:00Z"));
        assert_eq!(fixed("25:00", &[]).next_run(0, &zone("UTC"), None), None);
    }

    #[test]
    fn a_repeated_hour_runs_once() {
        let schedule = fixed("01:30", &[0]);
        for (from, due) in [
            ("2026-11-01T05:00:00Z", "2026-11-01T05:30:00Z"),
            ("2026-11-01T05:31:00Z", "2026-11-08T06:30:00Z"),
            ("2026-11-01T06:00:00Z", "2026-11-08T06:30:00Z"),
        ] {
            let next = schedule.next_run(at(from), &zone("America/New_York"), None);
            assert_eq!(next, Some(at(due)), "from {from}");
        }
    }

    #[test]
    fn a_late_interval_keeps_its_rhythm() {
        let hourly = Schedule::Interval { every_ms: HOUR };
        let due = at("2026-07-01T09:00:00Z");
        for (from, expected) in
            [("09:00:02", "10:00"), ("11:30:00", "12:00"), ("08:59:00", "09:00")]
        {
            let from = at(&format!("2026-07-01T{from}Z"));
            let next = hourly.next_run(from, &zone("UTC"), Some(due));
            assert_eq!(next, Some(at(&format!("2026-07-01T{expected}:00Z"))));
        }
    }

    #[test]
    fn schedules_read_as_words() {
        let tr = english();
        let every = |every_ms| Schedule::Interval { every_ms }.label(&tr, None, None);
        assert_eq!(every(DAY), "Every day");
        assert_eq!(every(2 * HOUR + 30 * MINUTE), "Every 2 hours 30 minutes");
        assert_eq!(every(HOUR + MINUTE), "Every 1 hour 1 minute");
        assert_eq!(every(14 * DAY), "Every 2 weeks");
        let label = |days: &[u8], zone| fixed("09:00", days).label(&tr, zone, None);
        let time = tr.time_of_day("09:00");
        assert_eq!(label(&[], None), format!("Daily at {time}"));
        assert_eq!(label(&[5, 1, 2, 3, 4, 4], Some("UTC")), format!("Weekdays at {time} UTC"));
        assert_eq!(label(&[3, 1, 9], None), format!("Mon, Wed at {time}"));
    }

    #[test]
    fn zones_are_named_for_the_season_of_the_run() {
        let (winter, summer) = (at("2026-01-05T17:00:00Z"), at("2026-07-06T16:00:00Z"));
        let name = |id, at| zone_label(id, at).unwrap();
        assert_eq!(name("America/Los_Angeles", None), "PT");
        assert_eq!(name("America/Los_Angeles", Some(winter)), "PST");
        assert_eq!(name("America/Los_Angeles", Some(summer)), "PDT");
        assert_eq!(name("Asia/Kolkata", Some(winter)), "GMT+5:30");
        assert_eq!(name("Etc/UTC", None), "UTC");
        assert_eq!(zone_label("Not/AZone", None), None);
    }

    #[test]
    fn upcoming_runs_round_like_a_person_would() {
        let tr = english();
        for (ahead, text) in [
            (30_000, "in under a minute"),
            (61_000, "in 2m"),
            (59 * MINUTE, "in 59m"),
            (89 * MINUTE, "in 1h"),
            (23 * HOUR + 40 * MINUTE, "in 1d"),
            (60 * HOUR, "in 3d"),
        ] {
            assert_eq!(relative_run(&tr, Some(1_000 + ahead), 1_000), text);
        }
        assert_eq!(relative_run(&tr, None, 0), "Not scheduled");
        assert_eq!(relative_run(&tr, Some(0), 5 * MINUTE), "5m ago");
    }

    #[test]
    fn wall_times_know_about_clock_changes() {
        let los_angeles = zone("America/Los_Angeles");
        let offset = |at: i64| los_angeles.offset_secs_at_ms(at).unwrap();
        let time = |month, day, hour, minute| WallTime { year: 2026, month, day, hour, minute };
        assert_eq!(time(3, 8, 2, 30).resolve(None, offset), None);
        let first = at("2026-11-01T01:30:00-07:00");
        let second = at("2026-11-01T01:30:00-08:00");
        assert_eq!(time(11, 1, 1, 30).resolve(None, offset), Some(first));
        assert_eq!(time(11, 1, 1, 35).resolve(Some(second), offset), Some(second + 5 * MINUTE));
        let noon = time(7, 1, 12, 0);
        assert_eq!(noon.resolve(None, offset), Some(at("2026-07-01T12:00:00-07:00")));
    }
}
