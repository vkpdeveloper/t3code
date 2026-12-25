//! Decoding helpers shared by the models.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;

/// Every id the server hands out. Cheap to clone.
pub type Id = Arc<str>;

/// Structs whose missing fields take their default and whose unknown fields are ignored, as an
/// older or newer server may send either.
macro_rules! records {
    ($($(#[$meta:meta])* pub struct $name:ident { $($body:tt)* })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name { $($body)* }
    )*};
}
pub(crate) use records;

/// String enums that read a value this build does not know as `Unknown`.
macro_rules! names {
    ($($(#[$meta:meta])* pub enum $name:ident {
        $(#[$first_meta:meta])* $first:ident = $first_text:literal
        $(, $(#[$variant_meta:meta])* $variant:ident = $text:literal)* $(,)?
    })*) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        pub enum $name {
            $(#[$first_meta])* #[default] $first,
            $($(#[$variant_meta])* $variant,)*
            /// Sent by a newer server.
            Unknown,
        }

        impl $name {
            /// The name the server uses.
            pub fn as_str(self) -> &'static str {
                match self {
                    Self::$first => $first_text,
                    $(Self::$variant => $text,)*
                    Self::Unknown => "unknown",
                }
            }

            pub fn parse(text: &str) -> Self {
                match text {
                    $first_text => Self::$first,
                    $($text => Self::$variant,)*
                    _ => Self::Unknown,
                }
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(self.as_str())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
                Ok(Self::parse(&std::borrow::Cow::<str>::deserialize(from)?))
            }
        }
    )*};
}
pub(crate) use names;

/// A moment, in milliseconds since 1970 UTC. ISO text on the wire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(pub i64);

impl Timestamp {
    pub fn now() -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Self(since.as_millis() as i64)
    }

    /// Reads `2026-01-31T08:05:09.123Z`, with or without the fraction, `Z` or an offset.
    pub fn parse(text: &str) -> Option<Self> {
        let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
        let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
        let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return None;
        }
        let mut rest = text.get(19..)?;
        let mut millis = 0;
        if let Some(fraction) = rest.strip_prefix('.') {
            let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
            millis = format!("{:0<3}", &fraction[..digits]).get(..3)?.parse().ok()?;
            rest = &fraction[digits..];
        }
        let offset = match rest.as_bytes().first() {
            Some(sign @ (b'+' | b'-')) => {
                let hours: i64 = rest.get(1..3)?.parse().ok()?;
                let minutes: i64 = rest.get(rest.len().checked_sub(2)?..)?.parse().ok()?;
                (hours * 60 + minutes) * if *sign == b'-' { -1 } else { 1 }
            }
            _ => 0,
        };
        let minutes = (days_from_civil(year, month, day) * 24 + hour) * 60 + minute - offset;
        Some(Self((minutes * 60 + second) * 1000 + millis))
    }

    pub fn to_iso(self) -> String {
        let (days, ms) = (self.0.div_euclid(86_400_000), self.0.rem_euclid(86_400_000));
        let (year, month, day) = civil_from_days(days);
        let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z", ms % 1000)
    }

    /// Moves by a number of milliseconds, which may be negative.
    pub fn plus(self, millis: i64) -> Self {
        Self(self.0 + millis)
    }
}

// Howard Hinnant's calendar algorithms, which hold for every Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    (year, month, of_year - (153 * shifted + 2) / 5 + 1)
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.to_iso())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = std::borrow::Cow::<str>::deserialize(from)?;
        Self::parse(&text).ok_or_else(|| serde::de::Error::custom(format!("not a date: {text}")))
    }
}

/// Decodes one record. A record this build cannot read is reported and skipped, so it never takes
/// the rest of a snapshot with it.
pub(crate) fn record<T: DeserializeOwned>(value: Value) -> Option<T> {
    match T::deserialize(&value) {
        Ok(record) => Some(record),
        Err(error) => {
            let id = value.get("id").and_then(Value::as_str).unwrap_or("?");
            eprintln!("store: skipped {} {id}: {error}", std::any::type_name::<T>());
            None
        }
    }
}

/// The array under `key`, taken out of `from` and decoded one record at a time.
pub(crate) fn take_list<T: DeserializeOwned>(from: &mut Value, key: &str) -> Vec<T> {
    match from.get_mut(key).map(Value::take) {
        Some(Value::Array(rows)) => rows.into_iter().filter_map(record).collect(),
        _ => Vec::new(),
    }
}

/// JavaScript's string length, which text offsets on the wire count in.
pub(crate) fn utf16_len(text: &str) -> usize {
    if text.is_ascii() { text.len() } else { text.encode_utf16().count() }
}

/// A random version 4 UUID, for command, message, thread and project ids.
pub fn new_id() -> Id {
    use std::hash::{BuildHasher, RandomState};
    // Each `RandomState` is keyed from the system's random source.
    let half = || RandomState::new().hash_one(SystemTime::now());
    let (high, low) = (half() & !0xf000 | 0x4000, half() >> 2 | 1 << 63);
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        high >> 32,
        high >> 16 & 0xffff,
        high & 0xffff,
        low >> 48,
        low & 0xffff_ffff_ffff
    );
    id.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        for iso in
            ["1970-01-01T00:00:00.000Z", "2024-02-29T23:59:59.999Z", "2026-12-25T08:05:09.120Z"]
        {
            assert_eq!(Timestamp::parse(iso).unwrap().to_iso(), iso);
        }
        assert_eq!(
            Timestamp::parse("2026-01-01T02:00:00+02:00"),
            Timestamp::parse("2026-01-01T00:00:00Z")
        );
        assert_eq!(Timestamp::parse("2026-01-01T00:00:00.5Z").unwrap().0 % 1000, 500);
        assert_eq!(Timestamp::parse("nonsense"), None);
    }

    #[test]
    fn ids_are_version_4_uuids() {
        let id = new_id();
        assert_eq!((id.len(), &id[14..15]), (36, "4"));
        assert!("89ab".contains(&id[19..20]));
        assert_ne!(id, new_id());
    }
}
