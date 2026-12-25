//! Checkouts of one repository shown as one project, by the rules of
//! `packages/client-runtime/src/state/projectGrouping.ts`.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use t3_core::EnvironmentId;
use t3_prefs::client::ProjectGrouping;
use t3_store::Project;

#[derive(Clone, Debug)]
pub struct Member {
    pub environment: EnvironmentId,
    pub project: Arc<Project>,
    /// `environment:path`, which names one checkout whatever project ids say.
    pub key: String,
}

/// What the person sees as one project.
#[derive(Clone, Debug)]
pub struct ProjectGroup {
    /// Stable across restarts, so it can be saved.
    pub key: String,
    pub title: String,
    /// The checkout the group is named and drawn after comes first.
    pub members: Vec<Member>,
    pub pinned: bool,
    pub archived: bool,
}

impl ProjectGroup {
    pub fn representative(&self) -> &Member {
        &self.members[0]
    }

    pub fn contains(&self, environment: &str, project: &str) -> bool {
        self.members.iter().any(|m| &*m.environment == environment && &*m.project.id == project)
    }
}

pub struct Rules<'a> {
    pub mode: ProjectGrouping,
    /// By [`Member::key`].
    pub overrides: &'a BTreeMap<String, ProjectGrouping>,
    pub primary: Option<&'a str>,
}

/// Groups in the order their first checkout came.
pub fn group(
    projects: impl IntoIterator<Item = (EnvironmentId, Arc<Project>)>,
    rules: &Rules,
) -> Vec<ProjectGroup> {
    let mut checkouts: Vec<Member> = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (environment, project) in projects {
        let key = checkout_key(&environment, &project.workspace_root);
        let member = Member { environment, project, key: key.clone() };
        match seen.get(&key) {
            // A folder added twice counts once, as its latest record.
            Some(&at) => {
                let rank = |m: &Member| (m.project.updated_at, m.project.id.clone());
                if rank(&member) > rank(&checkouts[at]) {
                    checkouts[at] = member;
                }
            }
            None => {
                seen.insert(key, checkouts.len());
                checkouts.push(member);
            }
        }
    }

    let mut groups: Vec<(String, Vec<Member>)> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for member in checkouts {
        let mode = rules.overrides.get(&member.key).copied().unwrap_or(rules.mode);
        let key = group_key(&member, mode);
        let index = *at.entry(key.clone()).or_insert_with(|| {
            groups.push((key, Vec::new()));
            groups.len() - 1
        });
        groups[index].1.push(member);
    }

    let finish = |(key, mut members): (String, Vec<Member>)| {
        let is_root = |m: &Member| subfolder(&m.project).as_deref() == Some("");
        let is_primary = |m: &Member| Some(&*m.environment) == rules.primary;
        let first = members
            .iter()
            .position(|m| is_primary(m) && is_root(m))
            .or_else(|| members.iter().position(is_root))
            .unwrap_or(0);
        members[..=first].rotate_right(1);
        ProjectGroup {
            title: title(&key, &members),
            pinned: members.iter().any(|m| m.project.pinned_at.is_some()),
            archived: members.iter().all(|m| m.project.archived_at.is_some()),
            key,
            members,
        }
    };
    groups.into_iter().map(finish).collect()
}

/// Newest first by `rank`, then by name.
pub fn sort_by_rank(groups: &mut [ProjectGroup], rank: impl Fn(&ProjectGroup) -> i64) {
    groups.sort_by_cached_key(|group| {
        (Reverse(rank(group)), group.title.to_lowercase(), group.key.clone())
    });
}

/// The person's own order of checkouts. New ones go last, in the order they came.
pub fn sort_by_hand(groups: &mut [ProjectGroup], order: &[String]) {
    let place: HashMap<&str, usize> =
        order.iter().enumerate().map(|(at, key)| (key.as_str(), at)).collect();
    groups.sort_by_key(|group| {
        let places = group.members.iter().filter_map(|m| place.get(m.key.as_str()));
        places.min().copied().unwrap_or(usize::MAX)
    });
}

fn is_windows(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("\\\\")
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

/// A path in the one spelling used to compare it. Windows paths ignore case.
fn normalize(path: &str) -> String {
    let path = path.trim();
    let windows = is_windows(path);
    let path = if windows { path.replace('/', "\\").to_lowercase() } else { path.to_owned() };
    let root = if windows { 3 } else { 1 };
    let mut end = path.len();
    while end > root && path[..end].ends_with(if windows { '\\' } else { '/' }) {
        end -= 1;
    }
    path[..end].to_owned()
}

pub fn checkout_key(environment: &str, path: &str) -> String {
    format!("{environment}:{}", normalize(path))
}

/// Where the project sits in its repository: empty at the root, `None` when that is not known.
fn subfolder(project: &Project) -> Option<String> {
    let root = project.repository_identity.as_ref()?.root_path.as_deref()?.trim();
    let path = normalize(&project.workspace_root);
    // Git for Windows writes a network root as `//server/share`.
    let root = match root.strip_prefix("//") {
        Some(share) if path.starts_with("\\\\") => normalize(&format!("\\\\{share}")),
        _ => normalize(root),
    };
    if path.is_empty() || root.is_empty() {
        return None;
    }
    if path == root {
        return Some(String::new());
    }
    let separator = if is_windows(&root) { '\\' } else { '/' };
    let inside = path.strip_prefix(&root)?;
    let inside = if root.ends_with(separator) { inside } else { inside.strip_prefix(separator)? };
    Some(if separator == '\\' { inside.replace('\\', "/") } else { inside.to_owned() })
}

/// A fork groups with the repository it came from.
fn repository_key(project: &Project) -> Option<String> {
    let identity = project.repository_identity.as_ref()?;
    let origin = identity.origin.as_ref().and_then(|origin| origin["canonicalKey"].as_str());
    let key = origin.unwrap_or(&identity.canonical_key);
    (!key.is_empty() && !key.contains('\0')).then(|| key.to_owned())
}

fn repository_name(project: &Project) -> Option<String> {
    let identity = project.repository_identity.as_ref()?;
    match &identity.origin {
        Some(origin) if origin.is_object() => {
            origin["displayName"].as_str().or_else(|| origin["canonicalKey"].as_str())
        }
        _ => identity.display_name.as_deref(),
    }
    .map(str::to_owned)
}

fn group_key(member: &Member, mode: ProjectGrouping) -> String {
    let repository = || repository_key(&member.project);
    match mode {
        ProjectGrouping::Separate => None,
        ProjectGrouping::Repository => repository(),
        ProjectGrouping::RepositoryPath => {
            repository().map(|key| match subfolder(&member.project).filter(|s| !s.is_empty()) {
                Some(inside) => format!("{key}::{inside}"),
                None => key,
            })
        }
    }
    .unwrap_or_else(|| member.key.clone())
}

/// The one name they all agree on.
fn shared<'a>(names: impl Iterator<Item = Option<&'a str>>) -> Vec<&'a str> {
    let mut unique: Vec<&str> = Vec::new();
    for name in names.flatten().map(str::trim).filter(|name| !name.is_empty()) {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    unique
}

fn title(key: &str, members: &[Member]) -> String {
    let projects = || members.iter().map(|m| &*m.project);
    let representative = &members[0].project;
    if members.len() == 1 {
        return representative.title.clone();
    }
    let renamed = |p: &&Project| p.has_custom_title == Some(true);
    let in_subfolder = |p: &&Project| {
        repository_key(p).as_deref() == Some(key) && subfolder(p).is_some_and(|s| !s.is_empty())
    };
    let custom = shared(
        projects().filter(|p| renamed(p) && !in_subfolder(p)).map(|p| Some(p.title.as_str())),
    );
    if let [one] = custom[..] {
        return one.to_owned();
    }
    if projects()
        .filter_map(repository_key)
        .any(|r| key.strip_prefix(&r).is_some_and(|rest| rest.starts_with("::")))
    {
        return representative.title.clone();
    }
    let displays: Vec<Option<String>> = projects().map(repository_name).collect();
    let displays = shared(displays.iter().map(Option::as_deref));
    let names =
        shared(projects().map(|p| p.repository_identity.as_ref().and_then(|r| r.name.as_deref())));
    if let [one] = shared(projects().map(|p| Some(p.title.as_str())))[..]
        && (projects().any(|p| renamed(&p)) || (!displays.contains(&one) && !names.contains(&one)))
    {
        return one.to_owned();
    }
    if let [one] = displays[..] {
        return one.to_owned();
    }
    if let [one] = names[..] {
        return one.to_owned();
    }
    if repository_key(representative).as_deref() == Some(key) {
        let name = representative.repository_identity.as_ref().and_then(|r| r.name.clone());
        return repository_name(representative)
            .or(name)
            .unwrap_or_else(|| representative.title.clone());
    }
    representative.title.clone()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn project(id: &str, root: &str, repository: Option<(&str, &str)>) -> Arc<Project> {
        let identity = repository.map(|(key, root)| {
            json!({ "canonicalKey": key, "rootPath": root, "displayName": "acme/app", "name": "app" })
        });
        let project = json!({
            "id": id, "title": id, "workspaceRoot": root, "repositoryIdentity": identity,
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
        });
        Arc::new(serde_json::from_value(project).unwrap())
    }

    fn grouped(
        mode: ProjectGrouping,
        projects: &[(&str, Arc<Project>)],
    ) -> Vec<(String, String, usize)> {
        let rules = Rules { mode, overrides: &BTreeMap::new(), primary: Some("b") };
        let projects = projects.iter().map(|(env, project)| ((*env).into(), project.clone()));
        let groups = group(projects, &rules);
        groups.into_iter().map(|g| (g.key, g.title, g.members.len())).collect()
    }

    #[test]
    fn checkouts_of_one_repository_are_one_project() {
        let all = [
            ("a", project("web", "/src/app/web", Some(("gh/app", "/src/app")))),
            ("a", project("app", "/src/app/", Some(("gh/app", "/src/app")))),
            ("b", project("app", "D:/Work/App", Some(("gh/app", "D:\\work\\app")))),
            ("b", project("notes", "/notes", None)),
        ];
        let one = ("gh/app".to_owned(), "acme/app".to_owned(), 3);
        let notes = ("b:/notes".to_owned(), "notes".to_owned(), 1);
        assert_eq!(grouped(ProjectGrouping::Repository, &all), [one, notes.clone()]);

        // Agreeing titles that only repeat the repository's name give way to its full name.
        let by_path = grouped(ProjectGrouping::RepositoryPath, &all);
        let web = ("gh/app::web".to_owned(), "web".to_owned(), 1);
        assert_eq!(by_path, [web, ("gh/app".into(), "acme/app".into(), 2), notes]);

        let separate = grouped(ProjectGrouping::Separate, &all);
        assert_eq!(separate.len(), 4);
        assert_eq!(separate[2].0, "b:d:\\work\\app");
    }

    #[test]
    fn a_group_is_drawn_after_the_root_checkout_on_the_main_machine() {
        let all = [
            ("a", project("one", "/src/app", Some(("gh/app", "/src/app")))),
            ("b", project("two", "/src/app/web", Some(("gh/app", "/src/app")))),
            ("b", project("three", "/src/app", Some(("gh/app", "/src/app")))),
        ];
        let rules = Rules {
            mode: ProjectGrouping::Repository,
            overrides: &BTreeMap::new(),
            primary: Some("b"),
        };
        let groups = group(all.map(|(env, project)| (env.into(), project)), &rules);
        let order: Vec<&str> = groups[0].members.iter().map(|m| &*m.project.id).collect();
        assert_eq!(order, ["three", "one", "two"]);
    }

    #[test]
    fn hand_order_puts_new_projects_last() {
        let all = ["x", "y", "z"].map(|id| ("a".into(), project(id, &format!("/{id}"), None)));
        let rules =
            Rules { mode: ProjectGrouping::Separate, overrides: &BTreeMap::new(), primary: None };
        let mut groups = group(all, &rules);
        sort_by_hand(&mut groups, &["a:/z".into(), "a:/x".into()]);
        let order: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(order, ["z", "x", "y"]);
    }
}
