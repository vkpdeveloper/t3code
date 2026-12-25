//! How the app writes times, durations and amounts. All on [`Translator`]: `tr(app).ago(at, now)`.
//! Times are milliseconds since 1970; a server's ISO times go through [`parse_time`].

use std::time::{SystemTime, UNIX_EPOCH};

use rune::LocalTime;
use rune_i18n::{CivilDateTime, DateSkeleton, HourCycle, NameWidth, TimeZone};

use crate::client::TimestampFormat;
use crate::i18n::Translator;

const SECOND: i64 = 1_000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

pub fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_millis().try_into().unwrap_or(i64::MAX)
}

/// An ISO 8601 time as servers send them, `2026-03-05T07:48:00.000Z`.
pub fn parse_time(iso: &str) -> Option<i64> {
    let nanos = CivilDateTime::parse_rfc3339(iso).ok()?.to_unix_nanos().ok()?;
    nanos.div_euclid(1_000_000).try_into().ok()
}

/// The calendar day here, counted so that differences are whole days.
fn day(at: i64) -> (i32, i64) {
    let local = LocalTime::at(at);
    let date = CivilDateTime::new(local.year, local.month as u8, local.day as u8, 0, 0, 0);
    (local.year, date.and_then(|date| date.to_unix_secs()).unwrap_or(0) / 86_400)
}

impl Translator {
    /// `just now`, `5m ago`, `3h ago`, `2d ago`.
    pub fn ago(&self, at: i64, now: i64) -> String {
        let count = |unit: i64| [("count", ((now - at) / unit).into())];
        match now - at {
            ..MINUTE => self.t("just now", &[]),
            MINUTE..HOUR => self.t("{count}m ago", &count(MINUTE)),
            HOUR..DAY => self.t("{count}h ago", &count(HOUR)),
            _ => self.t("{count}d ago", &count(DAY)),
        }
    }

    /// For narrow places: `now`, `5m`, `3h`, `2d`.
    pub fn ago_short(&self, at: i64, now: i64) -> String {
        let count = |unit: i64| [("count", ((now - at) / unit).into())];
        match now - at {
            ..MINUTE => self.t_in("relative time", "now", &[]),
            MINUTE..HOUR => self.t_in("minutes, abbreviated", "{count}m", &count(MINUTE)),
            HOUR..DAY => self.t_in("hours, abbreviated", "{count}h", &count(HOUR)),
            _ => self.t_in("days, abbreviated", "{count}d", &count(DAY)),
        }
    }

    /// `Expires in 2h 5m`, or `Expired`.
    pub fn expires(&self, at: i64, now: i64) -> String {
        let left = at - now;
        if left <= 0 {
            return self.t("Expired", &[]);
        }
        if left < 5 * SECOND {
            return self.t("Expires in a moment", &[]);
        }
        let units = [
            (left / DAY, "days, abbreviated", "{count}d"),
            (left % DAY / HOUR, "hours, abbreviated", "{count}h"),
            (left % HOUR / MINUTE, "minutes, abbreviated", "{count}m"),
            (left % MINUTE / SECOND, "seconds, abbreviated", "{count}s"),
        ];
        let shown = units.into_iter().filter(|(count, ..)| *count > 0);
        let parts: Vec<_> = shown
            .map(|(n, context, text)| self.t_in(context, text, &[("count", n.into())]))
            .collect();
        self.t("Expires in {duration}", &[("duration", parts.join(" ").into())])
    }

    /// How long something took: `340ms`, `4.2s`, `48s`, `2m 5s`, `1h 2m 5s`.
    pub fn duration(&self, ms: i64) -> String {
        let ms = ms.max(0);
        if ms < SECOND {
            return self.t("{ms}ms", &[("ms", ms.into())]);
        }
        if ms < 10 * SECOND {
            return self.t("{seconds}s", &[("seconds", (((ms + 50) / 100) as f64 / 10.0).into())]);
        }
        // Rounded before the unit is chosen, so 59.5 seconds is not "60s".
        let total = (ms + SECOND / 2) / SECOND;
        let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
        let args =
            [("hours", hours.into()), ("minutes", minutes.into()), ("seconds", seconds.into())];
        let text = match (hours, minutes, seconds) {
            (0, 0, _) => "{seconds}s",
            (0, ..) => "{minutes}m {seconds}s",
            (_, 0, 0) => "{hours}h",
            (_, 0, _) => "{hours}h {seconds}s",
            _ => "{hours}h {minutes}m {seconds}s",
        };
        self.t(text, &args)
    }

    /// [`Translator::duration`] while it still runs: always one decimal under ten seconds.
    pub fn live_duration(&self, ms: i64) -> String {
        if ms >= 10 * SECOND {
            return self.duration(ms);
        }
        let seconds = self.decimal((ms.max(0) / 100) as f64 / 10.0, 1);
        self.t("{seconds}s", &[("seconds", seconds.into())])
    }

    /// How long an agent has worked, without seconds after the first minute: `42s`, `5m`, `1h 5m`.
    pub fn working(&self, ms: i64) -> String {
        let seconds = ms.max(0) / SECOND;
        match seconds {
            ..60 => self.t("{count}s", &[("count", seconds.into())]),
            60..3600 => self.t("{count}m", &[("count", (seconds / 60).into())]),
            _ => self.t(
                "{hours}h {minutes}m",
                &[("hours", (seconds / 3600).into()), ("minutes", (seconds % 3600 / 60).into())],
            ),
        }
    }

    /// Time left until a limit resets: `2d 4h`, `4h 10m`, `1m`.
    pub fn countdown(&self, ms: i64) -> String {
        let left = ms.max(0);
        let (days, hours, minutes) = (left / DAY, left % DAY / HOUR, left % HOUR / MINUTE);
        let minutes = if left > 0 && days + hours == 0 { minutes.max(1) } else { minutes };
        let args = [("days", days.into()), ("hours", hours.into()), ("minutes", minutes.into())];
        let text = match (days, hours) {
            (0, 0) => "{minutes}m",
            (0, _) => "{hours}h {minutes}m",
            _ => "{days}d {hours}h",
        };
        self.t(text, &args)
    }

    /// `7:48 AM` or `19:48`, as the time format setting says.
    pub fn time(&self, at: i64) -> String {
        let local = LocalTime::at(at);
        self.clock_time(local.hour, local.minute)
    }

    /// A schedule's `"HH:MM"` in the chosen time format.
    pub fn time_of_day(&self, time: &str) -> String {
        let parsed = time.split_once(':').and_then(|(hour, minute)| {
            let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
            (hour < 24 && minute < 60).then_some((hour, minute))
        });
        parsed.map_or_else(|| time.into(), |(hour, minute)| self.clock_time(hour, minute))
    }

    fn clock_time(&self, hour: u32, minute: u32) -> String {
        let twelve = match self.clock {
            TimestampFormat::Locale => rune::system_hour_cycle() == HourCycle::H12,
            format => format == TimestampFormat::TwelveHour,
        };
        if !twelve {
            return format!("{hour:02}:{minute:02}");
        }
        let (am, pm) = self.formats().day_periods();
        let period = if hour < 12 { am } else { pm };
        let hour = (hour + 11) % 12 + 1;
        // Chinese, Japanese and Korean put the period first.
        match self.code() {
            "zh" | "ja" => format!("{period}{hour}:{minute:02}"),
            "ko" => format!("{period} {hour}:{minute:02}"),
            _ => format!("{hour}:{minute:02} {period}"),
        }
    }

    /// The time for today, `yesterday at 7:48 AM`, then `3/5 7:48 AM`.
    pub fn day_time(&self, at: i64, now: i64) -> String {
        let time = self.time(at);
        match day(now).1 - day(at).1 {
            ..=0 => time,
            1 => self.t("yesterday at {time}", &[("time", time.into())]),
            _ => format!("{} {time}", self.short_date(at, now)),
        }
    }

    /// Above a group of messages: `Today 7:48 AM`, `Yesterday ..`, `Friday ..`, `3/5 ..`.
    pub fn separator(&self, at: i64, now: i64) -> String {
        let time = self.time(at);
        match day(now).1 - day(at).1 {
            ..=0 => self.t_in("a chat's time, today", "Today {time}", &[("time", time.into())]),
            1 => self.t("Yesterday {time}", &[("time", time.into())]),
            2..7 => {
                format!("{} {time}", self.formats().date(at, DateSkeleton::EEEE, TimeZone::Local))
            }
            _ => format!("{} {time}", self.short_date(at, now)),
        }
    }

    /// A time to come: `7:48 AM`, `tomorrow at 7:48 AM`, `3/5 7:48 AM`.
    pub fn upcoming(&self, at: i64, now: i64) -> String {
        let time = self.time(at);
        match day(at).1 - day(now).1 {
            ..0 => self.day_time(at, now),
            0 => time,
            1 => self.t("tomorrow at {time}", &[("time", time.into())]),
            _ => format!("{} {time}", self.short_date(at, now)),
        }
    }

    /// `7:48 AM, 5th March 2026`, for a tooltip.
    pub fn full_time(&self, at: i64) -> String {
        let time = self.time(at);
        if self.code() != "en" {
            let date = self.formats().date(at, DateSkeleton::YMMMMd, TimeZone::Local);
            let args = [("time", time.into()), ("date", date.into())];
            return self.t_in("message time, then its date", "{time}, {date}", &args);
        }
        let LocalTime { year, month, day, .. } = LocalTime::at(at);
        let suffix = match (day % 10, day) {
            (_, 11..=13) => "th",
            (1, _) => "st",
            (2, _) => "nd",
            (3, _) => "rd",
            _ => "th",
        };
        let months = self.formats().month_names(NameWidth::Wide);
        let month = months.get(month as usize - 1).map_or("", String::as_str);
        format!("{time}, {day}{suffix} {month} {year}")
    }

    /// `Mar 5, 2026, 7:48 AM`.
    pub fn date_time(&self, at: i64) -> String {
        format!("{}, {}", self.date(at), self.time(at))
    }

    /// `Mar 5, 2026`.
    pub fn date(&self, at: i64) -> String {
        self.formats().date(at, DateSkeleton::YMMMd, TimeZone::Local)
    }

    /// `Mar 5`.
    pub fn day_and_month(&self, at: i64) -> String {
        self.formats().date(at, DateSkeleton::MMMd, TimeZone::Local)
    }

    /// `3/5`, with the year when it is another one.
    pub fn short_date(&self, at: i64, now: i64) -> String {
        let full = self.formats().date(at, DateSkeleton::YMd, TimeZone::Local);
        let (year, _) = day(at);
        if year != day(now).0 {
            return full;
        }
        let year = year.to_string();
        let mark = |c: char| !c.is_ascii_digit();
        match (full.strip_prefix(&year), full.strip_suffix(&year)) {
            (Some(rest), _) => rest.trim_start_matches(mark).into(),
            // German keeps the dot after the month.
            (_, Some(rest)) if self.code() == "de" => rest.into(),
            (_, Some(rest)) => rest.trim_end_matches(mark).into(),
            _ => full,
        }
    }

    /// `12,345`.
    pub fn count(&self, number: i64) -> String {
        self.formats().integer(number)
    }

    /// Exactly `digits` decimals and no thousands separators.
    pub fn decimal(&self, number: f64, digits: usize) -> String {
        let scale = 10f64.powi(digits as i32);
        // Halves away from zero; `format!` alone rounds them to even.
        let text = format!("{:.digits$}", (number * scale).round() / scale);
        text.replace('.', self.formats().decimal_symbols().decimal.encode_utf8(&mut [0; 4]))
    }

    /// Usage totals: `999`, `1.23K`, `12.3M`, `123M`.
    pub fn tokens(&self, tokens: u64) -> String {
        let mut scaled = tokens as f64;
        let mut unit = "";
        for next in ["K", "M", "B", "T"] {
            // Compared after rounding, so 999,999 is "1M" and not "1000K".
            if scaled < if unit.is_empty() { 1000.0 } else { 999.5 } {
                break;
            }
            scaled /= 1000.0;
            unit = next;
        }
        if unit.is_empty() {
            return self.count(tokens.try_into().unwrap_or(i64::MAX));
        }
        let digits = if scaled >= 100.0 {
            0
        } else if scaled >= 10.0 {
            1
        } else {
            2
        };
        format!("{}{unit}", self.formats().decimal(scaled, digits))
    }

    /// How full a context window is: `999`, `1.2k`, `12k`, `1.2m`.
    pub fn context_tokens(&self, tokens: u64) -> String {
        let value = tokens as f64;
        match tokens {
            ..1_000 => tokens.to_string(),
            1_000..10_000 => format!("{}k", self.formats().decimal(value / 1e3, 1)),
            10_000..999_500 => format!("{}k", self.formats().decimal(value / 1e3, 0)),
            _ => format!("{}m", self.formats().decimal(value / 1e6, 1)),
        }
    }

    /// `$12,345.60`.
    pub fn usd(&self, dollars: f64) -> String {
        let cents = (dollars.abs() * 100.0).round() as i64;
        let point = self.formats().decimal_symbols().decimal;
        let amount = format!("{}{point}{:02}", self.count(cents / 100), cents % 100);
        let sign = if dollars < 0.0 && cents > 0 { "-" } else { "" };
        match self.code() {
            "de" | "ru" => format!("{sign}{amount}\u{a0}$"),
            "es" | "sv" => format!("{sign}{amount}\u{a0}US$"),
            "fr" => format!("{sign}{amount}\u{a0}$US"),
            "pl" => format!("{sign}{amount}\u{a0}USD"),
            "pt-BR" => format!("{sign}US$\u{a0}{amount}"),
            "ko" | "zh" => format!("{sign}US${amount}"),
            _ => format!("{sign}${amount}"),
        }
    }

    /// A share of one as a percentage: `0.123` is `12.3%` with one digit. Never rounds a part to
    /// nothing or to the whole: `<0.1%`, `>99.9%`.
    pub fn percent(&self, share: f64, digits: usize) -> String {
        let space =
            if ["de", "es", "fr", "ru", "sv"].contains(&self.code()) { "\u{a0}" } else { "" };
        let write = |percent: f64| format!("{}{space}%", self.decimal(percent, digits));
        let percent = share * 100.0;
        let smallest = 10f64.powi(-(digits as i32));
        if percent > 0.0 && percent < smallest {
            return format!("<{}", write(smallest));
        }
        if percent < 100.0 && percent > 100.0 - smallest {
            return format!(">{}", write(100.0 - smallest));
        }
        write(percent)
    }

    /// `512 B`, `1.5 KB`, `20 MB`, `3.2 GB`.
    pub fn bytes(&self, bytes: u64) -> String {
        if bytes < 1024 {
            return format!("{bytes} B");
        }
        let mut scaled = bytes as f64 / 1024.0;
        for unit in ["KB", "MB"] {
            let digits = if scaled < 10.0 { 1 } else { 0 };
            if scaled.round() < 1024.0 {
                return format!("{} {unit}", self.decimal(scaled, digits));
            }
            scaled /= 1024.0;
        }
        format!("{} GB", self.decimal(scaled, 1))
    }
}

/// Milliseconds until [`Translator::ago`] of `at` reads differently, for a timer. A day at most.
pub fn next_ago_change(at: i64, now: i64) -> i64 {
    let past = (now - at).max(0);
    let unit = match past {
        ..HOUR => MINUTE,
        HOUR..DAY => HOUR,
        _ => DAY,
    };
    unit - past % unit
}
