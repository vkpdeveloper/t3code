//! What choosing a telemetry level does to each connected server.
//!
//! A lower level goes everywhere at once. A higher one asks first, because a server someone set
//! lower on purpose should not send more without a yes.

use t3_core::EnvironmentId;
use t3_prefs::types::TelemetryTier as Tier;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Offline,
    /// The server is older than telemetry levels.
    Unsupported,
    /// An environment variable or a policy decides.
    Locked,
    Editable,
}

#[derive(Clone, Debug)]
pub struct Host {
    pub environment: EnvironmentId,
    pub reach: Reach,
    /// The level saved on the server.
    pub choice: Tier,
    /// The level it sends at.
    pub sends: Tier,
    /// Waits for its login shell before it sends anything.
    pub paused: bool,
}

pub fn rank(tier: Tier) -> u8 {
    match tier {
        Tier::Off => 0,
        Tier::Minimal => 1,
        Tier::Full => 2,
    }
}

impl Host {
    fn is_raised_by(&self, tier: Tier) -> bool {
        self.reach == Reach::Editable && rank(self.choice) < rank(tier)
    }

    /// Whether this server needs a yes before it sends more.
    pub fn is_reviewed(&self, tier: Tier) -> bool {
        self.is_raised_by(tier) && !(tier == Tier::Full && self.paused)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Write {
        raise: bool,
    },
    Same,
    /// It would send more, and nobody said yes to that.
    NotSelected,
    OutOfReach,
}

pub fn plan(tier: Tier, host: &Host, selected: &[EnvironmentId]) -> Plan {
    if host.reach != Reach::Editable {
        return Plan::OutOfReach;
    }
    if host.choice == tier {
        return Plan::Same;
    }
    let raise = host.is_raised_by(tier);
    if raise && !(host.is_reviewed(tier) && selected.contains(&host.environment)) {
        return Plan::NotSelected;
    }
    Plan::Write { raise }
}

/// The servers a review starts with ticked.
pub fn preselected(tier: Tier, local: Tier, hosts: &[Host]) -> Vec<EnvironmentId> {
    if rank(tier) < rank(local) {
        return Vec::new();
    }
    let raised = hosts.iter().filter(|host| host.is_raised_by(tier) && !host.paused);
    raised.map(|host| host.environment.clone()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    Apply,
    ConfirmOff,
    Review,
}

pub fn step(tier: Tier, local: Tier, hosts: &[Host]) -> Step {
    let writes = |host: &Host| matches!(plan(tier, host, &[]), Plan::Write { .. });
    let changes = local != tier || hosts.iter().any(writes);
    let mut reviewed = hosts.iter().filter(|host| host.is_reviewed(tier)).peekable();
    let apply = |any: bool| if any { Step::Apply } else { Step::Nothing };
    match tier {
        Tier::Off if changes => Step::ConfirmOff,
        Tier::Off => Step::Nothing,
        Tier::Minimal if rank(local) < rank(tier) || reviewed.peek().is_some() => Step::Review,
        Tier::Minimal => apply(changes),
        Tier::Full => {
            let any = changes || reviewed.peek().is_some();
            if reviewed.any(|host| host.choice == Tier::Off) { Step::Review } else { apply(any) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(name: &str, choice: Tier) -> Host {
        let environment = EnvironmentId::from(name);
        Host { environment, reach: Reach::Editable, choice, sends: choice, paused: false }
    }

    #[test]
    fn lowering_reaches_every_server_and_raising_needs_a_yes() {
        let full = host("a", Tier::Full);
        let off = host("b", Tier::Off);
        assert_eq!(plan(Tier::Minimal, &full, &[]), Plan::Write { raise: false });
        assert_eq!(plan(Tier::Minimal, &off, &[]), Plan::NotSelected);
        let yes = [off.environment.clone()];
        assert_eq!(plan(Tier::Minimal, &off, &yes), Plan::Write { raise: true });
        let locked = Host { reach: Reach::Locked, ..full };
        assert_eq!(plan(Tier::Off, &locked, &yes), Plan::OutOfReach);
    }

    #[test]
    fn a_paused_server_is_not_raised_to_full() {
        let paused = Host { paused: true, ..host("a", Tier::Minimal) };
        let yes = [paused.environment.clone()];
        assert_eq!(plan(Tier::Full, &paused, &yes), Plan::NotSelected);
        assert_eq!(step(Tier::Full, Tier::Full, &[paused]), Step::Nothing);
    }

    #[test]
    fn questions_come_only_when_something_would_change() {
        let hosts = [host("a", Tier::Minimal)];
        assert_eq!(step(Tier::Off, Tier::Off, &[]), Step::Nothing);
        assert_eq!(step(Tier::Off, Tier::Off, &hosts), Step::ConfirmOff);
        assert_eq!(step(Tier::Minimal, Tier::Minimal, &hosts), Step::Nothing);
        assert_eq!(step(Tier::Minimal, Tier::Off, &hosts), Step::Review);
        assert_eq!(step(Tier::Full, Tier::Minimal, &hosts), Step::Apply);
        assert_eq!(step(Tier::Full, Tier::Full, &[host("b", Tier::Off)]), Step::Review);
    }

    #[test]
    fn a_review_starts_with_the_servers_that_can_send_more() {
        let paused = Host { paused: true, ..host("b", Tier::Off) };
        let hosts = [host("a", Tier::Off), paused];
        let ticked = preselected(Tier::Minimal, Tier::Off, &hosts);
        assert_eq!(ticked, [EnvironmentId::from("a")]);
        assert!(preselected(Tier::Minimal, Tier::Full, &hosts).is_empty());
    }
}
