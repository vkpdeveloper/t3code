//! The stretch of time the page is about: calendar days here, or the past 24 hours.

use rune::LocalTime;
use serde_json::{Value, json};
use t3_prefs::{Translator, parse_time};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// 1 for the past 24 hours, else the number of days.
    pub days: u32,
    pub since_day: String,
    pub until_day: String,
    pub zone: String,
    /// Start and end of the past 24 hours.
    pub span: Option<(i64, i64)>,
}

impl Window {
    pub fn new(days: u32, now: i64) -> Self {
        let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
        if days == 1 {
            let until = now - now.rem_euclid(60_000);
            let since = until - DAY;
            return Self {
                days,
                since_day: local_day(since),
                until_day: local_day(until),
                zone,
                span: Some((since, until)),
            };
        }
        let until_day = local_day(now);
        // Counted on the calendar, as a day with a clock change is not 24 hours long.
        let start = midnight(&until_day).unwrap_or(now) - i64::from(days - 1) * DAY;
        Self { days, since_day: iso(start)[..10].to_owned(), until_day, zone, span: None }
    }

    pub fn hourly(&self) -> bool {
        self.span.is_some()
    }

    pub fn input(&self) -> Value {
        let mut input = json!({
            "sinceDay": self.since_day,
            "untilDay": self.until_day,
            "timeZone": self.zone,
            "resolution": if self.hourly() { "hour" } else { "day" },
        });
        if let Some((since, until)) = self.span {
            input["sinceTime"] = iso(since).into();
            input["untilTime"] = iso(until).into();
        }
        input
    }

    /// Every day or hour in the window, named as servers name them.
    pub fn periods(&self) -> Vec<String> {
        let steps = |start: i64, end: i64, step: i64| {
            (0..).map(move |n| start + n * step).take_while(move |at| *at < end)
        };
        if let Some((since, until)) = self.span {
            return steps(since, until, HOUR).map(iso).collect();
        }
        match (midnight(&self.since_day), midnight(&self.until_day)) {
            (Some(start), Some(end)) => {
                steps(start, end + 1, DAY).map(|at| iso(at)[..10].to_owned()).collect()
            }
            _ => Vec::new(),
        }
    }

    /// `Mar 5` or `7 AM`.
    pub fn label(&self, tr: &Translator, period: &str) -> String {
        match (self.hourly(), parse_time(period)) {
            (true, Some(at)) => hour(tr, at),
            _ => day(tr, period),
        }
    }

    /// Like [`Window::label`], saying which of the two days an hour belongs to.
    pub fn full_label(&self, tr: &Translator, period: &str) -> String {
        let (Some((_, until)), Some(at)) = (self.span, parse_time(period)) else {
            return self.label(tr, period);
        };
        let days = |at: i64| midnight(&local_day(at)).unwrap_or(0) / DAY;
        let args = [("hour", hour(tr, at).into())];
        match days(until) - days(at) {
            0 => tr.t("{hour} today", &args),
            1 => tr.t("{hour} yesterday", &args),
            _ => day_and_hour(tr, at),
        }
    }

    /// For a table: the first and last row are dated when a clock change gives both one hour.
    pub fn row_label(&self, tr: &Translator, periods: &[String], period: &str) -> String {
        let label = self.label(tr, period);
        let (Some(first), Some(last)) = (periods.first(), periods.last()) else { return label };
        let ends = first != last && (period == first || period == last);
        match parse_time(period) {
            Some(at) if self.hourly() && ends && self.label(tr, first) == self.label(tr, last) => {
                day_and_hour(tr, at)
            }
            _ => label,
        }
    }

    /// `Mar 5 to Apr 3`.
    pub fn range(&self, tr: &Translator) -> String {
        let (start, end) = match self.span {
            Some((since, until)) => (day_and_hour(tr, since), day_and_hour(tr, until)),
            None => (day(tr, &self.since_day), day(tr, &self.until_day)),
        };
        tr.t("{start} to {end}", &[("start", start.into()), ("end", end.into())])
    }
}

/// `2026-03-05T07:48:00.000Z`, the way servers write it.
pub fn iso(at: i64) -> String {
    let t = LocalTime::at_offset(at, 0);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year,
        t.month,
        t.day,
        t.hour,
        t.minute,
        t.second,
        at.rem_euclid(1000)
    )
}

fn local_day(at: i64) -> String {
    let t = LocalTime::at(at);
    format!("{:04}-{:02}-{:02}", t.year, t.month, t.day)
}

/// A calendar day as an instant to count from. Not midnight here, but at UTC.
fn midnight(day: &str) -> Option<i64> {
    parse_time(&format!("{day}T00:00:00Z"))
}

fn day(tr: &Translator, day: &str) -> String {
    let Some(at) = midnight(day) else { return day.to_owned() };
    let noon = at + DAY / 2;
    tr.day_and_month(noon - i64::from(LocalTime::at(noon).offset) * 1000)
}

/// `7 AM` or `07:00`. An hour a clock change repeats also names its offset.
fn hour(tr: &Translator, at: i64) -> String {
    let wall = |at: i64| {
        let t = LocalTime::at(at);
        (t.day, t.hour)
    };
    let local = LocalTime::at(at);
    let label = whole_hour(tr, at);
    if wall(at - HOUR) != wall(at) && wall(at + HOUR) != wall(at) {
        return label;
    }
    let minutes = local.offset / 60;
    let (hours, rest) = (minutes / 60, minutes.abs() % 60);
    if rest == 0 {
        format!("{label} GMT{hours:+}")
    } else {
        format!("{label} GMT{hours:+}:{rest:02}")
    }
}

/// Buckets of the past 24 hours start at any minute, but are named after their hour.
fn whole_hour(tr: &Translator, at: i64) -> String {
    let local = LocalTime::at(at);
    let time = tr.time(at - i64::from(local.minute) * 60_000);
    let twelve = time.chars().any(|c| !c.is_ascii_digit() && c != ':');
    if twelve { time.replacen(":00", "", 1) } else { time }
}

fn day_and_hour(tr: &Translator, at: i64) -> String {
    format!("{}, {}", tr.day_and_month(at), whole_hour(tr, at))
}
