//! Whose settings the pages show: every environment, one of them, a project or one checkout.
//!
//! For a page that shows one server at a time, [`environment`] and [`project`] are enough. Pages
//! that can change several at once go through [`scope`]. Listen for [`ScopeChanged`] to load again.

use std::rc::Rc;

use rune::Tx;
use t3_core::{App, EnvironmentId, intent};
use t3_prefs::{server, t, t_in};
use t3_sidebar_chrome::{self as chrome, EnvironmentName, Member, ProjectGroup};
use t3_store::Id;

use crate::Settings;

/// Another target was chosen, or a server came or went.
pub struct ScopeChanged;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    All,
    Environment,
    Project,
    Checkout,
    /// The chosen target is gone or was never whole. [`Scope::reason`] says why.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub environment: EnvironmentId,
    /// Set when a project or checkout is chosen.
    pub project: Option<Id>,
}

#[derive(Clone, Debug)]
pub struct Scope {
    pub kind: Kind,
    pub label: String,
    /// Everything a change goes to, whether or not it is connected.
    pub targets: Vec<Target>,
    pub reason: Option<String>,
}

/// The choice as made in the menus.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    /// A [`ProjectGroup::key`].
    pub project: Option<String>,
    pub environment: Option<EnvironmentId>,
    /// A [`Member::key`].
    pub checkout: Option<String>,
}

impl Selection {
    /// Keeps the project. A checkout belongs to one environment, so it goes.
    pub fn with_environment(&self, environment: Option<EnvironmentId>) -> Self {
        Self { project: self.project.clone(), environment, checkout: None }
    }

    pub fn with_project(&self, project: Option<String>) -> Self {
        Self { project, environment: self.environment.clone(), checkout: None }
    }

    pub fn with_checkout(&self, checkout: Option<&Member>) -> Self {
        Self {
            project: self.project.clone(),
            environment: checkout.map(|m| m.environment.clone()).or(self.environment.clone()),
            checkout: checkout.map(|m| m.key.clone()),
        }
    }
}

pub fn register(app: &mut App) {
    app.on::<intent::Connected>(|app, tx, _| app.emit(tx, ScopeChanged));
    app.on::<intent::Disconnected>(|app, tx, _| app.emit(tx, ScopeChanged));
}

pub fn selection(app: &App) -> &Selection {
    &app.get::<Settings>().selection
}

pub fn select(app: &mut App, tx: &mut Tx, selection: Selection) {
    let settings = app.get_mut::<Settings>();
    settings.selection = selection;
    settings.drafts.clear();
    app.emit(tx, ScopeChanged);
    tx.animated();
}

pub fn scope(app: &App) -> Scope {
    let sidebar = chrome::scope(app);
    let found = resolve(selection(app), &sidebar.groups, &chrome::environments(app));
    let say = |source: &str| t(app, source, &[]);
    match found {
        Ok((kind, label, targets)) => {
            let label = match label {
                Label::All => say("All environments"),
                Label::Plain(name) => name,
                Label::AllCheckouts(group) => format!("{group} / {}", say("All checkouts")),
            };
            Scope { kind, label, targets, reason: None }
        }
        Err(reason) => Scope {
            kind: Kind::Unavailable,
            label: String::new(),
            targets: Vec::new(),
            reason: Some(say(reason)),
        },
    }
}

enum Label {
    All,
    Plain(String),
    AllCheckouts(String),
}

type Resolved = Result<(Kind, Label, Vec<Target>), &'static str>;

fn resolve(chosen: &Selection, groups: &[ProjectGroup], known: &[EnvironmentName]) -> Resolved {
    let name = |id: &EnvironmentId| known.iter().find(|e| e.id == *id).map(|e| e.label.as_str());
    let named = match &chosen.environment {
        Some(id) => Some(name(id).ok_or("This environment is no longer available.")?),
        None => None,
    };
    let Some(key) = &chosen.project else {
        if chosen.checkout.is_some() {
            return Err("Select a project to choose one of its checkouts.");
        }
        let one = chosen.environment.iter().cloned();
        let ids: Vec<_> = match named {
            Some(_) => one.collect(),
            None => known.iter().map(|environment| environment.id.clone()).collect(),
        };
        let targets = ids.into_iter().map(|environment| Target { environment, project: None });
        return Ok(match named {
            Some(name) => (Kind::Environment, Label::Plain(name.to_owned()), targets.collect()),
            None => (Kind::All, Label::All, targets.collect()),
        });
    };
    let group = groups.iter().find(|group| group.key == *key);
    let group = group.ok_or("This project is no longer available.")?;
    let members: Vec<&Member> = group
        .members
        .iter()
        .filter(|m| chosen.environment.as_ref().is_none_or(|id| m.environment == *id))
        .filter(|m| chosen.checkout.as_ref().is_none_or(|key| m.key == *key))
        .collect();
    let targets = members.iter().map(|m| Target {
        environment: m.environment.clone(),
        project: Some(m.project.id.clone()),
    });
    let targets = targets.collect();
    if chosen.checkout.is_some() {
        let member = members.first().ok_or(
            "This checkout is no longer available in the selected project and environment.",
        )?;
        let place = name(&member.environment)
            .ok_or("This checkout's environment is no longer available.")?;
        let shares = |m: &&Member| m.environment == member.environment;
        let mut label = format!("{} / {place}", group.title);
        if group.members.iter().filter(shares).count() > 1 {
            label = format!("{label} · {}", member.project.workspace_root);
        }
        return Ok((Kind::Checkout, Label::Plain(label), targets));
    }
    if members.is_empty() {
        return Err("This project has no checkout on this environment.");
    }
    let label = match named {
        Some(name) => Label::Plain(format!("{} / {name}", group.title)),
        None => Label::AllCheckouts(group.title.clone()),
    };
    Ok((Kind::Project, label, targets))
}

/// The environment a page about one server shows: the chosen one, else this window's own.
pub fn environment(app: &App) -> Option<EnvironmentId> {
    let chosen = selection(app);
    let connected = |id: &EnvironmentId| app.environments.contains_key(id);
    if let Some(id) = &chosen.environment {
        return Some(id.clone());
    }
    let sidebar = chrome::scope(app);
    let group =
        chosen.project.as_ref().and_then(|key| sidebar.groups.iter().find(|g| g.key == *key));
    let holds = |id: &EnvironmentId| {
        group.is_none_or(|group| group.members.iter().any(|m| m.environment == *id))
    };
    server::primary_environment(app).filter(holds).or_else(|| {
        let known = chrome::environments(app);
        known.into_iter().map(|e| e.id).find(|id| connected(id) && holds(id))
    })
}

/// The chosen project on [`environment`], `None` for all of them.
pub fn project(app: &App) -> Option<Id> {
    let environment = environment(app)?;
    let targets = scope(app).targets;
    targets.into_iter().find(|target| target.environment == environment)?.project
}

pub fn environment_label(app: &App, environment: &str) -> String {
    let known = app.environments.get(environment).map(|found| found.label.clone());
    known.filter(|label| !label.is_empty()).unwrap_or_else(|| environment.to_owned())
}

/// Several names as one phrase.
pub fn names(app: &App, environments: impl IntoIterator<Item = EnvironmentId>) -> String {
    let names: Vec<String> =
        environments.into_iter().map(|id| environment_label(app, &id)).collect();
    names.join(", ")
}

pub fn is_ready(app: &App, environment: &str) -> bool {
    app.environments.contains_key(environment) && server::is_loaded(app, environment)
}

/// Projects that have a checkout on the chosen environment, by name, archived ones too.
pub fn projects(app: &App) -> Vec<ProjectGroup> {
    let sidebar = chrome::scope(app);
    let here = selection(app).environment.as_ref();
    let mut groups: Vec<ProjectGroup> = sidebar
        .groups
        .iter()
        .filter(|g| here.is_none_or(|id| g.members.iter().any(|m| m.environment == *id)))
        .cloned()
        .collect();
    groups.sort_by_cached_key(|group| group.title.to_lowercase());
    groups
}

/// What tells a project apart from the others: that it is archived, its machines when another has
/// the same name, and its folder when that is still not enough or `full` asks for it.
pub fn project_details(
    app: &App,
    group: &ProjectGroup,
    all: &[ProjectGroup],
    full: bool,
) -> String {
    let machines = |group: &ProjectGroup| {
        let mut names: Vec<String> = Vec::new();
        for member in &group.members {
            let name = environment_label(app, &member.environment);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(", ")
    };
    let mut twins = all.iter().filter(|g| g.key != group.key && g.title == group.title).peekable();
    let own = twins.peek().is_some().then(|| machines(group));
    let folder = full
        || match &own {
            Some(own) => twins.any(|twin| machines(twin) == *own),
            None => chrome::environments(app).len() > 1,
        };
    let archived = group.archived.then(|| t_in(app, "project state", "Archived", &[]));
    let folder = folder.then(|| group.representative().project.workspace_root.clone());
    archived.into_iter().chain(own).chain(folder).collect::<Vec<_>>().join(" · ")
}

/// The chosen project's checkouts, when it has several in one environment to tell apart.
pub fn checkouts(app: &App) -> Vec<Member> {
    let chosen = selection(app);
    let sidebar: Rc<_> = chrome::scope(app);
    let group = sidebar.groups.iter().find(|g| Some(&g.key) == chosen.project.as_ref());
    let members: Vec<Member> = group
        .into_iter()
        .flat_map(|group| &group.members)
        .filter(|m| chosen.environment.as_ref().is_none_or(|id| m.environment == *id))
        .cloned()
        .collect();
    let together = members.windows(2).all(|pair| pair[0].environment == pair[1].environment);
    if members.len() > 1 && together { members } else { Vec::new() }
}

/// The folder's name, or all of its path when another checkout has the same name.
pub fn checkout_label(member: &Member, all: &[Member]) -> String {
    let folder = |member: &Member| {
        let path = member.project.workspace_root.trim_end_matches(['/', '\\']);
        path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned()
    };
    let name = folder(member);
    if name.is_empty() || all.iter().filter(|other| folder(other) == name).count() > 1 {
        return member.project.workspace_root.clone();
    }
    name
}

/// Why nothing on a server's page can be changed now, if so.
pub fn blocked(app: &App, environment: &str) -> Option<String> {
    if app.environments.contains_key(environment) {
        let loading = !server::is_loaded(app, environment);
        return loading.then(|| t(app, "Loading…", &[]));
    }
    let label = environment_label(app, environment);
    Some(t(app, "Reconnect {label} to change its settings.", &[("label", label.into())]))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;

    fn member(environment: &str, id: &str, root: &str) -> Member {
        let project = json!({
            "id": id, "title": id, "workspaceRoot": root,
            "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
        });
        Member {
            environment: environment.into(),
            project: Arc::new(serde_json::from_value(project).unwrap()),
            key: chrome::checkout_key(environment, root),
        }
    }

    fn setup() -> (Vec<ProjectGroup>, Vec<EnvironmentName>) {
        let group = |key: &str, members| ProjectGroup {
            key: key.into(),
            title: key.to_uppercase(),
            members,
            pinned: false,
            archived: false,
        };
        let app = [("a", "one", "/one"), ("a", "two", "/two"), ("b", "three", "/one")];
        let app = app.map(|(env, id, root)| member(env, id, root));
        let groups = vec![group("app", app.into()), group("far", vec![member("b", "x", "/x")])];
        let known =
            ["a", "b"].map(|id| EnvironmentName { id: id.into(), label: id.to_uppercase() });
        (groups, known.into())
    }

    fn chosen(
        project: Option<&str>,
        environment: Option<&str>,
        checkout: Option<&str>,
    ) -> Selection {
        Selection {
            project: project.map(Into::into),
            environment: environment.map(Into::into),
            checkout: checkout.map(Into::into),
        }
    }

    fn resolved(selection: &Selection) -> Result<(Kind, String, usize), &'static str> {
        let (groups, known) = setup();
        resolve(selection, &groups, &known).map(|(kind, label, targets)| {
            let label = match label {
                Label::All => "all".to_owned(),
                Label::Plain(label) => label,
                Label::AllCheckouts(group) => format!("{group} all"),
            };
            (kind, label, targets.len())
        })
    }

    #[test]
    fn a_choice_names_every_target_it_changes() {
        let ok = |project, environment, checkout| {
            resolved(&chosen(project, environment, checkout)).unwrap()
        };
        assert_eq!(ok(None, None, None), (Kind::All, "all".into(), 2));
        assert_eq!(ok(None, Some("b"), None), (Kind::Environment, "B".into(), 1));
        assert_eq!(ok(Some("app"), None, None), (Kind::Project, "APP all".into(), 3));
        assert_eq!(ok(Some("app"), Some("a"), None), (Kind::Project, "APP / A".into(), 2));
        let one = ok(Some("app"), Some("a"), Some("a:/two"));
        assert_eq!(one, (Kind::Checkout, "APP / A · /two".into(), 1));
        assert_eq!(ok(Some("app"), Some("b"), Some("b:/one")).1, "APP / B");
    }

    #[test]
    fn a_target_that_is_gone_says_so_instead_of_widening() {
        let why = |project, environment, checkout| {
            resolved(&chosen(project, environment, checkout)).unwrap_err()
        };
        assert!(why(None, Some("c"), None).starts_with("This environment"));
        assert!(why(Some("gone"), None, None).starts_with("This project is no longer"));
        assert!(why(Some("far"), Some("a"), None).starts_with("This project has no checkout"));
        assert!(why(Some("app"), Some("a"), Some("a:/gone")).starts_with("This checkout"));
        assert!(why(None, None, Some("a:/one")).starts_with("Select a project"));
    }

    #[test]
    fn changing_one_choice_keeps_the_ones_that_still_make_sense() {
        let start = chosen(Some("app"), Some("a"), Some("a:/one"));
        assert_eq!(start.with_environment(Some("b".into())), chosen(Some("app"), Some("b"), None));
        assert_eq!(start.with_project(None), chosen(None, Some("a"), None));
        let member = member("b", "three", "/one");
        assert_eq!(
            start.with_checkout(Some(&member)),
            chosen(Some("app"), Some("b"), Some("b:/one"))
        );
        assert_eq!(start.with_checkout(None), chosen(Some("app"), Some("a"), None));
    }
}
