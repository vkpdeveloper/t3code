//! Adds the allowances of several accounts of one agent into one figure, and says whether they
//! are being spent faster than they refill. Port of the pool half of `usageLimits.ts`.

use std::cmp::Ordering;

use t3_prefs::parse_time;

use crate::limits::{Account, checked};
use crate::wire::{LimitWindow, Ordered, WindowKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Ahead,
    On,
    Under,
}

/// One account's part of a pooled allowance.
#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    /// Its place in [`Pool::accounts`].
    pub account: usize,
    pub window: LimitWindow,
    /// How much of its own allowance comes back at the reset.
    pub refill: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Refill {
    pub account: usize,
    pub at: i64,
    /// Share of the whole pool, in percent.
    pub restores: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PoolWindow {
    pub id: String,
    pub kind: WindowKind,
    pub label: String,
    pub members: Vec<Member>,
    pub remaining: i64,
    pub pace: Option<Pace>,
    /// Percent of the window still to come.
    pub time_left: Option<i64>,
    /// Soonest first.
    pub refills: Vec<Refill>,
}

impl PoolWindow {
    pub fn member(&self, account: usize) -> Option<&Member> {
        self.members.iter().find(|member| member.account == account)
    }

    /// The next reset that gives anything back.
    pub fn next_refill(&self, now: i64) -> Option<&Refill> {
        let pooled = self.members.len() > 1;
        self.refills.iter().find(|refill| refill.at > now && (!pooled || refill.restores > 0))
    }
}

/// The accounts of one agent and the allowances they share.
#[derive(Clone, Debug, PartialEq)]
pub struct Pool {
    pub driver: String,
    pub accounts: Vec<Account>,
    pub windows: Vec<PoolWindow>,
}

pub fn remaining(window: &LimitWindow) -> i64 {
    (100.0 - window.used_percent.clamp(0.0, 100.0)).round() as i64
}

pub fn resets_at(window: &LimitWindow) -> Option<i64> {
    parse_time(window.resets_at.as_deref()?)
}

fn elapsed(window: &LimitWindow, now: i64) -> Option<f64> {
    let length = window.window_duration_mins? * 60_000.0;
    let left = (resets_at(window)? - now) as f64;
    (length > 0.0).then(|| ((length - left) / length).clamp(0.0, 1.0))
}

/// Percent of the window still to come, which is also where even spending would stand.
pub fn time_left(window: &LimitWindow, now: i64) -> Option<i64> {
    elapsed(window, now).map(|elapsed| ((1.0 - elapsed) * 100.0).round() as i64)
}

pub fn pace(window: &LimitWindow, now: i64) -> Option<Pace> {
    elapsed(window, now).map(|elapsed| pace_of(window.used_percent, elapsed))
}

fn pace_of(used: f64, elapsed: f64) -> Pace {
    match used - elapsed * 100.0 {
        gap if gap > 5.0 => Pace::Ahead,
        gap if gap < -5.0 => Pace::Under,
        _ => Pace::On,
    }
}

/// Antigravity meters each family of models apart; its families stay together, Gemini first.
fn family(window: &LimitWindow) -> (u8, String) {
    let label = window.label.trim().to_lowercase();
    let group = match label.find(" · ") {
        Some(at) if at > 0 => Some(&label[..at]),
        _ => label.strip_suffix(" session").or_else(|| label.strip_suffix(" weekly")),
    };
    let group = group.map(str::trim).filter(|group| !group.is_empty());
    let id = window.id.to_lowercase();
    let prefix = id.rsplit_once('-').filter(|(a, b)| !a.is_empty() && !b.is_empty()).map(|p| p.0);
    let named = |test: &dyn Fn(&str) -> bool| group.is_some_and(test);
    if prefix.is_some_and(|p| p == "gemini" || p.starts_with("gemini-"))
        || matches!(label.as_str(), "session" | "weekly")
        || label.starts_with("gemini ")
        || named(&|group| group.starts_with("gemini"))
    {
        return (0, prefix.unwrap_or("gemini").to_owned());
    }
    if prefix.is_some_and(|p| p == "3p" || p.starts_with("3p-"))
        || label.starts_with("claude and gpt ")
        || named(&|group| group.contains("claude") || group.contains("gpt"))
    {
        return (1, prefix.unwrap_or("3p").to_owned());
    }
    let key = prefix.or(group.filter(|group| *group != "antigravity")).unwrap_or(&id);
    (2, key.to_owned())
}

fn compare(driver: &str, left: &LimitWindow, right: &LimitWindow) -> Ordering {
    if driver == "antigravity" {
        return family(left)
            .cmp(&family(right))
            .then(left.kind.cmp(&right.kind))
            .then_with(|| left.id.cmp(&right.id));
    }
    left.kind.cmp(&right.kind)
}

/// The windows in the order their agent shows them.
pub fn ordered(driver: &str, windows: &[LimitWindow]) -> Vec<LimitWindow> {
    let mut windows = windows.to_vec();
    if driver == "antigravity" {
        windows.sort_by(|a, b| compare(driver, a, b));
    }
    windows
}

/// Codex ids name slots, not allowances, except its credit cap.
fn pool_key(driver: &str, window: &LimitWindow) -> String {
    if driver == "codex" && window.id != "individual" {
        window.kind.as_str().to_owned()
    } else {
        format!("{}:{}", window.kind.as_str(), window.id)
    }
}

/// How large a plan's allowance is next to its siblings, where the agent publishes that.
fn capacity(account: &Account, kind: WindowKind) -> Option<f64> {
    let plan = account.plan.as_deref()?;
    match (account.driver.as_str(), kind, plan) {
        ("codex", WindowKind::Session | WindowKind::Weekly, plan) => match plan {
            "ChatGPT Plus Subscription" => Some(1.0),
            "ChatGPT Pro 100 Subscription" => Some(5.0),
            "ChatGPT Pro 200 Subscription" => Some(20.0),
            _ => None,
        },
        // Claude's multipliers are only about the session.
        ("claudeAgent", WindowKind::Session, plan) => match plan {
            "Pro" => Some(1.0),
            "Max" => Some(5.0),
            "Ultra" => Some(20.0),
            _ => None,
        },
        _ => None,
    }
}

/// A spent week blocks the session too, whatever the session says it has left.
fn member(account: &Account, at: usize, reported: &LimitWindow, now: i64) -> Member {
    let spent = account.limits.windows.iter().find(|window| {
        reported.kind == WindowKind::Session
            && !window.overage_allowed
            && window.used_percent >= 100.0
            && match account.driver.as_str() {
                "claudeAgent" => window.id == "seven_day",
                "codex" => window.kind == WindowKind::Weekly,
                _ => false,
            }
    });
    let Some(weekly) = spent else {
        return Member { account: at, window: reported.clone(), refill: reported.used_percent };
    };
    let cutoff = now.max(checked(&account.limits));
    let clocks = (resets_at(weekly), resets_at(reported));
    // With a stale or missing clock nobody can say when the blocked allowance opens again.
    let (resets_at, refill) = match clocks {
        (Some(week), Some(session)) if week > cutoff && session > cutoff => {
            if session <= week {
                (weekly.resets_at.clone(), 100.0)
            } else if reported.used_percent >= 100.0 {
                (reported.resets_at.clone(), 100.0)
            } else {
                (weekly.resets_at.clone(), 100.0 - reported.used_percent.max(0.0))
            }
        }
        _ => (None, 0.0),
    };
    let window = LimitWindow {
        used_percent: 100.0,
        resets_at,
        window_duration_mins: None,
        ..reported.clone()
    };
    Member { account: at, window, refill }
}

fn pool_windows(driver: &str, accounts: &[Account], now: i64) -> Vec<PoolWindow> {
    let mut pools: Ordered<(String, Vec<Member>)> = Ordered::default();
    for (at, account) in accounts.iter().enumerate() {
        for reported in &account.limits.windows {
            let member = member(account, at, reported, now);
            let shared = pool_key(driver, reported);
            let taken = pools
                .get(&shared)
                .is_some_and(|(_, members)| members.iter().any(|m| m.account == at));
            let key =
                if taken { format!("{}:{}", reported.kind.as_str(), reported.id) } else { shared };
            pools.entry(&key, || (key.clone(), Vec::new())).1.push(member);
        }
    }
    let mut windows: Vec<(LimitWindow, PoolWindow)> = pools
        .items
        .into_iter()
        .map(|(key, members)| {
            let first = members[0].window.clone();
            let window = pool_window(driver, key, &first, members, accounts, now);
            (first, window)
        })
        .collect();
    windows.sort_by(|(a, _), (b, _)| compare(driver, a, b));
    windows.into_iter().map(|(_, window)| window).collect()
}

fn pool_window(
    driver: &str,
    key: String,
    first: &LimitWindow,
    members: Vec<Member>,
    accounts: &[Account],
    now: i64,
) -> PoolWindow {
    // One unknown plan makes the accounts incomparable, so then each counts once.
    let capacities: Option<Vec<f64>> =
        members.iter().map(|member| capacity(&accounts[member.account], first.kind)).collect();
    let weights = capacities.unwrap_or_else(|| vec![1.0; members.len()]);
    let total: f64 = weights.iter().sum();

    // Summed from the smallest and rounded past float noise, so the order of the accounts
    // cannot change the figure.
    let mut parts: Vec<f64> = members
        .iter()
        .zip(&weights)
        .map(|(member, weight)| member.window.used_percent * weight)
        .collect();
    parts.sort_by(f64::total_cmp);
    let used = (parts.iter().sum::<f64>() / total * 1e9).round() / 1e9;
    let used = used.clamp(0.0, 100.0);

    // Only windows with a clock have a pace.
    let (mut spent, mut passed, mut timed) = (0.0, 0.0, 0.0);
    for (member, weight) in members.iter().zip(&weights) {
        if let Some(elapsed) = elapsed(&member.window, now) {
            spent += member.window.used_percent * weight;
            passed += elapsed * weight;
            timed += weight;
        }
    }
    let elapsed = (timed > 0.0).then(|| passed / timed);

    let mut refills: Vec<Refill> = members
        .iter()
        .zip(&weights)
        .filter_map(|(member, weight)| {
            Some(Refill {
                account: member.account,
                at: resets_at(&member.window)?,
                restores: (member.refill * weight / total).round() as i64,
            })
        })
        .collect();
    refills.sort_by_key(|refill| refill.at);
    PoolWindow {
        id: if driver == "codex" { key } else { first.id.clone() },
        kind: first.kind,
        label: first.label.clone(),
        members,
        remaining: (100.0 - used).round() as i64,
        pace: elapsed.map(|elapsed| pace_of(spent / timed, elapsed)),
        time_left: elapsed.map(|elapsed| ((1.0 - elapsed) * 100.0).round() as i64),
        refills,
    }
}

/// Groups accounts by agent, the one that refills first in front.
pub fn pools(accounts: Vec<Account>, now: i64) -> Vec<Pool> {
    let mut drivers: Ordered<Pool> = Ordered::default();
    for account in accounts {
        let driver = account.driver.clone();
        drivers
            .entry(&driver, || Pool {
                driver: driver.clone(),
                accounts: Vec::new(),
                windows: Vec::new(),
            })
            .accounts
            .push(account);
    }
    let mut pools = drivers.items;
    for pool in &mut pools {
        let driver = pool.driver.as_str();
        let windows = pool.accounts.iter().flat_map(|account| &account.limits.windows);
        // The first of equals, as a stable sort would leave in front.
        let leading = windows.min_by(|a, b| compare(driver, a, b)).map(|w| pool_key(driver, w));
        pool.accounts.sort_by_cached_key(|account| {
            let window = account
                .limits
                .windows
                .iter()
                .find(|window| Some(pool_key(driver, window)) == leading)
                .and_then(|window| resets_at(&member(account, 0, window, now).window));
            let name = account.name.as_ref().or(account.email.as_ref()).unwrap_or(&account.key);
            (window.unwrap_or(i64::MAX), name.to_lowercase(), account.key.clone())
        });
        pool.windows = pool_windows(driver, &pool.accounts, now);
    }
    pools
}

const CURSOR_TOTAL: &str = "totalPercentUsed";
const CURSOR_OWN: &str = "autoPercentUsed";
const CURSOR_OTHER: &str = "apiPercentUsed";

impl Pool {
    fn window(&self, id: &str) -> Option<&PoolWindow> {
        self.windows.iter().find(|window| window.id == id)
    }

    /// Whether Cursor reports its own models' allowance a second time as the total.
    fn repeats_total(&self) -> bool {
        let (Some(total), Some(own), 2) =
            (self.window(CURSOR_TOTAL), self.window(CURSOR_OWN), self.windows.len())
        else {
            return false;
        };
        total.members.len() == own.members.len()
            && total.members.iter().all(|member| {
                self.accounts[member.account].limits.windows.iter().any(|window| {
                    window.id == own.id
                        && window.kind == own.kind
                        && window.used_percent == member.window.used_percent
                        && window.resets_at == member.window.resets_at
                })
            })
    }

    /// The windows worth a card: Cursor's total says nothing next to its two parts.
    pub fn shown(&self) -> Vec<&PoolWindow> {
        if self.driver != "cursor" {
            return self.windows.iter().collect();
        }
        let split = self.window(CURSOR_OWN).is_some() && self.window(CURSOR_OTHER).is_some();
        let hide_total = split || self.repeats_total();
        let mut shown: Vec<&PoolWindow> =
            self.windows.iter().filter(|w| !hide_total || w.id != CURSOR_TOTAL).collect();
        shown.sort_by_key(|window| {
            let order = [CURSOR_TOTAL, CURSOR_OWN, CURSOR_OTHER];
            order.iter().position(|id| *id == window.id).unwrap_or(order.len())
        });
        shown
    }

    /// The source text of a window's name and explanation. No name means the figure is all
    /// there is to say.
    pub fn describe<'a>(&self, window: &'a PoolWindow) -> (Option<&'a str>, Option<&'static str>) {
        let known = match window.id.as_str() {
            _ if self.driver != "cursor" => None,
            CURSOR_TOTAL => Some(("Overall", "All usage on your plan this billing cycle.")),
            CURSOR_OWN => Some(("Cursor Models", "Grok, Composer, and Auto use this allowance.")),
            CURSOR_OTHER => Some((
                "Other Models",
                "Usage allowance for third-party models such as Claude, GPT, and Gemini.",
            )),
            _ => None,
        };
        match known {
            None => (Some(&window.label), None),
            Some(_)
                if (self.windows.len() == 1 && window.id == CURSOR_TOTAL)
                    || self.repeats_total() =>
            {
                (None, None)
            }
            Some((label, description)) => (Some(label), Some(description)),
        }
    }
}
