//! Pages of issues per environment, and the tracker groups the page shows them in.

use std::collections::{BTreeMap, HashMap, HashSet};

use t3_core::EnvironmentId;
use t3_prefs::parse_time;
use t3_store::Project;

use crate::filters::Order;
use crate::links;
use crate::model::{Cursors, Entry, ListResult, ProjectError, ScopeRef, TrackerSummary};

/// A listing's first page with the pages "Load more" laid over it.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub trackers: Vec<TrackerSummary>,
    /// Every scope the server read. Older servers do not say.
    pub scopes: Option<Vec<ScopeRef>>,
    pub entries: Vec<Entry>,
    first_errors: Vec<ProjectError>,
    more_errors: Vec<(Vec<String>, Vec<ProjectError>)>,
    pub cursors: Cursors,
    /// Why the last "Load more" failed, by the cursor it asked for.
    failures: BTreeMap<String, String>,
    /// How many pages were loaded past the first, by cursor.
    depth: BTreeMap<String, u32>,
}

impl Page {
    pub fn first(answer: ListResult) -> Self {
        Self {
            trackers: answer.trackers,
            scopes: answer.scopes,
            entries: answer.entries,
            first_errors: answer.errors,
            cursors: answer.next_cursors,
            ..Self::default()
        }
    }

    /// Lays the next page over the rows held. Only the cursors in `asked` move, and what an
    /// earlier page reported for them is replaced, so a retry that works takes its error away.
    pub fn extend(&mut self, asked: &Cursors, next: ListResult) {
        self.more_errors.retain(|(keys, _)| !keys.iter().any(|key| asked.contains_key(key)));
        if !next.errors.is_empty() {
            self.more_errors.push((asked.keys().cloned().collect(), next.errors));
        }
        for entry in next.entries {
            match self.entries.iter_mut().find(|held| same_issue(held, &entry)) {
                Some(held) => *held = entry,
                None => self.entries.push(entry),
            }
        }
        self.cursors.retain(|key, _| !asked.contains_key(key));
        self.cursors.extend(next.next_cursors);
        self.failures.retain(|key, _| !asked.contains_key(key));
        for key in asked.keys() {
            *self.depth.entry(key.clone()).or_default() += 1;
        }
    }

    pub fn fail(&mut self, asked: &Cursors, reason: &str) {
        self.failures.extend(asked.keys().map(|key| (key.clone(), reason.to_owned())));
    }

    pub fn errors(&self) -> impl Iterator<Item = &ProjectError> {
        self.first_errors.iter().chain(self.more_errors.iter().flat_map(|(_, errors)| errors))
    }

    pub fn failure_for(&self, host: &str) -> Option<&str> {
        let ours = |key: &str| on_host(key, host);
        self.failures.iter().find(|(key, _)| ours(key)).map(|(_, reason)| reason.as_str())
    }

    /// The cursors of one tracker host, so its "Load more" leaves the others where they are.
    pub fn cursors_for(&self, host: &str) -> Cursors {
        let ours = self.cursors.iter().filter(|(key, _)| on_host(key, host));
        ours.map(|(key, cursor)| (key.clone(), cursor.clone())).collect()
    }

    pub fn is_deep(&self) -> bool {
        !self.depth.is_empty()
    }

    /// What to ask next so this fresh first page reaches as far down as `held` did.
    pub fn catch_up(&self, held: &Page) -> Cursors {
        let depth = |page: &Page, key: &str| page.depth.get(key).copied().unwrap_or(0);
        let behind = self.cursors.iter().filter(|(key, _)| depth(self, key) < depth(held, key));
        behind.map(|(key, cursor)| (key.clone(), cursor.clone())).collect()
    }
}

fn on_host(cursor_key: &str, host: &str) -> bool {
    cursor_key.strip_prefix(host).is_some_and(|rest| rest.starts_with(' '))
}

fn same_issue(a: &Entry, b: &Entry) -> bool {
    a.project_id == b.project_id
        && a.issue.key == b.issue.key
        && a.issue.host.eq_ignore_ascii_case(&b.issue.host)
        && a.issue.scope.eq_ignore_ascii_case(&b.issue.scope)
}

pub fn tracker_key(tracker: &str, host: &str) -> String {
    format!("{tracker} {}", host.to_lowercase())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub environment: EnvironmentId,
    pub entry: Entry,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub key: String,
    pub tracker: TrackerSummary,
    pub rows: Vec<Row>,
    pub errors: Vec<(EnvironmentId, ProjectError)>,
    /// Environments with more issues on this tracker.
    pub more: Vec<EnvironmentId>,
}

impl Group {
    /// Its rows come from more than one repository or team.
    pub fn is_mixed(&self) -> bool {
        let first = self.rows.first().map(|row| &row.entry.issue.scope);
        self.rows.iter().any(|row| Some(&row.entry.issue.scope) != first)
    }
}

/// One group per tracker host over every environment that answered, in environment order.
/// `project` finds the project an error names.
pub fn group<'a>(
    pages: &[(EnvironmentId, &Page)],
    query: &str,
    order: Order,
    project: impl Fn(&EnvironmentId, &str) -> Option<&'a Project>,
) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut listed: HashSet<&str> = HashSet::new();
    let mut reported: HashMap<(String, &str), &EnvironmentId> = HashMap::new();
    let needle = query.trim().to_lowercase();
    for (environment, page) in pages {
        for tracker in &page.trackers {
            let key = tracker_key(&tracker.tracker, &tracker.host);
            let at = groups.iter().position(|group| group.key == key).unwrap_or_else(|| {
                groups.push(Group {
                    key,
                    tracker: tracker.clone(),
                    rows: Vec::new(),
                    errors: Vec::new(),
                    more: Vec::new(),
                });
                groups.len() - 1
            });
            let group = &mut groups[at];
            if !group.tracker.configured && tracker.configured {
                group.tracker = tracker.clone();
            }
            if page.cursors.keys().any(|cursor| on_host(cursor, &tracker.host)) {
                group.more.push(environment.clone());
            }
        }
        for entry in &page.entries {
            let issue = &entry.issue;
            let key = tracker_key(&issue.tracker, &issue.host);
            let Some(group) = groups.iter_mut().find(|group| group.key == key) else { continue };
            // A tracker that cannot search is narrowed here instead.
            let searches = group.tracker.capabilities.is_some_and(|can| can.search);
            if !searches
                && !issue.title.to_lowercase().contains(&needle)
                && !issue.display_key.to_lowercase().contains(&needle)
            {
                continue;
            }
            // Environments holding the same repository answer the same issue; the first keeps it.
            if listed.insert(&issue.url) {
                group.rows.push(Row { environment: environment.clone(), entry: entry.clone() });
            }
        }
        for error in page.errors() {
            let identity = project(environment, &error.project_id)
                .and_then(|project| project.repository_identity.as_ref());
            let home = identity.and_then(|identity| {
                let binding = links::bindings(identity).into_iter().next()?;
                Some(tracker_key(&binding.tracker, &binding.host))
            });
            let at = groups.iter().position(|group| Some(&group.key) == home.as_ref()).unwrap_or(0);
            let repository = identity
                .map_or_else(|| error.project_title.clone(), |it| it.canonical_key.to_string());
            // One environment can fail a repository's scopes separately (a fork and its upstream).
            let by = *reported.entry((repository, &error.message)).or_insert(environment);
            if let Some(group) = groups.get_mut(at).filter(|_| by == environment) {
                group.errors.push((environment.clone(), error.clone()));
            }
        }
    }
    // Every project of a tracker that is not connected fails with the tracker's own detail.
    let explained: Vec<String> = groups
        .iter()
        .filter(|group| !group.tracker.configured)
        .filter_map(|group| group.tracker.detail.clone())
        .collect();
    for group in &mut groups {
        group.rows.sort_by_cached_key(|row| {
            let issue = &row.entry.issue;
            let date = match order {
                Order::Updated => &issue.updated_at,
                Order::Created => &issue.created_at,
            };
            std::cmp::Reverse(parse_time(date))
        });
        group.errors.retain(|(_, error)| !explained.contains(&error.message));
    }
    groups.sort_by(|a, b| a.key.cmp(&b.key));
    groups
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn entry(host: &str, key: u32, title: &str, updated: &str) -> Value {
        json!({
            "tracker": "github", "host": host, "scope": "acme/atlas", "key": key.to_string(),
            "displayKey": format!("#{key}"), "title": title,
            "url": format!("https://{host}/acme/atlas/issues/{key}"), "author": null,
            "state": { "category": "open", "name": "Open" },
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": updated, "closedAt": null,
            "assignees": [], "labels": [], "commentCount": 0,
            "projectId": "atlas", "projectTitle": "Atlas",
        })
    }

    fn tracker(host: &str, configured: bool, search: bool) -> Value {
        json!({
            "tracker": "github", "host": host, "projectCount": 1, "configured": configured,
            "capabilities": { "search": search }, "detail": "Sign in to GitHub.",
        })
    }

    fn answer(
        trackers: &[Value],
        entries: &[Value],
        errors: &[&str],
        cursors: Value,
    ) -> ListResult {
        let errors: Vec<Value> = errors
            .iter()
            .map(|message| json!({ "projectId": "atlas", "projectTitle": "Atlas", "message": message }))
            .collect();
        serde_json::from_value(json!({
            "viewers": {}, "trackers": trackers, "entries": entries, "errors": errors,
            "nextCursors": cursors,
        }))
        .unwrap()
    }

    fn cursors(value: Value) -> Cursors {
        serde_json::from_value(value).unwrap()
    }

    fn titles(group: &Group) -> Vec<&str> {
        group.rows.iter().map(|row| row.entry.issue.title.as_str()).collect()
    }

    fn grouped(pages: &[(EnvironmentId, &Page)], query: &str) -> Vec<Group> {
        group(pages, query, Order::Updated, |_, _| None)
    }

    #[test]
    fn one_issue_on_two_servers_is_listed_once_newest_first() {
        let hub = tracker("github.com", true, true);
        let old = entry("github.com", 1, "Old", "2026-01-02T00:00:00Z");
        let new = entry("github.com", 2, "New", "2026-01-03T00:00:00Z");
        let here = Page::first(answer(
            std::slice::from_ref(&hub),
            std::slice::from_ref(&old),
            &[],
            json!({}),
        ));
        let there = Page::first(answer(&[hub], &[old, new], &[], json!({ "github.com a/b": "2" })));
        let groups = grouped(&[("here".into(), &here), ("there".into(), &there)], "");
        assert_eq!(groups.len(), 1);
        assert_eq!(titles(&groups[0]), ["New", "Old"]);
        assert_eq!(&*groups[0].rows[1].environment, "here");
        assert_eq!(groups[0].more, ["there".into()]);
    }

    #[test]
    fn only_a_tracker_that_cannot_search_is_narrowed_here() {
        let rows = |host| {
            [
                entry(host, 1, "Fix login", "2026-01-02T00:00:00Z"),
                entry(host, 2, "Other", "2026-01-01T00:00:00Z"),
            ]
        };
        let trackers = [tracker("a.test", true, true), tracker("b.test", true, false)];
        let page = Page::first(answer(
            &trackers,
            &[rows("a.test"), rows("b.test")].concat(),
            &[],
            json!({}),
        ));
        let groups = grouped(&[("e".into(), &page)], " LOGIN ");
        assert_eq!(titles(&groups[0]), ["Fix login", "Other"]);
        assert_eq!(titles(&groups[1]), ["Fix login"]);
        assert_eq!(grouped(&[("e".into(), &page)], "#2")[1].rows.len(), 1);
    }

    #[test]
    fn an_error_shows_once_per_repository_and_not_beside_its_trackers_own_reason() {
        let errors = ["Rate limited.", "Sign in to GitHub."];
        let off =
            Page::first(answer(&[tracker("github.com", false, true)], &[], &errors, json!({})));
        let pages = [("a".into(), &off), ("b".into(), &off)];
        let groups = grouped(&pages, "");
        let shown: Vec<_> = groups[0].errors.iter().map(|(_, e)| e.message.as_str()).collect();
        assert_eq!(shown, ["Rate limited."]);
    }

    #[test]
    fn loading_more_moves_only_the_tracker_it_asked() {
        let first = json!({ "a.test x/y": "a2", "b.test x/y": "b2" });
        let hub = tracker("a.test", true, true);
        let row = entry("a.test", 1, "One", "2026-01-02T00:00:00Z");
        let mut page = Page::first(answer(&[hub], &[row], &[], first));
        let asked = page.cursors_for("a.test");
        assert_eq!(asked, cursors(json!({ "a.test x/y": "a2" })));

        page.fail(&asked, "Offline");
        assert_eq!(page.failure_for("a.test"), Some("Offline"));
        assert_eq!(page.failure_for("b.test"), None);

        let renamed = entry("a.test", 1, "One again", "2026-01-02T00:00:00Z");
        let two = entry("a.test", 2, "Two", "2026-01-01T00:00:00Z");
        page.extend(&asked, answer(&[], &[renamed, two], &["Slow"], json!({ "a.test x/y": "a3" })));
        assert_eq!(page.failure_for("a.test"), None);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].issue.title, "One again");
        assert_eq!(page.cursors, cursors(json!({ "a.test x/y": "a3", "b.test x/y": "b2" })));
        assert_eq!(page.errors().count(), 1);

        page.extend(&page.cursors_for("a.test"), answer(&[], &[], &[], json!({})));
        assert_eq!(page.errors().count(), 0, "a retry that works takes its error away");
        assert_eq!(page.cursors, cursors(json!({ "b.test x/y": "b2" })));
    }

    #[test]
    fn a_newer_first_page_is_read_down_to_where_the_old_one_was() {
        let first = |next: &str| answer(&[], &[], &[], json!({ "a.test x/y": next }));
        let mut held = Page::first(first("2"));
        held.extend(&held.cursors.clone(), first("3"));
        assert!(held.is_deep());

        let mut fresh = Page::first(first("2b"));
        let asked = fresh.catch_up(&held);
        assert_eq!(asked, cursors(json!({ "a.test x/y": "2b" })));
        fresh.extend(&asked, first("3b"));
        assert!(fresh.catch_up(&held).is_empty());
    }
}
