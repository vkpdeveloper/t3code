//! What the small meter beside a thread says: the allowances of the account the thread spends.
//! Port of `ThreadDetailsUsage.logic.ts`.

use std::rc::Rc;

use t3_core::{App, EnvironmentId};
use t3_prefs::{Translator, now_ms, parse_time, tr};

use crate::limits::{Account, Login, Machine, accounts, driver_name, hubs_of, readable, routed};
use crate::notices::limits_notice;
use crate::pools::{Pace, Pool, PoolWindow, ordered, pace, pools, remaining, time_left};
use crate::state::Usage;
use crate::wire::{LimitWindow, WindowKind};

const MINUTE: i64 = 60_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Low,
    Out,
}

/// One allowance, or one account's part of it.
#[derive(Clone, Debug)]
pub struct Reading {
    pub key: String,
    pub weekly: bool,
    pub id: String,
    pub label: String,
    /// Percent.
    pub left: i64,
    pub pace: Option<Pace>,
    pub time_left: Option<i64>,
    /// Runs out before it refills, at this rate.
    pub ahead: bool,
    pub tone: Tone,
    pub resets_at: Option<i64>,
    /// Percent of the pool the next reset gives back.
    pub restores: Option<i64>,
    pub accounts: usize,
    /// Whose it is, when others share the pool.
    pub name: Option<String>,
    pub hubs: Vec<String>,
    pub signed_in: bool,
    /// Drawn in place of a weekly allowance that several accounts share.
    pub members: Vec<Reading>,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub key: String,
    pub label: Option<String>,
    pub driver: String,
    /// The account of a web service these belong to.
    pub account: Option<String>,
    pub accounts: usize,
    pub readings: Vec<Reading>,
}

impl Group {
    /// The general weekly allowances, which stand for the group while it is folded.
    pub fn weekly(&self) -> impl Iterator<Item = &Reading> {
        // Claude also has weekly allowances for single models.
        let general = |reading: &&Reading| {
            self.account.is_some() || self.driver != "claudeAgent" || reading.id == "seven_day"
        };
        self.readings.iter().filter(|reading| reading.weekly).filter(general)
    }
}

#[derive(Clone, Debug)]
pub struct Meter {
    read: i64,
    pub driver: String,
    /// The account cannot be read until the person allows it.
    pub needs_access: bool,
    pub notice: Option<String>,
    pub groups: Vec<Group>,
}

fn tone(left: i64, ahead: bool) -> Tone {
    match left {
        ..=10 => Tone::Out,
        11..=20 => Tone::Low,
        _ if ahead => Tone::Low,
        _ => Tone::Plain,
    }
}

fn is_ahead(pace: Option<Pace>, left: i64, until_reset: Option<i64>) -> bool {
    pace == Some(Pace::Ahead) && left > 0 && until_reset.is_some_and(|at| left < at && at < 100)
}

fn single(key: String, window: &LimitWindow, now: i64) -> Reading {
    let (left, pace, time_left) = (remaining(window), pace(window, now), time_left(window, now));
    let ahead = is_ahead(pace, left, time_left);
    let resets_at = window.resets_at.as_deref().and_then(parse_time);
    Reading {
        key,
        weekly: window.kind == WindowKind::Weekly,
        id: window.id.clone(),
        label: window.label.clone(),
        left,
        pace,
        time_left,
        ahead,
        tone: tone(left, ahead),
        resets_at: resets_at.filter(|at| *at > now),
        restores: None,
        accounts: 1,
        name: None,
        hubs: Vec::new(),
        signed_in: false,
        members: Vec::new(),
    }
}

/// Where the figures of `accounts` come from: hubs by name, and whether this machine is signed in.
fn sources<'a>(accounts: impl Iterator<Item = &'a Account>) -> (Vec<String>, bool) {
    let mut hubs: Vec<String> = Vec::new();
    let mut signed_in = false;
    for account in accounts {
        match &account.source {
            _ if !account.environments.is_empty() => signed_in = true,
            Some(hub) if !hubs.contains(hub) => hubs.push(hub.clone()),
            _ => {}
        }
    }
    (hubs, signed_in)
}

fn pooled(pool: &Pool, window: &PoolWindow, now: i64) -> Reading {
    let key = format!("{}:{}", window.kind.as_str(), window.id);
    let weekly = window.kind == WindowKind::Weekly;
    let apart = weekly && pool.accounts.len() > 1;
    // The Usage page weights some plans by capacity. Here each account that reports counts once.
    let left = if apart && !window.members.is_empty() {
        let used: f64 = window.members.iter().map(|member| member.window.used_percent).sum();
        (100.0 - used / window.members.len() as f64).round() as i64
    } else {
        window.remaining
    };
    let next = window.next_refill(now);
    let next_window =
        next.and_then(|next| window.member(next.account)).map(|member| &member.window);
    // Ahead on average, but it may refill before it runs out.
    let ahead = is_ahead(window.pace, left, next_window.and_then(|next| time_left(next, now)));
    let of = |member: &crate::pools::Member| &pool.accounts[member.account];
    let (hubs, signed_in) = sources(window.members.iter().map(of));
    let members = window.members.iter().filter(|_| apart).map(|member| {
        let account = of(member);
        let (hubs, signed_in) = sources(std::iter::once(account));
        let name = account.name.clone().or_else(|| account.email.clone());
        let key = format!("{key}:{}", account.key);
        Reading { name, hubs, signed_in, ..single(key, &member.window, now) }
    });
    Reading {
        members: members.collect(),
        weekly,
        id: window.id.clone(),
        label: window.label.clone(),
        left,
        pace: window.pace,
        time_left: window.time_left,
        ahead,
        tone: tone(left, ahead),
        resets_at: next.map(|next| next.at),
        restores: next.map(|next| next.restores),
        accounts: window.members.len(),
        name: None,
        hubs,
        signed_in,
        key,
    }
}

/// The accounts a hub spends for this login, when its own limits cannot be read.
fn hub_pools(machine: &Machine, login: &Login, model: Option<&str>, now: i64) -> Vec<Pool> {
    let hubs = hubs_of(login, &machine.sources);
    let sources = routed(&hubs, &login.driver, model);
    let served: Vec<_> = sources
        .iter()
        .flat_map(|source| &source.accounts)
        .filter(|account| readable(&account.usage_limits))
        .collect();
    let lower = |email: &Option<String>| email.as_ref().map(|email| email.to_lowercase());
    // A login joins only as a fresher reading of an account the hub sends requests to.
    let is_served = |login: &Login| {
        served.iter().any(|account| {
            account.driver == login.driver
                && account.workspace_id == login.workspace
                && account.email.is_some()
                && lower(&account.email) == lower(&login.email)
        })
    };
    if served.is_empty() {
        return Vec::new();
    }
    let logins = machine.logins.iter().filter(|login| is_served(login)).cloned().collect();
    let alone = Machine { label: String::new(), logins, sources, ..machine.clone() };
    pools(accounts(&[alone]), now)
}

pub fn resolve(
    tr: &Translator,
    machine: &Machine,
    instance: &str,
    model: Option<&str>,
    now: i64,
) -> Option<Meter> {
    let login = machine.logins.iter().find(|login| login.instance == instance)?;
    let quotas = machine.sources.iter().filter(|source| source.kind == "http").flat_map(|source| {
        let own = |account: &&crate::wire::QuotaAccount| {
            account.provider_instance_id.as_deref() == Some(instance)
        };
        source.quota_accounts.iter().filter(own).map(move |account| (source, account))
    });
    let quotas: Vec<_> = quotas.collect();
    let own = login.limits.as_ref();
    if own.is_none() && quotas.is_empty() {
        return None;
    }
    let notice = own.and_then(|own| limits_notice(tr, own));
    let pools = match notice {
        Some(_) => hub_pools(machine, login, model, now),
        None => Vec::new(),
    };
    let mut groups: Vec<Group> = pools
        .iter()
        .map(|pool| Group {
            key: pool.driver.clone(),
            label: None,
            driver: pool.driver.clone(),
            account: None,
            accounts: pool.accounts.len(),
            readings: pool.shown().into_iter().map(|window| pooled(pool, window, now)).collect(),
        })
        .filter(|group| !group.readings.is_empty())
        .collect();
    let notice = notice.filter(|_| pools.is_empty());
    if let Some(own) = own.filter(|_| pools.is_empty() && notice.is_none()) {
        let windows = ordered(&login.driver, &own.windows);
        let reading = |window: &LimitWindow| {
            single(format!("{}:{}", window.kind.as_str(), window.id), window, now)
        };
        if !windows.is_empty() {
            groups.push(Group {
                key: login.driver.clone(),
                label: login.name.clone(),
                driver: login.driver.clone(),
                account: None,
                accounts: 1,
                readings: windows.iter().map(reading).collect(),
            });
        }
    }
    for (source, account) in quotas {
        let key = format!("{}:{}", login.driver, account.label);
        let readings = account.windows.iter().map(|window| {
            single(format!("{}:{}:{}", source.id, account.id, window.id), window, now)
        });
        match groups.iter_mut().find(|group| group.key == key) {
            Some(group) => group.readings.extend(readings),
            None => groups.push(Group {
                key,
                label: login.name.clone(),
                driver: login.driver.clone(),
                account: Some(account.label.clone()),
                accounts: 1,
                readings: readings.collect(),
            }),
        }
    }
    Some(Meter {
        read: now,
        driver: login.driver.clone(),
        needs_access: own.is_some_and(|own| own.needs_usage_access) && notice.is_some(),
        notice: notice.filter(|_| groups.is_empty()),
        groups,
    })
}

/// The meter for an account, worked out again once a minute and whenever a server says more.
pub fn read(
    app: &App,
    environment: &EnvironmentId,
    instance: &str,
    model: Option<&str>,
) -> Option<Rc<Meter>> {
    let now = now_ms() / MINUTE * MINUTE;
    let usage = app.try_get::<Usage>()?;
    let key = format!("{environment}\n{instance}\n{}", model.unwrap_or_default());
    if let Some(Some(known)) = usage.meters.borrow().get(&key)
        && known.read == now
    {
        return Some(known.clone());
    }
    let machine = Machine::read(app, environment);
    let meter = resolve(&tr(app), &machine, instance, model, now).map(Rc::new);
    usage.meters.borrow_mut().insert(key, meter.clone());
    meter
}

impl Group {
    pub fn title(&self) -> String {
        self.label.clone().unwrap_or_else(|| driver_name(&self.driver).to_owned())
    }
}
