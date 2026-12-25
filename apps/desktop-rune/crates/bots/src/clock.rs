//! Times of day in fields, and the time zone this computer is in.

use rune_kit::{TimeFieldState, TimeValue};
use t3_core::App;

use crate::data::bots;

/// A field holding `HH:MM`.
pub fn field(time: &str) -> TimeFieldState {
    let parts = time.split_once(':');
    let parts = parts.and_then(|(hour, minute)| Some((hour.parse().ok()?, minute.parse().ok()?)));
    TimeFieldState::new(parts.and_then(|(hour, minute)| TimeValue::hm(hour, minute)))
}

/// What a field holds as `HH:MM`, once it is whole.
pub fn read(field: &TimeFieldState) -> Option<String> {
    let time = field.value()?;
    Some(format!("{:02}:{:02}", time.hour(), time.minute()))
}

/// The IANA name of this computer's time zone, where the system says it.
pub fn zone() -> Option<String> {
    let is_name = |name: &String| name == "UTC" || name.contains('/') && !name.starts_with('/');
    if let Some(zone) = std::env::var("TZ").ok().filter(is_name) {
        return Some(zone);
    }
    let link = std::fs::canonicalize("/etc/localtime").ok();
    let linked = link.and_then(|path| {
        let path = path.to_str()?;
        Some(path.split_once("zoneinfo/")?.1.trim_start_matches("posix/").to_owned())
    });
    let written = || std::fs::read_to_string("/etc/timezone").ok().map(|it| it.trim().to_owned());
    linked.or_else(written).filter(is_name)
}

/// The zone times set here are meant in, or that server's when this computer does not say.
pub fn zone_at(app: &App, environment: &str) -> String {
    let theirs = || bots(app).machines.get(environment).and_then(|it| it.zone.clone());
    zone().or_else(theirs).unwrap_or_else(|| "UTC".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_survives_its_field() {
        assert_eq!(read(&field("08:05")).as_deref(), Some("08:05"));
        assert_eq!(read(&field("later")), None);
    }
}
