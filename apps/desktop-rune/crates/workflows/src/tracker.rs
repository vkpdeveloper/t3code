//! The wire shapes of a tracker's connections and work items, and which of its projects feed a
//! project here.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_prefs::{Translator, parse_time};
use t3_store::Id;

pub const PLANE: &str = "plane";
pub const HOST: &str = "plane.so";

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub tracker: String,
    pub account_id: Option<String>,
    /// Who is signed in. None while nobody is.
    pub account: Option<String>,
    pub workspace: Option<String>,
    #[serde(default)]
    pub scopes: Vec<Scope>,
}

/// A project on the tracker's side.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Scope {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub tracker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub additional_scopes: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connections {
    #[serde(default)]
    trackers: Vec<Connection>,
    #[serde(default)]
    accounts: Vec<Connection>,
    #[serde(default)]
    bindings: HashMap<Id, Binding>,
    /// Bindings to an account other than a tracker's first, which older clients cannot read.
    #[serde(default)]
    account_bindings: HashMap<Id, Binding>,
}

impl Connections {
    /// The signed-in Plane accounts.
    pub fn plane(&self) -> impl Iterator<Item = &Connection> {
        let all = self.trackers.iter().chain(&self.accounts);
        all.filter(|found| found.tracker == PLANE && found.account.is_some())
    }

    pub fn binding(&self, project: &str) -> Option<&Binding> {
        self.account_bindings.get(project).or_else(|| self.bindings.get(project))
    }
}

impl Connection {
    pub fn id(&self) -> &str {
        self.account_id.as_deref().unwrap_or_default()
    }

    pub fn label(&self) -> String {
        let account = self.account.as_deref().unwrap_or_default();
        match &self.workspace {
            Some(workspace) => format!("{workspace} · {account}"),
            None => account.to_owned(),
        }
    }

    pub fn owns(&self, binding: &Binding) -> bool {
        binding.tracker == self.tracker && binding.account_id == self.account_id
    }

    /// Which of the tracker's projects feed one bound with `binding`.
    pub fn bound<'a>(&self, binding: Option<&'a Binding>) -> Vec<&'a str> {
        let Some(binding) = binding.filter(|binding| self.owns(binding)) else { return Vec::new() };
        let more = binding.additional_scopes.iter().map(String::as_str);
        std::iter::once(&*binding.scope).chain(more).collect()
    }

    /// What `issueTrackers.bindProject` takes to have `project` read `scope` as well, or no more.
    /// A bind replaces the whole binding, so the other scopes go along.
    pub fn bind(&self, project: &str, binding: Option<&Binding>, scope: &str, link: bool) -> Value {
        let mut scopes = self.bound(binding);
        scopes.retain(|bound| *bound != scope);
        if link {
            scopes.push(scope);
        }
        let binding = scopes.split_first().map(|(first, more)| Binding {
            tracker: self.tracker.clone(),
            account_id: self.account_id.clone(),
            scope: (*first).to_owned(),
            additional_scopes: more.iter().map(|scope| (*scope).to_owned()).collect(),
        });
        let mut input = json!({ "projectId": project, "binding": binding });
        if let (None, Some(account)) = (&binding, &self.account_id) {
            input["accountId"] = json!(account);
        }
        input
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Open,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub category: Category,
    pub name: String,
    pub close_reason: Option<String>,
    /// The tracker's own colour for it, as CSS hex.
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
}

impl Person {
    pub fn shown(&self) -> &str {
        self.name.as_deref().filter(|name| !name.trim().is_empty()).unwrap_or(&self.login)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Label {
    pub name: String,
    pub color: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Urgent,
    High,
    Medium,
    Low,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub tracker: String,
    pub scope: String,
    pub key: String,
    pub display_key: String,
    pub title: String,
    pub url: String,
    pub state: State,
    #[serde(default)]
    pub assignees: Vec<Person>,
    #[serde(default)]
    pub labels: Vec<Label>,
    pub priority: Option<Priority>,
    pub start_date: Option<String>,
    pub due_date: Option<String>,
}

impl Task {
    /// `Mar 5 - Mar 9`, with years when the ends fall in different ones, or either end alone.
    pub fn days(&self, tr: &Translator) -> Option<String> {
        // Midday, so a calendar day stays itself in every time zone.
        let day = |date: &Option<String>| {
            let date = date.as_deref()?.get(..10)?;
            Some((parse_time(&format!("{date}T12:00:00Z"))?, date[..4].to_owned()))
        };
        match (day(&self.start_date), day(&self.due_date)) {
            (Some((from, a)), Some((to, b))) if from != to && a == b => {
                Some(format!("{} - {}", tr.day_and_month(from), tr.day_and_month(to)))
            }
            (Some((from, _)), Some((to, _))) if from != to => {
                Some(format!("{} - {}", tr.date(from), tr.date(to)))
            }
            (from, to) => to.or(from).map(|(at, _)| tr.day_and_month(at)),
        }
    }
}

/// One answer to `issues.list`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Arc<Task>>,
    #[serde(default)]
    errors: Vec<PageError>,
    #[serde(default)]
    next_cursors: HashMap<String, Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageError {
    project_id: Id,
    message: String,
}

impl Page {
    /// There are more than were read.
    pub fn is_capped(&self) -> bool {
        !self.next_cursors.is_empty()
    }

    /// Why the tracker refused `project`, which still counts as an answer.
    pub fn error(&self, project: &str) -> Option<&str> {
        let found = self.errors.iter().find(|error| &*error.project_id == project);
        found.map(|error| &*error.message)
    }
}

/// The columns in workflow order. Without the tracker's own list, the states the tasks are in.
pub fn columns(states: &[State], tasks: &[Arc<Task>]) -> Vec<State> {
    if !states.is_empty() {
        return states.to_vec();
    }
    let mut seen: Vec<State> = Vec::new();
    for task in tasks {
        if !seen.iter().any(|state| state.name == task.state.name) {
            seen.push(task.state.clone());
        }
    }
    seen.sort_by_key(|state| state.category == Category::Closed);
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(account: Option<&str>) -> Connection {
        serde_json::from_value(json!({ "tracker": PLANE, "accountId": account, "account": "ana",
            "scopes": [] }))
        .unwrap()
    }

    #[test]
    fn linking_keeps_the_other_projects_and_unlinking_the_last_clears() {
        let second = plane(Some("second"));
        let bound: Binding = serde_json::from_value(json!({ "tracker": PLANE,
            "accountId": "second", "scope": "a", "additionalScopes": ["b"] }))
        .unwrap();
        assert_eq!(second.bound(Some(&bound)), ["a", "b"]);
        // Another account's binding is not this one's to read.
        assert!(plane(None).bound(Some(&bound)).is_empty());

        let link = second.bind("p", Some(&bound), "c", true);
        assert_eq!(link["binding"]["additionalScopes"], json!(["b", "c"]));
        assert_eq!(link.get("accountId"), None);
        let less = second.bind("p", Some(&bound), "a", false);
        assert_eq!(
            less["binding"],
            json!({ "tracker": PLANE, "accountId": "second", "scope": "b" })
        );
        let only = Binding { additional_scopes: Vec::new(), ..bound };
        let none = second.bind("p", Some(&only), "a", false);
        assert_eq!(none, json!({ "projectId": "p", "binding": null, "accountId": "second" }));
    }

    #[test]
    fn days_name_the_year_only_when_the_ends_differ() {
        let tr = Translator::load("en", Default::default());
        let days = |from: Option<&str>, to: Option<&str>| {
            let task: Task = serde_json::from_value(json!({ "tracker": PLANE, "scope": "s",
                "key": "1", "displayKey": "S-1", "title": "", "url": "", "startDate": from,
                "dueDate": to, "state": { "category": "open", "name": "Todo" } }))
            .unwrap();
            task.days(&tr)
        };
        assert_eq!(days(Some("2026-03-05"), Some("2026-03-09")).unwrap(), "Mar 5 - Mar 9");
        assert_eq!(days(Some("2026-03-05"), Some("2026-03-05")).unwrap(), "Mar 5");
        assert_eq!(days(None, Some("2026-03-09")).unwrap(), "Mar 9");
        let over = days(Some("2026-12-30"), Some("2027-01-02")).unwrap();
        assert!(over.contains("2026") && over.contains("2027"), "{over}");
        assert_eq!(days(None, None), None);
    }
}
