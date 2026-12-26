//! What the pickers offer, in order. The view draws these and the keyboard walks them.

use std::collections::HashMap;
use std::sync::Arc;

use rune::Tx;
use serde_json::json;
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{server, t, t_in};
use t3_store::{Id, Project, Store};
use t3_ui::{Icon, Toast, toast};

use crate::draft::{self, Machine, Mode, move_draft};
use crate::logic::{self, Ref};
use crate::picker::{self, Column};
use crate::place::{self, Place};
use crate::{Branches, actions, checkout, pull_request};

#[derive(Clone)]
pub(crate) enum Act {
    Mode(Mode),
    Worktree {
        branch: Option<String>,
        path: String,
    },
    PullRequest(String),
    Create(String),
    Ref(Ref),
    LoadMore,
    Move(EnvironmentId, Id),
    /// Without a project, one is made there for threads that have none.
    Machine(EnvironmentId, Option<Id>),
    Balance,
}

pub(crate) enum Lead {
    Icon(Icon),
    Host(String),
    Machine(String),
    Project(EnvironmentId, Arc<Project>),
}

pub(crate) struct Row {
    pub key: String,
    pub label: String,
    pub lead: Option<Lead>,
    pub note: Option<String>,
    pub selected: bool,
    pub disabled: bool,
    pub act: Act,
}

impl Row {
    fn new(key: impl Into<String>, label: String, lead: Lead, act: Act) -> Self {
        let (key, lead) = (key.into(), Some(lead));
        Self { key, label, lead, note: None, selected: false, disabled: false, act }
    }
}

fn filtered(rows: Vec<Row>, query: &str) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    rows.into_iter().filter(|row| row.label.to_lowercase().contains(&query)).collect()
}

/// The rows of a column of the place picker.
pub(crate) fn column(app: &App, place: &Place, column: Column, query: &str) -> Vec<Row> {
    match column {
        Column::Project => filtered(projects(app, place), query),
        Column::Machine => filtered(machines(app, place), query),
        Column::Branch => {
            let mut rows = filtered(modes(app, place), query);
            if place.is_repo(app) {
                rows.extend(refs(app, place, query));
                let listing = checkout::get(app, place.environment(), place.cwd())
                    .map(|checkout| checkout.listing(query.trim()))
                    .unwrap_or_default();
                if listing.has_more {
                    let label = t(app, "Load more", &[]);
                    let row = Row::new("load-more", label, Lead::Icon(Icon::Plus), Act::LoadMore);
                    rows.push(Row { lead: None, ..row });
                }
            }
            rows
        }
    }
}

fn modes(app: &App, place: &Place) -> Vec<Row> {
    let locked = place.mode_locked();
    let mode = |key: &str, label, icon, mode| Row {
        selected: place.starts_worktree() == (mode == Mode::Worktree),
        disabled: locked,
        ..Row::new(key, label, Lead::Icon(icon), Act::Mode(mode))
    };
    let folder = if place.worktree.is_some() { Icon::FolderGit } else { Icon::Folder };
    let mut rows = vec![
        mode("worktree", t(app, "New worktree", &[]), Icon::FolderGit2, Mode::Worktree),
        mode("local", place.checkout_label(app), folder, Mode::Local),
    ];
    if let Some((branch, path)) = actions::previous_worktree(app, place) {
        let label = match &branch {
            Some(branch) => t!(app, "Previous worktree ({branch})", branch = branch),
            None => t(app, "Previous worktree", &[]),
        };
        let act = Act::Worktree { branch, path };
        rows.push(Row::new("previous-worktree", label, Lead::Icon(Icon::FolderGit), act));
    }
    rows
}

/// A pull request to check out, the refs that match, and a new one by this name.
pub(crate) fn refs(app: &App, place: &Place, query: &str) -> Vec<Row> {
    let query = query.trim();
    let checkout = checkout::get(app, place.environment(), place.cwd());
    let listing = checkout.map(|checkout| checkout.listing(query)).unwrap_or_default();
    let shown = actions::shown_branch(app, place);
    let status = checkout::status(app, place.environment(), place.root());
    let host = status.and_then(|status| status.host.as_ref()).map(|(kind, _)| kind.clone());
    let mut rows = Vec::with_capacity(listing.refs.len() + 2);
    if let Some(reference) = logic::pull_request_reference(query) {
        let label = pull_request::checkout_label(app, place);
        let lead = Lead::Host(host.unwrap_or_default());
        let row = Row::new("pull-request", label, lead, Act::PullRequest(reference.clone()));
        rows.push(Row { note: Some(reference), ..row });
    }
    let matching = listing.refs.iter().filter(|item| logic::matches(&item.name, query));
    rows.extend(matching.map(|item| {
        // Remotes and local branches may share a name.
        let kind = if item.is_remote { "remote" } else { "ref" };
        let lead = Lead::Icon(Icon::GitBranch);
        Row {
            note: badge(app, place, item),
            selected: shown.as_ref() == Some(&item.name),
            disabled: actions::is_blocked(app, place, item),
            ..Row::new(
                format!("{kind}:{}", item.name),
                item.name.clone(),
                lead,
                Act::Ref(item.clone()),
            )
        }
    }));
    let name = logic::new_ref_name(query);
    let taken = listing.refs.iter().any(|item| item.name == name);
    if !name.is_empty() && !taken && !place.starts_worktree() {
        let label = t!(app, "Create new ref \"{name}\"", name = &name);
        rows.push(Row::new("create", label, Lead::Icon(Icon::Plus), Act::Create(name)));
    }
    rows
}

fn badge(app: &App, place: &Place, item: &Ref) -> Option<String> {
    let elsewhere = item.worktree_path.as_deref().is_some_and(|path| path != place.root());
    let (context, word) = if item.current {
        ("git ref badge, the checked-out branch", "current")
    } else if elsewhere {
        ("git ref badge, checked out in another worktree", "worktree")
    } else if item.is_remote {
        ("git ref badge, a remote branch", "remote")
    } else if item.is_default {
        ("git ref badge, the default branch", "default")
    } else {
        return None;
    };
    Some(t_in(app, context, word, &[]))
}

fn machines(app: &App, place: &Place) -> Vec<Row> {
    let all = place::machines(app, place);
    let kept = place::keeps_machine(app, place.thread);
    let can_balance = place::can_balance(app, place);
    let balanced = can_balance && place.draft.is_some_and(|it| it.machine != Machine::Picked);
    let row = |(environment, project): (&EnvironmentId, Option<&Arc<Project>>)| Row {
        selected: !balanced && environment == place.environment(),
        disabled: place.started
            || ((place.server.is_some() || kept) && environment != place.environment()),
        ..Row::new(
            &**environment,
            place::machine_label(app, environment),
            Lead::Machine(place::machine_kind(app, environment)),
            Act::Machine(environment.clone(), project.map(|it| it.id.clone())),
        )
    };
    let auto = can_balance.then(|| {
        let label = t(app, "Auto balance", &[]);
        let row = Row::new("auto-balance", label, Lead::Icon(Icon::Scale), Act::Balance);
        Row { selected: balanced, ..row }
    });
    auto.into_iter().chain(all.into_iter().map(row)).collect()
}

/// One row for each repository, whatever machines have it, the busiest first. Picking one keeps
/// the machine when it can.
fn projects(app: &App, place: &Place) -> Vec<Row> {
    let store = app.get::<Store>();
    let mut latest: HashMap<(&EnvironmentId, &Id), t3_store::Timestamp> = HashMap::new();
    for (environment, thread) in store.threads() {
        let time = latest.entry((environment, &thread.project_id)).or_default();
        *time = (*time).max(thread.active_at());
    }
    struct Group<'a> {
        members: Vec<(&'a EnvironmentId, &'a std::sync::Arc<Project>)>,
        latest: t3_store::Timestamp,
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut by_repository: HashMap<String, usize> = HashMap::new();
    for (environment, project) in store.projects() {
        if server::is_scratch(app, environment, &project.workspace_root) {
            continue;
        }
        let known = project.repository_identity.as_ref().map(|it| it.canonical_key.to_string());
        let own = format!("{environment}/{}", project.id);
        let at = *by_repository.entry(known.unwrap_or(own)).or_insert_with(|| {
            groups.push(Group { members: Vec::new(), latest: t3_store::Timestamp::default() });
            groups.len() - 1
        });
        let used = latest.get(&(environment, &project.id)).copied().unwrap_or_default();
        groups[at].latest = groups[at].latest.max(used);
        groups[at].members.push((environment, project));
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.latest));
    let kept = place::keeps_machine(app, place.thread);
    let row = |group: Group| {
        let here = |(environment, _): &&(&EnvironmentId, _)| *environment == place.environment();
        let is_own = |(environment, project): &&(&EnvironmentId, &std::sync::Arc<Project>)| {
            *environment == place.environment() && project.id == place.project.id
        };
        let own = group.members.iter().find(is_own);
        let target = own.or_else(|| group.members.iter().find(here)).or(group.members.first());
        let (environment, project) = target?;
        let lead = Lead::Project((*environment).clone(), (*project).clone());
        let act = Act::Move((*environment).clone(), project.id.clone());
        let key = format!("{environment}/{}", project.id);
        let row = Row::new(key, project.title.to_string(), lead, act);
        Some(Row {
            selected: own.is_some(),
            disabled: kept && *environment != place.environment(),
            ..row
        })
    };
    let mut rows: Vec<Row> = groups.into_iter().filter_map(row).collect();
    rows.extend(no_project(app, place));
    rows
}

/// The way back to a thread without a project: on this machine where it can, else the usual one.
fn no_project(app: &App, place: &Place) -> Option<Row> {
    let own = place.environment();
    let primary = server::primary_environment(app);
    let others = app.environments.keys().filter(|id| server::has_scratch(app, id));
    let environment = [Some(own), primary.as_ref()]
        .into_iter()
        .flatten()
        .find(|id| server::has_scratch(app, id))
        .or_else(|| others.min())?;
    let folder = app.get::<Store>().projects().find(|(at, project)| {
        *at == environment && server::is_scratch(app, at, &project.workspace_root)
    });
    let act = match folder {
        Some((_, project)) => Act::Move(environment.clone(), project.id.clone()),
        None => Act::Machine(environment.clone(), None),
    };
    let lead = Lead::Icon(Icon::MessageSquareDashed);
    Some(Row {
        selected: place.is_scratch(app),
        disabled: environment != own && place::keeps_machine(app, place.thread),
        ..Row::new("no-project", t(app, "No project", &[]), lead, act)
    })
}

pub(crate) fn run(app: &mut App, tx: &mut Tx, thread: &ThreadRef, act: Act) {
    if !matches!(act, Act::LoadMore) {
        app.get_mut::<Branches>().making_scratch = None;
    }
    match act {
        Act::Mode(mode) => {
            picker::focus_column(app, Column::Branch);
            actions::set_mode(app, tx, thread, mode);
        }
        Act::Worktree { branch, path } => actions::enter_worktree(app, tx, thread, branch, path),
        Act::Ref(item) => actions::pick_ref(app, tx, thread, item),
        Act::Create(name) => actions::create_ref(app, tx, thread, &name),
        Act::PullRequest(reference) => {
            picker::close(app, tx);
            pull_request::open_pull_request_checkout(app, tx, thread, &reference);
        }
        Act::LoadMore => {
            let Some(place) = Place::of(app, thread) else { return };
            let (environment, cwd) = (place.environment().clone(), place.cwd().to_owned());
            let query = picker::query(app).trim().to_owned();
            checkout::load_more(app, &environment, &cwd, &query);
        }
        Act::Move(environment, project) => {
            let target = go(app, tx, thread, environment, &project);
            actions::focus_composer(app, tx, &target);
        }
        Act::Machine(environment, Some(project)) => {
            pick_machine(app, tx, thread, environment, &project);
        }
        Act::Machine(environment, None) => make_scratch(app, tx, thread, environment),
        Act::Balance => {
            picker::close(app, tx);
            draft::unsettle(app, tx, thread);
            actions::focus_composer(app, tx, thread);
        }
    }
}

fn pick_machine(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    environment: EnvironmentId,
    project: &Id,
) {
    let target = go(app, tx, thread, environment, project);
    draft::settle(app, &target, Machine::Picked);
    actions::focus_composer(app, tx, &target);
}

/// Moves a draft to the folder for threads without a project on a machine that never used it,
/// unless the draft went somewhere else, was sent or got another pick meanwhile.
fn make_scratch(app: &mut App, tx: &mut Tx, thread: &ThreadRef, environment: EnvironmentId) {
    picker::close(app, tx);
    actions::focus_composer(app, tx, thread);
    let Some((asked, machine)) =
        draft::draft(app, thread).map(|draft| (draft.generation, draft.machine))
    else {
        return;
    };
    // Load balancing would move the draft away before the folder is there.
    draft::settle(app, thread, Machine::Picked);
    let state = app.get_mut::<Branches>();
    let pick = state.ticket();
    state.making_scratch = Some(pick);
    let (thread, target) = (thread.clone(), environment.clone());
    let method = "projects.ensureScratch";
    actions::request(app, tx, &environment, method, json!({}), move |app, tx, answer| {
        let is_waiting = Place::of(app, &thread).is_some_and(|place| {
            place.is_editable() && place.draft.is_some_and(|draft| draft.generation == asked)
        });
        if !is_waiting || app.get::<Branches>().making_scratch != Some(pick) {
            return;
        }
        match answer {
            Ok(value) => {
                let project = value["projectId"].as_str().unwrap_or_default().into();
                pick_machine(app, tx, &thread, target, &project);
            }
            Err(error) => {
                draft::settle(app, &thread, machine);
                let title = t(app, "Could not start without a project", &[]);
                toast(app, tx, Toast::error(title).description(logic::failure(&error)));
            }
        }
    });
}

fn go(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    environment: EnvironmentId,
    project: &Id,
) -> ThreadRef {
    picker::close(app, tx);
    let here = |place: Place| *place.environment() == environment && place.project.id == *project;
    if Place::of(app, thread).is_some_and(here) {
        return thread.clone();
    }
    if move_draft(app, tx, thread, &environment, project) {
        ThreadRef { environment, thread: thread.thread.clone() }
    } else {
        thread.clone()
    }
}
