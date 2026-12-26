//! Which accounts have which allowances, across machines and hubs.
//! Port of the account half of `packages/shared/src/usageLimits.ts`; `pools.rs` is the other.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::parse_time;
use t3_prefs::server::{self, AuthStatus, ServerProvider};

use crate::wire::{
    HubAccount, LimitSource, Limits, Ordered, ResetCredits, UnavailableReason, list,
};

/// What a machine's configuration says about limits.
#[derive(Clone, Debug)]
pub struct Machine {
    pub environment: EnvironmentId,
    pub label: String,
    pub logins: Vec<Login>,
    pub sources: Vec<LimitSource>,
}

/// An agent account signed in on a machine.
#[derive(Clone, Debug)]
pub struct Login {
    pub instance: String,
    pub driver: String,
    pub name: Option<String>,
    pub accent: Option<String>,
    pub enabled: bool,
    /// Installed and supported here, so its limits are worth showing.
    pub usable: bool,
    pub authenticated: bool,
    /// Signed in through ChatGPT, which shares a subscription but not its limits.
    pub shares_subscription: bool,
    pub email: Option<String>,
    pub workspace: Option<String>,
    pub plan: Option<String>,
    pub endpoint: Option<String>,
    pub limits: Option<Limits>,
}

impl Machine {
    pub fn read(app: &App, environment: &EnvironmentId) -> Self {
        let sources = server::config(app, environment).and_then(|c| c.get("usageLimitSources"));
        Self {
            environment: environment.clone(),
            label: app.environments.get(environment).map_or_else(String::new, |e| e.label.clone()),
            logins: server::providers(app, environment).iter().map(Login::read).collect(),
            sources: list(sources),
        }
    }
}

impl Login {
    fn read(provider: &ServerProvider) -> Self {
        let auth = |key: &str| Some(provider.auth.rest.get(key)?.as_str()?.to_owned());
        let limits = provider.rest.get("usageLimits");
        Self {
            instance: provider.instance_id.clone(),
            driver: provider.driver.clone(),
            name: provider.display_name.as_deref().and_then(filled),
            accent: provider.accent_color.clone(),
            enabled: provider.enabled,
            usable: provider.enabled
                && provider.installed
                && provider.availability.as_deref() != Some("unavailable"),
            authenticated: provider.auth.status == AuthStatus::Authenticated,
            shares_subscription: provider.auth.rest.get("subscriptionSharing")
                == Some(&Value::Bool(true)),
            email: provider.auth.email.clone(),
            workspace: auth("workspaceId"),
            plan: provider.auth.label.clone(),
            endpoint: auth("endpoint"),
            limits: limits.and_then(|limits| serde_json::from_value(limits.clone()).ok()),
        }
    }

    /// The limits to show for this login, readable or not.
    pub fn reported(&self) -> Option<&Limits> {
        self.limits.as_ref().filter(|_| self.usable)
    }
}

fn filled(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn readable(limits: &Limits) -> bool {
    !limits.needs_usage_access && limits.unavailable.is_none() && !limits.windows.is_empty()
}

pub fn checked(limits: &Limits) -> i64 {
    parse_time(&limits.checked_at).unwrap_or(0)
}

/// The account a reading belongs to, before its workspace is known.
fn identity(driver: &str, email: Option<&str>, limits: Option<&Limits>) -> Option<String> {
    if let Some(email) = email.and_then(filled) {
        return Some(format!("{driver}:{}", email.to_lowercase()));
    }
    let print = limits?.credential_fingerprint.as_ref()?;
    Some(format!("{driver}:credential:{print}"))
}

/// Tells accounts apart, so one read twice is shown once.
struct Resolver {
    workspaces: HashMap<String, HashSet<String>>,
}

impl Resolver {
    fn new(machines: &[Machine]) -> Self {
        let mut resolver = Self { workspaces: HashMap::new() };
        for machine in machines {
            for login in machine.logins.iter().filter(|login| login.enabled) {
                let key = identity(&login.driver, login.email.as_deref(), login.limits.as_ref());
                resolver.learn(key, login.workspace.as_ref());
            }
            for account in machine.sources.iter().flat_map(|source| &source.accounts) {
                let key = identity(
                    &account.driver,
                    account.email.as_deref(),
                    Some(&account.usage_limits),
                );
                resolver.learn(key, account.workspace_id.as_ref());
            }
        }
        resolver
    }

    fn learn(&mut self, key: Option<String>, workspace: Option<&String>) {
        if let (Some(key), Some(workspace)) = (key, workspace) {
            self.workspaces.entry(key).or_default().insert(workspace.clone());
        }
    }

    /// `None` when it could be any of several workspaces of one address.
    fn resolve(&self, key: Option<String>, workspace: Option<&String>) -> Option<String> {
        let key = key?;
        if let Some(workspace) = workspace {
            return Some(format!("{key}:{workspace}"));
        }
        match self.workspaces.get(&key) {
            None => Some(key),
            Some(known) if known.len() == 1 => known.iter().next().map(|w| format!("{key}:{w}")),
            Some(_) => None,
        }
    }

    fn login(&self, environment: &str, login: &Login) -> String {
        let key = identity(&login.driver, login.email.as_deref(), login.limits.as_ref());
        self.resolve(key, login.workspace.as_ref())
            .unwrap_or_else(|| format!("{environment}:{}", login.instance))
    }

    fn hub(&self, account: &HubAccount) -> Option<String> {
        let key = identity(&account.driver, account.email.as_deref(), Some(&account.usage_limits));
        self.resolve(key, account.workspace_id.as_ref())
    }

    fn hub_row(&self, environment: &str, source: &LimitSource, account: &HubAccount) -> String {
        self.hub(account).unwrap_or_else(|| {
            format!("{}:{}", hub_identity(environment, source), account_id(account))
        })
    }
}

fn account_id(account: &HubAccount) -> String {
    match &account.workspace_id {
        Some(workspace) => format!("{}:{workspace}", account.id),
        None => account.id.clone(),
    }
}

fn hub_account_name(account: &HubAccount) -> &str {
    let id = account.id.as_str();
    match id.len().checked_sub(5).and_then(|at| id.split_at_checked(at)) {
        Some((name, end)) if end.eq_ignore_ascii_case(".json") => name,
        _ => id,
    }
}

/// Source ids mean something only on their machine; a remote address names the same hub anywhere.
fn hub_identity(environment: &str, source: &LimitSource) -> String {
    match &source.endpoint {
        Some(endpoint) if !is_local(endpoint) => endpoint.clone(),
        _ => format!("{environment}:{}", source.id),
    }
}

/// Whether each machine would resolve `endpoint` to itself.
fn is_local(endpoint: &str) -> bool {
    let rest = endpoint.strip_prefix("http://").or_else(|| endpoint.strip_prefix("https://"));
    let host = rest.map(|rest| match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => rest.split([':', '/', '?', '#', '@']).next().unwrap_or_default(),
    });
    let host = host.unwrap_or_default().trim_end_matches('.').to_lowercase();
    let v6 = host.parse::<std::net::Ipv6Addr>().ok();
    let v4 = host.parse::<std::net::Ipv4Addr>().ok().or(v6.and_then(|ip| ip.to_ipv4_mapped()));
    host.is_empty()
        || host == "localhost"
        || host.ends_with(".localhost")
        || v4.is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
        || v6.is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

/// How to spend a banked reset.
#[derive(Clone, Debug, PartialEq)]
pub enum Redeem {
    Login { environment: EnvironmentId, instance: String },
    Hub { environment: EnvironmentId, source: String, account: String, credit: String },
}

impl Redeem {
    pub fn environment(&self) -> &EnvironmentId {
        match self {
            Self::Login { environment, .. } | Self::Hub { environment, .. } => environment,
        }
    }

    /// The payload of `provider.consumeResetCredit`, for one credit if the login offers a choice.
    pub fn payload(&self, credit: Option<&str>) -> Value {
        match self {
            Self::Login { instance, .. } => match credit {
                Some(credit) => json!({ "instanceId": instance, "creditId": credit }),
                None => json!({ "instanceId": instance }),
            },
            Self::Hub { source, account, credit, .. } => {
                json!({ "sourceId": source, "accountId": account, "creditId": credit })
            }
        }
    }
}

/// One account, wherever it was read.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub key: String,
    pub driver: String,
    pub name: Option<String>,
    pub email: Option<String>,
    pub plan: Option<String>,
    pub accent: Option<String>,
    /// Labels of the machines signed in to it. Empty when only a hub is.
    pub environments: Vec<(EnvironmentId, String)>,
    pub source: Option<String>,
    pub redeem: Option<Redeem>,
    pub limits: Limits,
}

/// An account as merged so far, with where each part of it was read last.
struct Row {
    account: Account,
    hub: Option<(i64, Redeem)>,
    credits: Option<(i64, ResetCredits, Option<Redeem>)>,
    plan: Option<(i64, String)>,
}

fn newer<T>(kept: &Option<(i64, T)>, at: i64) -> bool {
    kept.as_ref().is_none_or(|(known, _)| at > *known)
}

impl Row {
    fn new(account: Account) -> Self {
        let mut row = Self { account: account.clone(), hub: None, credits: None, plan: None };
        row.learn(&account);
        row
    }

    fn learn(&mut self, next: &Account) {
        let at = checked(&next.limits);
        // Redeeming through the hub also ends its pause on the account.
        if let Some(redeem @ Redeem::Hub { .. }) = &next.redeem
            && newer(&self.hub, at)
        {
            self.hub = Some((at, redeem.clone()));
        }
        if let Some(credits) = &next.limits.reset_credits
            && self.credits.as_ref().is_none_or(|(known, ..)| at > *known)
        {
            self.credits = Some((at, credits.clone(), next.redeem.clone()));
        }
        if let Some(plan) = &next.plan
            && newer(&self.plan, at)
        {
            self.plan = Some((at, plan.clone()));
        }
    }

    fn merge(&mut self, next: Account) {
        self.learn(&next);
        let own = |name: &Option<String>| {
            let known = driver_name(&self.account.driver);
            name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(known))
        };
        // A hub's address names the account better than the agent's default name.
        let hub_email =
            [&self.account, &next].iter().any(|a| a.environments.is_empty() && a.email.is_some());
        let given = [&self.account.name, &next.name]
            .into_iter()
            .find(|name| name.is_some() && !own(name))
            .or(Some(&self.account.name).filter(|name| name.is_some()))
            .unwrap_or(&next.name);
        let name = if hub_email && own(given) { None } else { given.clone() };

        let newer = checked(&next.limits) > checked(&self.account.limits);
        let account = &mut self.account;
        account.name = name;
        account.plan = self.plan.as_ref().map(|(_, plan)| plan.clone());
        account.accent = account.accent.take().or(next.accent);
        for environment in next.environments {
            if !account.environments.iter().any(|seen| seen.0 == environment.0) {
                account.environments.push(environment);
            }
        }
        account.source =
            account.source.take().or(next.source).filter(|_| account.environments.is_empty());
        let kept = account.redeem.take();
        account.redeem = match (&self.hub, &self.credits) {
            (Some((_, hub)), _) => Some(hub.clone()),
            (None, Some((_, _, redeem))) => redeem.clone(),
            (None, None) if newer => next.redeem.or(kept),
            (None, None) => kept.or(next.redeem),
        };
        if newer {
            account.limits = next.limits;
        }
        account.limits.reset_credits = self.credits.as_ref().map(|(_, credits, _)| credits.clone());
    }
}

/// Every account whose limits could be read, each once.
pub fn accounts(machines: &[Machine]) -> Vec<Account> {
    let resolver = Resolver::new(machines);
    let mut rows: Ordered<Option<Row>> = Ordered::default();
    let mut merge = |key: &str, next: Account| match rows.entry(key, || None) {
        Some(row) => row.merge(next),
        empty => *empty = Some(Row::new(next)),
    };
    for Machine { environment, label, logins, .. } in machines {
        for login in logins {
            let Some(limits) = login.reported().filter(|limits| readable(limits)) else { continue };
            merge(
                &resolver.login(environment, login),
                Account {
                    key: format!("{environment}:{}", login.instance),
                    driver: login.driver.clone(),
                    name: login.name.clone(),
                    email: login.email.clone(),
                    plan: login.plan.clone(),
                    accent: login.accent.clone(),
                    environments: vec![(environment.clone(), label.clone())],
                    source: None,
                    redeem: Some(Redeem::Login {
                        environment: environment.clone(),
                        instance: login.instance.clone(),
                    }),
                    limits: limits.clone(),
                },
            );
        }
    }
    for Machine { environment, label, sources, .. } in machines {
        for source in sources {
            let source_label = labelled(machines, label, &source.label);
            for account in &source.accounts {
                let limits = &account.usage_limits;
                if !readable(limits) {
                    continue;
                }
                let hub = match resolver.hub(account) {
                    Some(_) => format!("{environment}:{}", source.id),
                    None => hub_identity(environment, source),
                };
                let credit = limits.reset_credits.as_ref().and_then(|c| c.next_credit_id.clone());
                merge(
                    &resolver.hub_row(environment, source, account),
                    Account {
                        key: format!("{hub}:{}", account_id(account)),
                        driver: account.driver.clone(),
                        name: account.email.is_none().then(|| hub_account_name(account).to_owned()),
                        email: account.email.clone(),
                        plan: account.plan.clone(),
                        accent: None,
                        environments: Vec::new(),
                        source: Some(source_label.clone()),
                        redeem: credit.map(|credit| Redeem::Hub {
                            environment: environment.clone(),
                            source: source.id.clone(),
                            account: account.id.clone(),
                            credit,
                        }),
                        limits: limits.clone(),
                    },
                );
            }
        }
    }
    rows.items.into_iter().flatten().map(|row| row.account).collect()
}

/// `subject`, with the machine in front when there are several.
pub fn labelled(machines: &[Machine], machine: &str, subject: &str) -> String {
    if machines.len() > 1 { format!("{machine} · {subject}") } else { subject.to_owned() }
}

/// Hub accounts that could not be read and that no other reading shows, with their names.
pub fn unread_hub_accounts(machines: &[Machine]) -> Vec<(&HubAccount, String)> {
    let resolver = Resolver::new(machines);
    let mut shown = HashSet::new();
    let hub_rows = || {
        machines.iter().flat_map(|machine| {
            machine.sources.iter().flat_map(move |source| {
                source.accounts.iter().map(move |account| (&machine.environment, source, account))
            })
        })
    };
    for machine in machines {
        for login in &machine.logins {
            if login.reported().is_some_and(readable) {
                shown.insert(resolver.login(&machine.environment, login));
            }
        }
    }
    for (environment, source, account) in hub_rows() {
        if readable(&account.usage_limits) {
            shown.insert(resolver.hub_row(environment, source, account));
        }
    }
    let mut unread = Vec::new();
    for (environment, source, account) in hub_rows() {
        let reason = account.usage_limits.unavailable.as_ref().map(|u| u.reason);
        if reason == Some(UnavailableReason::ProbeFailed)
            && shown.insert(resolver.hub_row(environment, source, account))
        {
            let name = account.email.clone();
            unread.push((account, name.unwrap_or_else(|| hub_account_name(account).to_owned())));
        }
    }
    unread
}

/// A web address that reports allowances, freshest reading first when several machines have it.
pub fn web_sources(machines: &[Machine]) -> Vec<(String, LimitSource)> {
    let mut found: Ordered<(LimitSource, HashSet<&str>)> = Ordered::default();
    let mut keys = Vec::new();
    for machine in machines {
        for source in &machine.sources {
            if source.kind != "http" || source.quota_accounts.is_empty() {
                continue;
            }
            let key = hub_identity(&machine.environment, source);
            if found.get(&key).is_none() {
                keys.push(key.clone());
            }
            let (kept, labels) = found.entry(&key, || (source.clone(), HashSet::new()));
            labels.insert(&machine.label);
            if parse_time(&source.checked_at) > parse_time(&kept.checked_at) {
                *kept = source.clone();
            }
        }
    }
    let labelled = found.items.into_iter().map(|(mut source, labels)| {
        if machines.len() > 1 && labels.len() == 1 {
            source.label =
                format!("{} · {}", labels.into_iter().next().unwrap_or_default(), source.label);
        }
        source
    });
    keys.into_iter().zip(labelled).collect()
}

/// The name an agent goes by, and the one its instances have until renamed.
pub fn driver_name(driver: &str) -> &str {
    match driver {
        "antigravity" => "Antigravity",
        "codex" => "Codex",
        "claudeAgent" => "Claude",
        "cursor" => "Grok Build",
        "grok" => "Grok Build (legacy ACP)",
        "fx" => "fx",
        "githubCopilot" => "GitHub Copilot",
        "kiro" => "Kiro",
        "muse" => "Muse Code",
        "acpRegistry" => "ACP Registry",
        "pi" => "Pi",
        "opencode" => "OpenCode",
        other => other,
    }
}

/// The hubs `login` sends its requests through.
pub fn hubs_of<'a>(login: &Login, sources: &'a [LimitSource]) -> Vec<&'a LimitSource> {
    let Some(endpoint) = &login.endpoint else { return Vec::new() };
    sources.iter().filter(|source| source.origin.as_ref() == Some(endpoint)).collect()
}

/// The accounts of `hubs` that serve `model`: those that list it, else all of the driver.
pub fn routed(hubs: &[&LimitSource], driver: &str, model: Option<&str>) -> Vec<LimitSource> {
    // The 1M context mark is not part of the id a hub knows, nor is an effort in brackets when
    // the hub lists the model without it.
    let full = model.map(|model| match model.len().checked_sub(4) {
        Some(at) if model.is_char_boundary(at) && model[at..].eq_ignore_ascii_case("[1m]") => {
            &model[..at]
        }
        _ => model,
    });
    let base = full.map(|full| match full.strip_suffix(')').and_then(|open| open.rfind('(')) {
        Some(at) => &full[..at],
        None => full,
    });
    let accounts = || hubs.iter().flat_map(|hub| &hub.accounts);
    let lists = |account: &HubAccount, slug: Option<&str>| {
        slug.is_some_and(|slug| account.models.iter().flatten().any(|model| model == slug))
    };
    let slug = if accounts().any(|account| lists(account, base)) { base } else { full };
    let serving: HashSet<&str> =
        accounts().filter(|a| lists(a, slug)).map(|a| a.driver.as_str()).collect();
    let serves = |account: &HubAccount| match &account.models {
        // Hubs do not list aliases such as "opus", so without a match the driver decides.
        models if serving.is_empty() => {
            account.driver == driver && models.as_ref().is_none_or(|models| !models.is_empty())
        }
        Some(_) => lists(account, slug),
        None => serving.contains(account.driver.as_str()) || account.driver == driver,
    };
    hubs.iter()
        .map(|&hub| {
            let mut hub = hub.clone();
            hub.accounts.retain(&serves);
            hub
        })
        .collect()
}
