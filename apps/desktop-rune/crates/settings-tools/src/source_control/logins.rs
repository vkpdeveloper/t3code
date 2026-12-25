//! Which login each host, owner and repository uses.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::common::{list, optional};

pub type Rules = BTreeMap<String, String>;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Choice {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub owners: Rules,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub repositories: Rules,
}

impl Default for Choice {
    fn default() -> Self {
        Self { enabled: true, account: None, owners: Rules::new(), repositories: Rules::new() }
    }
}

pub type Hosts = BTreeMap<String, Choice>;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    Owner,
    Repository,
}

impl Choice {
    pub fn rules(&self, rule: Rule) -> &Rules {
        match rule {
            Rule::Owner => &self.owners,
            Rule::Repository => &self.repositories,
        }
    }

    /// Sets the login for an owner or an `owner/name` repository, or clears it.
    pub fn set_rule(&mut self, rule: Rule, name: &str, account: Option<String>) {
        let rules = match rule {
            Rule::Owner => &mut self.owners,
            Rule::Repository => &mut self.repositories,
        };
        let name = name.trim().to_lowercase();
        match account {
            Some(account) => rules.insert(name, account),
            None => rules.remove(&name),
        };
    }
}

/// The saved settings of a host kind that keeps logins per hostname.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    pub hosts: Hosts,
    /// Hostname to a stored marker or a secret provider reference.
    pub tokens: Map<String, Value>,
    pub sign_ins: Map<String, Value>,
}

impl Saved {
    pub fn read(value: Option<&Value>) -> Self {
        value.and_then(|value| Self::deserialize(value).ok()).unwrap_or_default()
    }
}

pub fn is_token(value: &Value) -> bool {
    value.is_object() || value.as_str().is_some_and(|text| !text.is_empty())
}

/// Every host's choice after changing one. A host left on its defaults drops out.
pub fn with_choice(hosts: &Hosts, host: &str, change: impl FnOnce(&mut Choice)) -> Hosts {
    let mut hosts = hosts.clone();
    let choice = hosts.entry(host.to_owned()).or_default();
    change(choice);
    if *choice == Choice::default() {
        hosts.remove(host);
    }
    hosts
}

/// One host with the logins its command line tool holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub host: String,
    pub active: Option<String>,
    pub selectable: Vec<String>,
    /// Login and why it fails, when the tool said.
    pub broken: Vec<(String, Option<String>)>,
    pub variable: Option<String>,
}

/// The discovered hosts, then every other host with saved rules, so those can still be cleared.
pub fn groups(auth: &Value, hosts: &Hosts) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut active = Vec::new();
    for entry in list(auth, "accounts") {
        let host = entry["host"].as_str().unwrap_or_default();
        let at = groups.iter().position(|group| group.host == host).unwrap_or_else(|| {
            groups.push(Group { host: host.to_owned(), ..Group::default() });
            groups.len() - 1
        });
        let group = &mut groups[at];
        let account = entry["account"].as_str().unwrap_or_default().to_owned();
        if let Some(variable) = optional(&entry["environmentVariable"]) {
            group.variable.get_or_insert(variable);
        } else if entry["authenticated"] == true {
            if entry["active"] == true {
                active.push((at, account.clone()));
            }
            group.selectable.push(account);
        } else {
            group.broken.push((account, optional(&entry["error"])));
        }
    }
    for (at, group) in groups.iter_mut().enumerate() {
        let chosen = active.iter().find(|(of, _)| *of == at).map(|(_, account)| account.clone());
        group.active = chosen.or_else(|| group.selectable.first().cloned());
    }
    let saved = hosts.iter().filter(|(host, choice)| {
        let ruled = !choice.owners.is_empty() || !choice.repositories.is_empty();
        ruled && !groups.iter().any(|group| group.host == **host)
    });
    let saved: Vec<_> =
        saved.map(|(host, _)| Group { host: host.clone(), ..Group::default() }).collect();
    groups.extend(saved);
    groups
}

/// Owners and `owner/name` repositories on the host that have no rule yet, both sorted.
pub fn candidates(repositories: &[String], choice: &Choice) -> (Vec<String>, Vec<String>) {
    let mut repositories = repositories.to_vec();
    repositories.sort();
    repositories.dedup();
    let owner = |name: &String| name.split('/').next().map(str::to_owned);
    let mut owners: Vec<_> = repositories.iter().filter_map(owner).collect();
    owners.dedup();
    owners.retain(|name| !choice.owners.contains_key(name));
    repositories.retain(|name| !choice.repositories.contains_key(name));
    (owners, repositories)
}

/// The login a repository uses: its own rule, its owner's, the host's, then the tool's.
pub fn effective(group: &Group, choice: &Choice, repository: &str) -> Option<String> {
    let owner = repository.split('/').next().unwrap_or_default();
    let chosen =
        [choice.repositories.get(repository), choice.owners.get(owner), choice.account.as_ref()];
    let usable = |account: &&String| group.selectable.contains(account);
    chosen.into_iter().flatten().find(usable).or(group.active.as_ref()).cloned()
}

/// The login a new rule starts on: the first that differs from what is used now.
pub fn new_rule_login(group: &Group, choice: &Choice, rule: Rule, name: &str) -> Option<String> {
    let current = effective(group, choice, if rule == Rule::Owner { "" } else { name });
    let other = group.selectable.iter().find(|account| Some(*account) != current.as_ref());
    other.or(group.selectable.first()).cloned()
}

pub fn hosts_patch(kind: &str, hosts: &Hosts) -> Value {
    json!({"sourceControlHosts": {kind: {"hosts": hosts}}})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auth() -> Value {
        json!({"accounts": [
            {"host": "github.com", "account": "work", "active": false, "authenticated": true},
            {"host": "github.com", "account": "home", "active": true, "authenticated": true},
            {"host": "github.com", "account": "old", "active": false, "authenticated": false,
             "error": "expired"},
            {"host": "github.com", "account": "ci", "active": false, "authenticated": true,
             "environmentVariable": "GH_TOKEN"},
        ]})
    }

    #[test]
    fn logins_are_grouped_by_host() {
        let ruled =
            Choice { owners: Rules::from([("acme".into(), "x".into())]), ..Choice::default() };
        let hosts =
            Hosts::from([("ghe.test".into(), ruled), ("off.test".into(), Choice::default())]);
        let groups = groups(&auth(), &hosts);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].active.as_deref(), Some("home"));
        assert_eq!(groups[0].selectable, ["work", "home"]);
        assert_eq!(groups[0].broken, [("old".into(), Some("expired".into()))]);
        assert_eq!(groups[0].variable.as_deref(), Some("GH_TOKEN"));
        assert_eq!(groups[1].host, "ghe.test");
    }

    #[test]
    fn a_host_on_its_defaults_is_not_saved() {
        let hosts = with_choice(&Hosts::new(), "github.com", |choice| choice.enabled = false);
        assert_eq!(json!(hosts), json!({"github.com": {"enabled": false}}));
        assert!(with_choice(&hosts, "github.com", |choice| choice.enabled = true).is_empty());
    }

    #[test]
    fn the_narrowest_usable_rule_wins() {
        let group = groups(&auth(), &Hosts::new()).remove(0);
        let mut choice = Choice::default();
        assert_eq!(effective(&group, &choice, "acme/app").as_deref(), Some("home"));
        let login = new_rule_login(&group, &choice, Rule::Owner, "acme");
        assert_eq!(login.as_deref(), Some("work"));
        choice.set_rule(Rule::Owner, " Acme ", login);
        choice.set_rule(Rule::Repository, "acme/app", Some("gone".into()));
        assert_eq!(effective(&group, &choice, "acme/app").as_deref(), Some("work"));
        let names = ["acme/app".to_owned(), "zed/x".to_owned(), "acme/lib".to_owned()];
        let (owners, repositories) = candidates(&names, &choice);
        assert_eq!(owners, ["zed"]);
        assert_eq!(repositories, ["acme/lib", "zed/x"]);
    }
}
