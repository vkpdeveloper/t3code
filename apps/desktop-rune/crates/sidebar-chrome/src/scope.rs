//! Which projects and environments the sidebar shows.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use rune::Tx;
use t3_core::{App, EnvironmentId};
use t3_prefs::client::{self, ProjectGrouping, ProjectSort};
use t3_prefs::{server, ui_state};
use t3_store::{Id, Store};

use crate::groups::{self, ProjectGroup, Rules};

const SELECTED: &str = "sidebar.scope";
const HIDDEN: &str = "sidebar.hiddenEnvironments";
const ORDER: &str = "sidebar.projectOrder";

struct Filter {
    selected: Vec<String>,
    hidden: Vec<EnvironmentId>,
    order: Vec<String>,
    cache: RefCell<Option<(Stamp, Rc<Scope>)>>,
}

/// Everything a [`Scope`] is made from.
#[derive(PartialEq)]
struct Stamp {
    shells: Vec<(EnvironmentId, u64)>,
    mode: ProjectGrouping,
    overrides: BTreeMap<String, ProjectGrouping>,
    sort: ProjectSort,
    primary: Option<EnvironmentId>,
}

pub struct Scope {
    /// Every project in the person's order, archived ones too.
    pub groups: Vec<ProjectGroup>,
    /// Keys of the projects the sidebar is narrowed to. Empty means all of them.
    pub selected: Vec<String>,
    pub hidden_environments: Vec<EnvironmentId>,
    /// The selected projects one by one, or `None` for all.
    projects: Option<HashSet<(EnvironmentId, Id)>>,
}

impl Scope {
    pub fn contains(&self, environment: &EnvironmentId, project: &Id) -> bool {
        !self.hidden_environments.contains(environment)
            && self
                .projects
                .as_ref()
                .is_none_or(|all| all.contains(&(environment.clone(), project.clone())))
    }

    /// The groups the sidebar is narrowed to, none when it shows all.
    pub fn selected_groups(&self) -> impl Iterator<Item = &ProjectGroup> {
        self.pickable().filter(|group| self.selected.contains(&group.key))
    }

    /// Projects to offer: pinned first, without archived ones.
    pub fn pickable(&self) -> impl Iterator<Item = &ProjectGroup> {
        let open = |pinned: bool| {
            self.groups.iter().filter(move |group| !group.archived && group.pinned == pinned)
        };
        open(true).chain(open(false))
    }

    pub fn group_of(&self, environment: &str, project: &str) -> Option<&ProjectGroup> {
        self.groups.iter().find(|group| group.contains(environment, project))
    }

    fn new(groups: Vec<ProjectGroup>, stored: &[String], hidden: &[EnvironmentId]) -> Self {
        // A project that is gone or archived stays stored and stops counting.
        let exists = |key: &&String| groups.iter().any(|g| g.key == **key && !g.archived);
        let selected: Vec<String> = stored.iter().filter(exists).cloned().collect();
        let members = groups
            .iter()
            .filter(|group| selected.contains(&group.key))
            .flat_map(|group| &group.members)
            .map(|member| (member.environment.clone(), member.project.id.clone()));
        let projects = (!selected.is_empty()).then(|| members.collect());
        Self { projects, groups, selected, hidden_environments: hidden.to_vec() }
    }
}

pub fn register(app: &mut App) {
    let filter = Filter {
        selected: ui_state::get(app, SELECTED).unwrap_or_default(),
        hidden: ui_state::get::<Vec<String>>(app, HIDDEN)
            .unwrap_or_default()
            .into_iter()
            .map(Into::into)
            .collect(),
        order: ui_state::get(app, ORDER).unwrap_or_default(),
        cache: RefCell::default(),
    };
    app.insert(filter);
}

/// What the sidebar shows now. Rebuilt only when projects, threads or a setting change, so it is
/// cheap to call from a view.
pub fn scope(app: &App) -> Rc<Scope> {
    let (filter, store) = (app.get::<Filter>(), app.get::<Store>());
    let settings = client::settings(app);
    let stamp = Stamp {
        shells: store.shells().map(|(id, shell)| (id.clone(), shell.revision())).collect(),
        mode: settings.sidebar_project_grouping_mode,
        overrides: settings.sidebar_project_grouping_overrides.clone(),
        sort: settings.sidebar_project_sort_order,
        primary: server::primary_environment(app),
    };
    if let Some((from, scope)) = &*filter.cache.borrow()
        && *from == stamp
    {
        return scope.clone();
    }
    let rules =
        Rules { mode: stamp.mode, overrides: &stamp.overrides, primary: stamp.primary.as_deref() };
    let projects = store
        .shells()
        .flat_map(|(env, shell)| shell.projects().map(|project| (env.clone(), project.clone())));
    let mut groups = groups::group(projects, &rules);
    match stamp.sort {
        ProjectSort::Manual => groups::sort_by_hand(&mut groups, &filter.order),
        sort => sort_by_time(store, &mut groups, sort == ProjectSort::CreatedAt),
    }
    let scope = Rc::new(Scope::new(groups, &filter.selected, &filter.hidden));
    filter.cache.replace(Some((stamp, scope.clone())));
    scope
}

/// By the newest thread in each project. One without threads goes by its own date.
fn sort_by_time(store: &Store, groups: &mut [ProjectGroup], created: bool) {
    let mut newest: HashMap<(&str, &str), i64> = HashMap::new();
    for (environment, thread) in store.threads() {
        if thread.is_archived() || !thread.is_listed() {
            continue;
        }
        let at = if created {
            thread.created_at
        } else {
            thread.latest_user_message_at.unwrap_or(thread.updated_at)
        };
        let entry = newest.entry((environment, &thread.project_id)).or_insert(i64::MIN);
        *entry = at.0.max(*entry);
    }
    groups::sort_by_rank(groups, |group| {
        let threads = group.members.iter();
        let threads = threads.filter_map(|m| newest.get(&(&*m.environment, &*m.project.id)));
        threads.max().copied().unwrap_or_else(|| {
            let project = &group.representative().project;
            if created { project.created_at.0 } else { project.updated_at.0 }
        })
    });
}

pub struct EnvironmentName {
    pub id: EnvironmentId,
    pub label: String,
}

/// Every environment the app knows, this machine's own first, then by name.
pub fn environments(app: &App) -> Vec<EnvironmentName> {
    let primary = server::primary_environment(app);
    let from_store = app.get::<Store>().shells().map(|(id, _)| id);
    let ids: HashSet<&EnvironmentId> = app.environments.keys().chain(from_store).collect();
    let label = |id: &EnvironmentId| match app.environments.get(id) {
        Some(environment) if !environment.label.is_empty() => environment.label.clone(),
        _ => id.to_string(),
    };
    let mut all: Vec<EnvironmentName> =
        ids.into_iter().map(|id| EnvironmentName { id: id.clone(), label: label(id) }).collect();
    all.sort_by_cached_key(|e| {
        (Some(&e.id) != primary.as_ref(), e.label.to_lowercase(), e.id.clone())
    });
    all
}

/// Narrows the sidebar to these projects, by [`ProjectGroup::key`]. Empty shows all.
pub fn set_scope(app: &mut App, tx: &mut Tx, keys: Vec<String>) {
    let filter = app.get_mut::<Filter>();
    filter.cache.take();
    filter.selected.clone_from(&keys);
    ui_state::set(app, SELECTED, &keys);
    tx.animated();
}

pub fn clear_scope(app: &mut App, tx: &mut Tx) {
    set_scope(app, tx, Vec::new());
}

/// Adds a project to the ones shown, or takes it out.
pub fn toggle_scope(app: &mut App, tx: &mut Tx, key: &str) {
    let mut keys = scope(app).selected.clone();
    let before = keys.len();
    keys.retain(|selected| selected != key);
    if keys.len() == before {
        keys.push(key.to_owned());
    }
    set_scope(app, tx, keys);
}

/// Hides these environments and shows every other one.
pub fn set_environments_hidden(app: &mut App, tx: &mut Tx, hidden: Vec<EnvironmentId>) {
    let known = environments(app);
    let scope = scope(app);
    let kept = keys_after_hiding(&scope.groups, &app.get::<Filter>().selected, &known, &hidden);
    let filter = app.get_mut::<Filter>();
    filter.hidden.clone_from(&hidden);
    let hidden: Vec<&str> = hidden.iter().map(|id| &**id).collect();
    ui_state::set(app, HIDDEN, &hidden);
    set_scope(app, tx, kept);
}

/// Drops projects that live only on hidden environments, which would leave an empty list. With
/// everything hidden the list is empty anyway, so the choice is kept for when they come back.
fn keys_after_hiding(
    groups: &[ProjectGroup],
    selected: &[String],
    known: &[EnvironmentName],
    hidden: &[EnvironmentId],
) -> Vec<String> {
    if known.iter().all(|environment| hidden.contains(&environment.id)) {
        return selected.to_vec();
    }
    let gone = |key: &String| {
        groups
            .iter()
            .any(|g| g.key == *key && g.members.iter().all(|m| hidden.contains(&m.environment)))
    };
    selected.iter().filter(|key| !gone(key)).cloned().collect()
}

/// Saves the order used when projects are sorted by hand, by [`crate::Member::key`].
pub fn set_project_order(app: &mut App, tx: &mut Tx, order: Vec<String>) {
    let filter = app.get_mut::<Filter>();
    filter.cache.take();
    filter.order.clone_from(&order);
    ui_state::set(app, ORDER, &order);
    tx.animated();
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use t3_store::Project;

    use super::*;

    fn groups() -> Vec<ProjectGroup> {
        let project = |id: &str, root: &str, archived: Option<&str>| -> Arc<Project> {
            let project = json!({
                "id": id, "title": id, "workspaceRoot": root, "archivedAt": archived,
                "repositoryIdentity": { "canonicalKey": id },
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
            });
            Arc::new(serde_json::from_value(project).unwrap())
        };
        let all = [
            ("a", project("both", "/both", None)),
            ("b", project("both", "/both", None)),
            ("b", project("far", "/far", None)),
            ("a", project("old", "/old", Some("2026-01-02T00:00:00Z"))),
        ];
        let rules =
            Rules { mode: ProjectGrouping::Repository, overrides: &BTreeMap::new(), primary: None };
        groups::group(all.map(|(env, project)| (env.into(), project)), &rules)
    }

    fn keys(keys: &[&str]) -> Vec<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn projects_that_are_gone_or_archived_do_not_empty_the_list() {
        let scope = Scope::new(groups(), &keys(&["old", "deleted"]), &["b".into()]);
        assert!(scope.selected.is_empty());
        assert!(scope.contains(&"a".into(), &"both".into()));
        assert!(!scope.contains(&"b".into(), &"both".into()));

        let scope = Scope::new(groups(), &keys(&["far", "deleted"]), &[]);
        assert_eq!(scope.selected, ["far"]);
        assert!(scope.contains(&"b".into(), &"far".into()));
        assert!(!scope.contains(&"a".into(), &"both".into()));
    }

    #[test]
    fn hiding_an_environment_drops_projects_found_only_there() {
        let known = ["a", "b"].map(|id| EnvironmentName { id: id.into(), label: id.into() });
        let selected = keys(&["both", "far", "deleted"]);
        let after = |hidden: &[&str]| {
            let hidden: Vec<EnvironmentId> = hidden.iter().map(|id| (*id).into()).collect();
            keys_after_hiding(&groups(), &selected, &known, &hidden)
        };
        assert_eq!(after(&["b"]), ["both", "deleted"]);
        assert_eq!(after(&["a", "b"]), selected);
    }
}
