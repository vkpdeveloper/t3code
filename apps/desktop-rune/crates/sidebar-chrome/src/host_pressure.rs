//! Which machines are running out of memory, disk or processor time, and which of those notices
//! the person has put away.

use std::collections::BTreeMap;

use rune::{LocalTime, Tx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_core::intent::Disconnected;
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, ServerConfigChanged};
use t3_prefs::{now_ms, ui_state};

const DISMISSED: &str = "sidebar.dismissedPressure";
const HOUR: i64 = 3_600_000;

/// In the order they are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Memory,
    Disk,
    Cpu,
    Io,
}

const KINDS: [(Kind, &str); 4] =
    [(Kind::Memory, "memory"), (Kind::Disk, "disk"), (Kind::Cpu, "cpu"), (Kind::Io, "io")];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(from = "String")]
enum Level {
    #[default]
    None,
    Elevated,
    Severe,
}

impl From<String> for Level {
    fn from(level: String) -> Self {
        match level.as_str() {
            "elevated" => Self::Elevated,
            "severe" => Self::Severe,
            _ => Self::None,
        }
    }
}

/// `HostPressure` from `packages/contracts`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pressure {
    memory: Level,
    cpu: Level,
    io: Level,
    disk: Level,
    pub disk_free_bytes: Option<u64>,
    pub heaviest_agents: Vec<Agent>,
    /// Absent on other systems, and null on a Mac whose memory is fine whatever `memory` says.
    #[serde(rename = "macOSMemory", deserialize_with = "present")]
    pub mac_memory: Option<Option<MacMemory>>,
    severe_since: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MacMemory {
    since: Value,
    pub agent_bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Agent {
    /// None for a process several threads share.
    pub thread_id: Option<String>,
    pub agent: String,
    pub memory_bytes: u64,
    pub cpu_cores: Option<f64>,
}

/// Tells a null from a missing field.
fn present<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<Option<Option<MacMemory>>, D::Error> {
    Option::deserialize(from).map(Some)
}

impl Pressure {
    fn level(&self, kind: Kind) -> Level {
        match kind {
            Kind::Memory => self.memory,
            Kind::Disk => self.disk,
            Kind::Cpu => self.cpu,
            Kind::Io => self.io,
        }
    }

    /// What is worth a warning.
    fn kinds(&self) -> Vec<Kind> {
        let severe = |kind: Kind| match (kind, &self.mac_memory) {
            (Kind::Memory, Some(None)) => false,
            (Kind::Memory, Some(Some(_))) => self.memory >= Level::Elevated,
            _ => self.level(kind) == Level::Severe,
        };
        KINDS.into_iter().map(|(kind, _)| kind).filter(|kind| severe(*kind)).collect()
    }

    /// Whether the server listed agents by memory rather than by processor use.
    pub fn is_ranked_by_memory(&self) -> bool {
        matches!(self.mac_memory, Some(Some(_))) || self.cpu <= self.memory
    }

    /// When this bout began, which tells it from the next one.
    fn since(&self, kind: Kind) -> Option<String> {
        let since = match (&self.mac_memory, kind) {
            (Some(Some(mac)), Kind::Memory) => &mac.since,
            _ => self.severe_since.get(KINDS.iter().find(|(k, _)| *k == kind)?.1)?,
        };
        match since {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Dismissal {
    environment: String,
    kind: Kind,
    since: Option<String>,
    /// None until the bout it names is over.
    until: Option<i64>,
}

impl Dismissal {
    fn hides(&self, environment: &str, kind: Kind, since: Option<&str>, now: i64) -> bool {
        self.environment == environment
            && self.kind == kind
            && match self.until {
                Some(until) => now < until,
                None => since.is_some() && self.since.as_deref() == since,
            }
    }
}

#[derive(Default)]
struct State {
    machines: BTreeMap<EnvironmentId, Pressure>,
    dismissed: Vec<Dismissal>,
}

/// One machine with something to warn about.
pub struct Strained<'a> {
    pub environment: &'a EnvironmentId,
    pub pressure: &'a Pressure,
    pub kinds: Vec<Kind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HideFor {
    UntilClear,
    Hour,
    Tomorrow,
}

pub fn register(app: &mut App) {
    let dismissed: Vec<Dismissal> = ui_state::get(app, DISMISSED).unwrap_or_default();
    for until in dismissed.iter().filter_map(|dismissal| dismissal.until) {
        redraw_at(app, until);
    }
    app.insert(State { dismissed, ..State::default() });
    app.on::<ServerConfigChanged>(|app, tx, changed| {
        let config = server::config(app, &changed.environment);
        let reading = config.and_then(|config| config.get("hostPressure")).cloned();
        set_host_pressure(app, tx, &changed.environment, reading.as_ref());
    });
    app.on::<Disconnected>(|app, tx, gone| set_host_pressure(app, tx, &gone.0, None));
}

/// Takes a machine's `hostPressure` as its server sends it. The server config already feeds this.
pub fn set_host_pressure(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    reading: Option<&Value>,
) {
    let machines = &mut app.get_mut::<State>().machines;
    let before = machines.len();
    match reading.and_then(|reading| Pressure::deserialize(reading).ok()) {
        Some(pressure) if !pressure.kinds().is_empty() => {
            machines.insert(environment.clone(), pressure);
        }
        _ => {
            machines.remove(environment);
        }
    }
    if machines.len() != before {
        tx.animated();
    }
}

/// Machines with a warning the person has not put away.
pub fn strained(app: &App) -> Vec<Strained<'_>> {
    let (state, now) = (app.get::<State>(), now_ms());
    let shown = |environment: &str, pressure: &Pressure, kind: Kind| {
        let since = pressure.since(kind);
        !state.dismissed.iter().any(|d| d.hides(environment, kind, since.as_deref(), now))
    };
    let machines = state.machines.iter().map(|(environment, pressure)| {
        let mut kinds = pressure.kinds();
        kinds.retain(|kind| shown(environment, pressure, *kind));
        Strained { environment, pressure, kinds }
    });
    machines.filter(|machine| !machine.kinds.is_empty()).collect()
}

/// Older servers do not say when a bout began, so there is no telling when it is over.
pub fn can_hide_until_clear(strained: &[Strained]) -> bool {
    strained.iter().all(|m| m.kinds.iter().all(|kind| m.pressure.since(*kind).is_some()))
}

pub fn dismiss(app: &mut App, tx: &mut Tx, hide: HideFor) {
    let now = now_ms();
    let until = match hide {
        HideFor::UntilClear => None,
        HideFor::Hour => Some(now + HOUR),
        HideFor::Tomorrow => Some(tomorrow(now)),
    };
    let new: Vec<Dismissal> = strained(app)
        .iter()
        .flat_map(|machine| {
            machine.kinds.iter().map(|kind| Dismissal {
                environment: machine.environment.to_string(),
                kind: *kind,
                since: machine.pressure.since(*kind),
                until,
            })
        })
        .collect();
    let dismissed = &mut app.get_mut::<State>().dismissed;
    dismissed.retain(|old| {
        old.until.is_none_or(|until| now < until)
            && !new.iter().any(|d| d.environment == old.environment && d.kind == old.kind)
    });
    dismissed.extend(new);
    let dismissed = dismissed.clone();
    ui_state::set(app, DISMISSED, &dismissed);
    if let Some(until) = until {
        redraw_at(app, until);
    }
    tx.animated();
}

/// Nine in the morning, the next day here.
fn tomorrow(now: i64) -> i64 {
    let here = LocalTime::at(now);
    let into_day = i64::from(here.hour * 3600 + here.minute * 60 + here.second) * 1000 + now % 1000;
    let nine = now - into_day + 33 * HOUR;
    // The clocks may change overnight.
    nine + i64::from(here.offset - LocalTime::at(nine).offset) * 1000
}

/// Nothing else happens when a dismissal runs out, so the window is woken for it.
fn redraw_at(app: &App, at: i64) {
    let wait = (at - now_ms()).max(0) as u64;
    t3_ui::after(app, std::time::Duration::from_millis(wait), |_, tx| tx.animated());
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn pressure(reading: Value) -> Pressure {
        serde_json::from_value(reading).unwrap()
    }

    #[test]
    fn only_severe_shortages_warn_and_macs_have_their_own_memory_reading() {
        let linux =
            json!({ "memory": "severe", "cpu": "elevated", "disk": "severe", "io": "none" });
        assert_eq!(pressure(linux).kinds(), [Kind::Memory, Kind::Disk]);
        let calm_mac = json!({ "memory": "severe", "macOSMemory": null });
        assert!(pressure(calm_mac).kinds().is_empty());
        let busy_mac = json!({ "memory": "elevated", "macOSMemory": { "since": "a" } });
        assert_eq!(pressure(busy_mac).kinds(), [Kind::Memory]);
        // A level this version has never heard of is no reason to lose the rest.
        let newer = json!({ "memory": "critical", "io": "severe" });
        assert_eq!(pressure(newer).kinds(), [Kind::Io]);
    }

    #[test]
    fn a_dismissal_ends_with_its_bout_or_its_time() {
        let dismissal = |since: Option<&str>, until| Dismissal {
            environment: "a".into(),
            kind: Kind::Cpu,
            since: since.map(Into::into),
            until,
        };
        let bout = dismissal(Some("one"), None);
        assert!(bout.hides("a", Kind::Cpu, Some("one"), 5));
        assert!(!bout.hides("a", Kind::Cpu, Some("two"), 5));
        assert!(!bout.hides("a", Kind::Io, Some("one"), 5));
        assert!(!bout.hides("b", Kind::Cpu, Some("one"), 5));
        let timed = dismissal(None, Some(10));
        assert!(timed.hides("a", Kind::Cpu, Some("two"), 9));
        assert!(!timed.hides("a", Kind::Cpu, Some("two"), 10));
    }

    #[test]
    fn tomorrow_is_nine_on_the_next_day() {
        let now = 1_766_650_000_000;
        let then = LocalTime::at(tomorrow(now));
        assert_eq!((then.hour, then.minute, then.second), (9, 0, 0));
        assert_ne!(then.day, LocalTime::at(now).day);
        assert!(tomorrow(now) - now <= 33 * HOUR);
    }
}
