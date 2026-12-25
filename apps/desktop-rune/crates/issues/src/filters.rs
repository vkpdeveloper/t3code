//! What the list is narrowed to, how that is asked of each server, and the saved views of it.

use std::collections::HashSet;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::EnvironmentId;
use t3_store::Project;

use crate::links;
use crate::list::Page;
use crate::model::{IssueRef, ScopeRef};

pub const PAGE_SIZE: u32 = 50;
const TEXT_MAX: usize = 200;
const LABELS_MAX: usize = 20;
const HIDDEN_MAX: usize = 1000;
pub const VIEW_NAME_MAX: usize = 80;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Involvement {
    #[default]
    All,
    Assigned,
    Authored,
    Mentioned,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StateFilter {
    #[default]
    Open,
    Closed,
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    #[default]
    Updated,
    Created,
}

/// The list controls, under the names the web app saves them by.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    pub who: Involvement,
    pub status: StateFilter,
    /// Projects left out of the list, so a project added later shows.
    pub hide_projects: Vec<(EnvironmentId, Arc<str>)>,
    pub host: Option<String>,
    pub q: String,
    pub label: Vec<String>,
    pub assignee: Option<String>,
    pub order: Order,
}

impl Filters {
    /// Within the limits the server accepts.
    pub fn bounded(mut self) -> Self {
        let text =
            |value: String| value.chars().take(TEXT_MAX).collect::<String>().trim().to_owned();
        let some = |value: Option<String>| value.map(text).filter(|value| !value.is_empty());
        self.hide_projects.truncate(HIDDEN_MAX);
        self.host = some(self.host);
        self.q = text(self.q);
        self.label = self.label.into_iter().map(text).filter(|name| !name.is_empty()).collect();
        self.label.truncate(LABELS_MAX);
        self.assignee = some(self.assignee);
        self
    }

    /// The same list, however its labels and projects were picked.
    pub fn same_list(&self, other: &Self) -> bool {
        let sorted = |filters: &Self| {
            let mut filters = filters.clone().bounded();
            filters.label.sort();
            filters.hide_projects.sort();
            filters
        };
        sorted(self) == sorted(other)
    }

    /// How many filters narrow the list, for the Filters button.
    pub fn active(&self) -> usize {
        usize::from(self.status != StateFilter::default())
            + usize::from(self.who != Involvement::default())
            + usize::from(!self.hide_projects.is_empty())
            + usize::from(self.assignee.is_some())
            + self.label.len()
    }

    pub fn hides(&self, environment: &str, project: &str) -> bool {
        self.hide_projects.iter().any(|(env, id)| **env == *environment && **id == *project)
    }

    pub fn toggle_project(&mut self, environment: &EnvironmentId, project: &Arc<str>) {
        let pair = (environment.clone(), project.clone());
        match self.hide_projects.iter().position(|hidden| *hidden == pair) {
            Some(at) => drop(self.hide_projects.remove(at)),
            None => self.hide_projects.push(pair),
        }
    }

    pub fn toggle_label(&mut self, name: &str) {
        match self.label.iter().position(|picked| picked == name) {
            Some(at) => drop(self.label.remove(at)),
            None => self.label.push(name.to_owned()),
        }
    }

    /// The `issues.list` payload for one environment, or None when every project it has is hidden.
    /// The saved pairs stand in until its projects are known, so a hidden project never flashes in.
    pub fn request(&self, environment: &str, projects: &[Arc<str>]) -> Option<Value> {
        let hidden: Vec<&Arc<str>> = if projects.is_empty() {
            let ours = self.hide_projects.iter().filter(|(env, _)| **env == *environment);
            ours.map(|(_, project)| project).collect()
        } else {
            projects.iter().filter(|project| self.hides(environment, project)).collect()
        };
        if !projects.is_empty() && hidden.len() == projects.len() {
            return None;
        }
        let mut input = json!({
            "state": self.status,
            "involvement": self.who,
            "limit": PAGE_SIZE,
            "sort": self.order,
        });
        if !self.q.is_empty() {
            input["query"] = json!(self.q);
        }
        if !self.label.is_empty() {
            input["labels"] = json!(self.label);
        }
        if let Some(assignee) = &self.assignee {
            input["assignee"] = json!(assignee);
        }
        if let Some(host) = &self.host {
            input["host"] = json!(host);
        }
        if !hidden.is_empty() {
            input["excludeProjectIds"] = json!(&hidden[..hidden.len().min(HIDDEN_MAX)]);
        }
        Some(input)
    }
}

/// The scopes whose labels and people the filters offer, each reached through one project.
pub fn filter_scopes(
    pages: &[(EnvironmentId, &Page)],
    projects: &[(EnvironmentId, Arc<Project>)],
) -> Vec<(EnvironmentId, ScopeRef)> {
    // A repository's scope is the same scope on every server. A bound tracker's is not: two
    // servers may both have an ENG team, so only repositories are matched across servers.
    let mut repositories: HashSet<String> = HashSet::new();
    let mut scopes = Vec::new();
    let place =
        |host: Option<&str>, scope: &str| format!("{} {scope}", host.unwrap_or("")).to_lowercase();
    for (environment, page) in pages {
        let find = |kind: &str, host: &str| {
            let same = |t: &&crate::model::TrackerSummary| {
                t.tracker == kind && t.host.eq_ignore_ascii_case(host)
            };
            page.trackers.iter().find(same).filter(|tracker| tracker.configured)
        };
        for (_, project) in projects.iter().filter(|(env, _)| env == environment) {
            let identity = project.repository_identity.as_ref();
            for binding in identity.map(links::bindings).unwrap_or_default() {
                let offered = find(&binding.tracker, &binding.host)
                    .is_some_and(|tracker| tracker.capabilities.is_some());
                if offered && repositories.insert(place(Some(&binding.host), &binding.scope)) {
                    let scope = ScopeRef {
                        project_id: project.id.clone(),
                        tracker: binding.tracker,
                        host: Some(binding.host),
                        scope: binding.scope,
                        account_id: None,
                    };
                    scopes.push((environment.clone(), scope));
                }
            }
        }
        // A tracker bound in settings is no repository's, so the answer names its scopes. Older
        // servers do not, and their rows stand in, repeating each scope.
        let mut seen: HashSet<String> = HashSet::new();
        let from_rows = || {
            page.entries.iter().map(|entry| {
                let IssueRef { project_id, tracker, host, scope, account_id, .. } =
                    entry.reference();
                ScopeRef { project_id, tracker, host, scope, account_id }
            })
        };
        let covered = page.scopes.clone().unwrap_or_else(|| from_rows().collect());
        for scope in covered {
            let tracker = find(&scope.tracker, scope.host.as_deref().unwrap_or(""));
            let offers = tracker
                .and_then(|tracker| tracker.capabilities)
                .is_some_and(|can| can.labels || can.assignees);
            let key = place(scope.host.as_deref(), &scope.scope);
            if offers && !repositories.contains(&key) && (page.scopes.is_some() || seen.insert(key))
            {
                scopes.push((environment.clone(), scope));
            }
        }
    }
    scopes
}

/// Lowercase without accents, so "jose" finds "José".
pub fn fold(text: &str) -> String {
    text.to_lowercase().chars().map(plain).collect()
}

fn plain(letter: char) -> char {
    match letter {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' | 'į' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ś' | 'š' | 'ş' => 's',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        'ğ' => 'g',
        'ł' => 'l',
        'ř' => 'r',
        _ => letter,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedView {
    pub id: String,
    pub name: String,
    pub preferences: Filters,
}

/// The view shown as chosen (the one picked, else the first that matches) and whether the list
/// has been changed since.
pub fn chosen_view<'a>(
    views: &'a [SavedView],
    picked: Option<&str>,
    filters: &Filters,
) -> Option<(&'a SavedView, bool)> {
    let matches = |view: &&SavedView| view.preferences.same_list(filters);
    match views.iter().find(|view| Some(view.id.as_str()) == picked) {
        Some(view) => Some((view, !matches(&view))),
        None => views.iter().find(matches).map(|view| (view, false)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NameError {
    Empty,
    TooLong,
    Taken,
}

pub fn view_name_error(
    name: &str,
    views: &[SavedView],
    editing: Option<&str>,
) -> Option<NameError> {
    let name = name.trim();
    let taken = |view: &SavedView| {
        Some(view.id.as_str()) != editing && view.name.to_lowercase() == name.to_lowercase()
    };
    if name.is_empty() {
        Some(NameError::Empty)
    } else if name.chars().count() > VIEW_NAME_MAX {
        Some(NameError::TooLong)
    } else if views.iter().any(taken) {
        Some(NameError::Taken)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<Arc<str>> {
        names.iter().map(|name| Arc::from(*name)).collect()
    }

    fn hiding(pairs: &[(&str, &str)]) -> Filters {
        let hide_projects = pairs.iter().map(|(env, id)| ((*env).into(), (*id).into())).collect();
        Filters { hide_projects, ..Filters::default() }
    }

    #[test]
    fn preferences_saved_by_the_web_app_read_back() {
        let saved = r#"{"who":"assigned","status":"all","hideProjects":[["env","p1"]],"label":["bug"],"order":"created"}"#;
        let filters: Filters = serde_json::from_str(saved).unwrap();
        assert_eq!(filters.who, Involvement::Assigned);
        assert_eq!(filters.order, Order::Created);
        assert!(filters.hides("env", "p1"));
        assert_eq!(filters.active(), 4);
        assert_eq!(serde_json::from_str::<Filters>("{}").unwrap(), Filters::default());
        assert_eq!(Filters::default().active(), 0);
    }

    #[test]
    fn hidden_projects_are_left_out_and_a_server_with_none_left_is_not_asked() {
        let filters = hiding(&[("a", "p1"), ("b", "q1"), ("a", "gone")]);
        let excluded = |env: &str, projects: &[&str]| {
            filters.request(env, &ids(projects)).map(|input| input["excludeProjectIds"].clone())
        };
        assert_eq!(excluded("a", &["p1", "p2"]), Some(json!(["p1"])));
        assert_eq!(excluded("b", &["q1"]), None);
        assert_eq!(excluded("a", &[]), Some(json!(["p1", "gone"])));
        assert_eq!(excluded("c", &["r1"]), Some(Value::Null));
    }

    #[test]
    fn only_what_narrows_the_list_is_sent() {
        let plain = Filters::default().request("a", &[]).unwrap();
        let expected =
            json!({ "state": "open", "involvement": "all", "limit": 50, "sort": "updated" });
        assert_eq!(plain, expected);
        let filters =
            Filters { q: "  crash  ".into(), label: vec!["  ".into()], ..Filters::default() };
        let input = filters.bounded().request("a", &[]).unwrap();
        assert_eq!(input["query"], "crash");
        assert_eq!(input.get("labels"), None);
    }

    #[test]
    fn a_view_stays_chosen_while_edited_and_ignores_the_order_of_labels() {
        let labelled = |names: [&str; 2]| Filters {
            label: names.map(str::to_owned).to_vec(),
            ..Filters::default()
        };
        let views = [
            SavedView { id: "1".into(), name: "Mine".into(), preferences: Filters::default() },
            SavedView { id: "2".into(), name: "Bugs".into(), preferences: labelled(["a", "b"]) },
        ];
        let chosen = |picked, filters: &Filters| {
            chosen_view(&views, picked, filters).map(|(view, changed)| (view.id.as_str(), changed))
        };
        assert_eq!(chosen(None, &labelled(["b", "a"])), Some(("2", false)));
        assert_eq!(chosen(Some("1"), &labelled(["b", "a"])), Some(("1", true)));
        assert_eq!(chosen(None, &labelled(["c", "a"])), None);

        assert_eq!(view_name_error(" ", &views, None), Some(NameError::Empty));
        assert_eq!(view_name_error("mine ", &views, None), Some(NameError::Taken));
        assert_eq!(view_name_error("mine ", &views, Some("1")), None);
        assert_eq!(view_name_error(&"x".repeat(81), &views, None), Some(NameError::TooLong));
    }

    #[test]
    fn a_repository_is_offered_once_across_servers_and_a_bound_team_per_server() {
        let project = |id: &str| {
            let project: Project = serde_json::from_value(json!({
                "id": id, "title": id, "workspaceRoot": "/", "createdAt": "2026-01-01T00:00:00Z",
                "updatedAt": "2026-01-01T00:00:00Z",
                "repositoryIdentity": {
                    "canonicalKey": "github.com/acme/atlas", "provider": "github",
                    "owner": "acme", "name": "atlas",
                },
            }))
            .unwrap();
            Arc::new(project)
        };
        let page = Page::first(
            serde_json::from_value(json!({
                "trackers": [
                    { "tracker": "github", "host": "github.com", "configured": true,
                      "capabilities": { "labels": true } },
                    { "tracker": "linear", "host": "linear.app", "configured": true,
                      "capabilities": { "labels": true } },
                ],
                "scopes": [
                    { "projectId": "x", "tracker": "github", "host": "github.com", "scope": "Acme/Atlas" },
                    { "projectId": "x", "tracker": "linear", "host": "linear.app", "scope": "ENG" },
                ],
            }))
            .unwrap(),
        );
        let projects = [("a".into(), project("p")), ("b".into(), project("q"))];
        let scopes = filter_scopes(&[("a".into(), &page), ("b".into(), &page)], &projects);
        let named: Vec<_> =
            scopes.iter().map(|(env, scope)| (&**env, scope.scope.as_str())).collect();
        assert_eq!(named, [("a", "acme/atlas"), ("a", "ENG"), ("b", "ENG")]);
    }

    #[test]
    fn matching_ignores_accents() {
        assert_eq!(fold("José ÅNGSTRÖM"), "jose angstrom");
    }
}
