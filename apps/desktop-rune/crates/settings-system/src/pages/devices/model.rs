//! What a server says about its devices, and the lists of machines and services they come from.

use std::collections::{HashMap, HashSet};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_core::EnvironmentId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    #[default]
    Disabled,
    Idle,
    Installing,
    Starting,
    Ready,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Ios,
    Android,
}

impl Platform {
    pub const ALL: [Self; 2] = [Self::Ios, Self::Android];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ios => "iOS",
            Self::Android => "Android",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Availability {
    pub platform: Platform,
    pub available: bool,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub required_version: String,
    pub installed_versions: Vec<String>,
    pub running_version: Option<String>,
}

impl Version {
    /// The running one, else the one this app needs, else the newest installed.
    pub fn shown(&self) -> Option<&str> {
        let needed = self.installed_versions.iter().find(|v| **v == self.required_version);
        let parts = |version: &String| -> Vec<u64> {
            version.split(|c: char| !c.is_ascii_digit()).flat_map(str::parse).collect()
        };
        let newest = || self.installed_versions.iter().max_by_key(|version| parts(version));
        self.running_version.as_deref().or_else(|| needed.or_else(newest).map(String::as_str))
    }

    pub fn is_outdated(&self) -> bool {
        !self.installed_versions.contains(&self.required_version)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Tools {
    pub hub: Version,
    pub agent: Version,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Host {
    pub id: String,
    pub label: String,
    pub kind: String,
    pub platforms: Vec<Availability>,
    pub tools: Option<Tools>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostState {
    pub status: Status,
    pub detail: Option<String>,
    #[serde(default)]
    android_discovery_incomplete: bool,
    #[serde(default)]
    incomplete_platforms: Vec<Platform>,
}

impl HostState {
    /// Platforms whose latest list on a ready host may miss devices.
    pub fn incomplete(&self) -> Vec<Platform> {
        let missing = |platform: &Platform| {
            self.incomplete_platforms.contains(platform)
                || *platform == Platform::Android && self.android_discovery_incomplete
        };
        let ready = self.status == Status::Ready;
        Platform::ALL.into_iter().filter(|platform| ready && missing(platform)).collect()
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    pub supports_host_retry: bool,
    pub supports_tool_update: bool,
    pub supports_tool_inspection: bool,
    pub supports_eas_hosts: bool,
    pub supports_simlock_hosts: bool,
    pub host_status: Status,
    pub host_statuses: HashMap<String, HostState>,
    hosts: Vec<Host>,
    eas_hosts: Vec<Host>,
    simlock_hosts: Vec<Host>,
}

impl State {
    pub fn host(&self, id: &str) -> Option<&Host> {
        let all = self.hosts.iter().chain(&self.eas_hosts).chain(&self.simlock_hosts);
        all.into_iter().find(|host| host.id == id)
    }

    pub fn local(&self) -> Option<&Host> {
        self.hosts.iter().find(|host| host.kind == "local")
    }

    /// A machine without simulator tools never starts its own hub, so hosts elsewhere count too.
    pub fn is_busy(&self) -> bool {
        let mut all = vec![self.host_status];
        all.extend(self.host_statuses.values().map(|host| host.status));
        !all.contains(&Status::Ready)
            && all.iter().any(|status| matches!(status, Status::Installing | Status::Starting))
    }
}

/// A machine reached over SSH.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ssh {
    // Hosts saved before Expo hosts existed carry no kind.
    #[serde(default = "ssh")]
    pub(super) kind: String,
    pub id: String,
    pub label: String,
    pub target: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

fn ssh() -> String {
    "ssh".into()
}

impl Ssh {
    pub fn new(id: String) -> Self {
        let none = String::new;
        Self { kind: ssh(), id, label: none(), target: none(), identity_file: None, port: None }
    }

    /// Whether ssh can be asked for it: not empty, no spaces, and not an option.
    pub fn has_target(&self) -> bool {
        !self.target.is_empty()
            && !self.target.starts_with('-')
            && !self.target.contains(char::is_whitespace)
    }

    fn goes_where(&self, other: &Self) -> bool {
        (&self.target, self.port, &self.identity_file)
            == (&other.target, other.port, &other.identity_file)
    }

    /// What a connection check depends on.
    pub fn connection(&self) -> String {
        format!("{}\n{:?}\n{:?}", self.target, self.port, self.identity_file)
    }
}

/// Expo Simulators in the cloud.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eas {
    pub(super) kind: String,
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<String>,
    #[serde(default = "no_secret")]
    pub access_token: Value,
    #[serde(default = "thirty")]
    pub max_session_minutes: u32,
    #[serde(default = "ten")]
    pub idle_minutes: u32,
    #[serde(default = "two")]
    pub max_concurrent_sessions: u32,
}

/// A pool of devices behind a Simlock gateway.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Simlock {
    pub(super) kind: String,
    pub id: String,
    pub label: String,
    pub gateway_url: String,
    #[serde(default = "no_secret")]
    pub agent_token: Value,
    #[serde(default = "two")]
    pub max_leases: u32,
    #[serde(default = "sixty")]
    pub max_lease_minutes: u32,
}

fn no_secret() -> Value {
    Value::String(String::new())
}

fn two() -> u32 {
    2
}

fn ten() -> u32 {
    10
}

fn thirty() -> u32 {
    30
}

fn sixty() -> u32 {
    60
}

impl Eas {
    pub fn new(id: String, label: String) -> Self {
        Self {
            kind: "eas".into(),
            id,
            label,
            app_id: None,
            access_token: no_secret(),
            max_session_minutes: thirty(),
            idle_minutes: ten(),
            max_concurrent_sessions: two(),
        }
    }

    /// Why it cannot be saved.
    pub fn problem(&self) -> Option<&'static str> {
        if self.max_session_minutes > 0 && self.idle_minutes >= self.max_session_minutes {
            return Some("Idle minutes must be smaller than session minutes.");
        }
        let fits = !self.label.is_empty()
            && (1..=115).contains(&self.max_session_minutes)
            && (1..=60).contains(&self.idle_minutes)
            && (1..=20).contains(&self.max_concurrent_sessions);
        (!fits).then_some("Give the host a label and limits within the ranges shown.")
    }
}

impl Simlock {
    pub fn new(id: String) -> Self {
        Self {
            kind: "simlock".into(),
            id,
            label: "Simlock".into(),
            gateway_url: String::new(),
            agent_token: no_secret(),
            max_leases: two(),
            max_lease_minutes: sixty(),
        }
    }

    pub fn problem(&self) -> Option<&'static str> {
        if self.label.is_empty() {
            return Some("Give the host a label.");
        }
        if !is_origin(&self.gateway_url) {
            return Some(
                "Enter the gateway's origin, such as https://gateway.example.ts.net:4700.",
            );
        }
        let fits =
            (1..=20).contains(&self.max_leases) && (5..=240).contains(&self.max_lease_minutes);
        (!fits).then_some("Keep the limits within the ranges shown.")
    }
}

/// `https://host:port`, with at most a slash after it.
fn is_origin(url: &str) -> bool {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"));
    let host = rest.map(|rest| rest.strip_suffix('/').unwrap_or(rest));
    host.is_some_and(|host| {
        !host.is_empty() && !host.contains(|c: char| c == '/' || c.is_whitespace())
    })
}

pub trait Listed: Clone + Serialize + DeserializeOwned {
    fn id(&self) -> &str;
}

macro_rules! listed {
    ($($kind:ty),*) => {
        $(impl Listed for $kind {
            fn id(&self) -> &str {
                &self.id
            }
        })*
    };
}
listed!(Ssh, Eas, Simlock);

pub fn read<T: Listed>(saved: &[Value]) -> Vec<T> {
    saved.iter().filter_map(|host| T::deserialize(host).ok()).collect()
}

/// The list with `host` added or put in place of the one it replaces.
pub fn put<T: Listed>(mut hosts: Vec<T>, host: T) -> Vec<T> {
    match hosts.iter_mut().find(|other| other.id() == host.id()) {
        Some(other) => *other = host,
        None => hosts.push(host),
    }
    hosts
}

pub fn without<T: Listed>(mut hosts: Vec<T>, id: &str) -> Vec<T> {
    hosts.retain(|host| host.id() != id);
    hosts
}

/// One machine, and each server that lists it under its own id.
#[derive(Clone, Debug)]
pub struct Group {
    pub host: Ssh,
    pub members: Vec<(EnvironmentId, Ssh)>,
}

/// Joins the same machine across servers. `None` when it cannot be told which is which, and every
/// server keeps its own list.
pub fn group(lists: &[(EnvironmentId, Vec<Ssh>)]) -> Option<Vec<Group>> {
    let mut groups: Vec<Group> = Vec::new();
    let mut known: HashMap<&str, &Ssh> = HashMap::new();
    for (environment, hosts) in lists {
        let mut here = HashSet::new();
        for host in hosts {
            let another = known
                .get(host.id.as_str())
                .is_some_and(|other| !other.goes_where(host) || other.label != host.label);
            let group = groups.iter_mut().find(|group| group.host.goes_where(host));
            if another
                || !here.insert(host.connection())
                || group.as_ref().is_some_and(|group| group.host.label != host.label)
            {
                return None;
            }
            known.insert(&host.id, host);
            let member = (environment.clone(), host.clone());
            match group {
                Some(group) => group.members.push(member),
                None => groups.push(Group { host: host.clone(), members: vec![member] }),
            }
        }
    }
    Some(groups)
}

pub const GONE: &str = "This device host no longer exists.";
const AMBIGUOUS: &str =
    "Multiple hosts match this SSH destination. Select the environment to edit its hosts.";

/// One server's list after an edit. Another server holds the same machine under its own id, so it
/// is also found by where it goes.
pub fn update_ssh(
    mut hosts: Vec<Ssh>,
    host: &Ssh,
    edited: Option<&Ssh>,
) -> Result<Vec<Ssh>, &'static str> {
    let at = find(&hosts, edited.unwrap_or(host), edited)?;
    let at = match at {
        None if edited.is_some() => find_place(&hosts, host)?,
        at => at,
    };
    match at {
        Some(at) => hosts[at] = Ssh { id: hosts[at].id.clone(), ..host.clone() },
        None => hosts.push(host.clone()),
    }
    Ok(hosts)
}

pub fn remove_ssh(mut hosts: Vec<Ssh>, host: &Ssh) -> Result<Vec<Ssh>, &'static str> {
    if let Some(at) = find(&hosts, host, None)? {
        hosts.remove(at);
    }
    Ok(hosts)
}

fn find(hosts: &[Ssh], host: &Ssh, edited: Option<&Ssh>) -> Result<Option<usize>, &'static str> {
    if let Some(at) = hosts.iter().position(|other| other.id == host.id) {
        return Ok(Some(at));
    }
    let at = find_place(hosts, host)?;
    // Found only by where it goes and under another name, it was replaced and not renamed.
    if let (Some(at), Some(edited)) = (at, edited)
        && hosts[at].label != edited.label
    {
        return Err(GONE);
    }
    Ok(at)
}

fn find_place(hosts: &[Ssh], host: &Ssh) -> Result<Option<usize>, &'static str> {
    let mut same = hosts.iter().enumerate().filter(|(_, other)| other.goes_where(host));
    let first = same.next().map(|(at, _)| at);
    if same.next().is_some() { Err(AMBIGUOUS) } else { Ok(first) }
}

/// Whether another window removed a machine that is being edited. Saving would add it back.
pub fn is_gone(lists: &[Vec<Ssh>], original: &Ssh) -> bool {
    let is = |host: &Ssh| {
        host.id == original.id || host.label == original.label && host.goes_where(original)
    };
    !lists.is_empty() && !lists.iter().flatten().any(is)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(id: &str, label: &str, target: &str) -> Ssh {
        Ssh { label: label.into(), target: target.into(), ..Ssh::new(id.into()) }
    }

    #[test]
    fn the_same_machine_on_two_servers_is_one_row() {
        let lists = [
            ("a".into(), vec![host("1", "Mini", "me@mini")]),
            ("b".into(), vec![host("2", "Mini", "me@mini"), host("3", "Rack", "rack")]),
        ];
        let groups = group(&lists).unwrap();
        assert_eq!(groups.iter().map(|group| group.members.len()).collect::<Vec<_>>(), [2, 1]);
        let renamed = [lists[0].clone(), ("b".into(), vec![host("2", "Other", "me@mini")])];
        assert!(group(&renamed).is_none());
    }

    #[test]
    fn an_edit_reaches_the_same_machine_under_another_id() {
        let original = host("1", "Mini", "me@mini");
        let edited = host("1", "Mini", "me@new");
        let there = vec![host("2", "Mini", "me@mini")];
        let saved = update_ssh(there, &edited, Some(&original)).unwrap();
        assert_eq!(saved, [host("2", "Mini", "me@new")]);
        let replaced = vec![host("2", "Another", "me@mini")];
        assert_eq!(update_ssh(replaced, &edited, Some(&original)), Err(GONE));
        assert_eq!(update_ssh(Vec::new(), &edited, None).unwrap().len(), 1);
        assert!(is_gone(&[vec![host("9", "Rack", "rack")]], &original));
    }

    #[test]
    fn limits_and_addresses_are_checked_before_saving() {
        let mut expo = Eas::new("e".into(), "Expo".into());
        assert_eq!(expo.problem(), None);
        expo.idle_minutes = 30;
        assert!(expo.problem().unwrap().starts_with("Idle"));
        let mut pool = Simlock::new("s".into());
        assert!(pool.problem().is_some());
        for (url, fits) in [
            ("https://gate.ts.net:4700", true),
            ("http://gate/", true),
            ("https://gate/path", false),
            ("gate:4700", false),
        ] {
            pool.gateway_url = url.into();
            assert_eq!(pool.problem().is_none(), fits, "{url}");
        }
    }

    #[test]
    fn the_newest_version_is_by_number() {
        let version = Version {
            required_version: "2.0.0".into(),
            installed_versions: vec!["1.9.0".into(), "1.10.0".into()],
            running_version: None,
        };
        assert_eq!(version.shown(), Some("1.10.0"));
        assert!(version.is_outdated());
    }
}
