//! What a thread that has not started will work in.

use std::collections::HashMap;

use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, ThreadRef, intent};
use t3_prefs::{server, t, ui_state};
use t3_store::{
    Id, PullRequestLink, Store, Workspace, WorktreeRepository, link_pull_request, quiet,
};

use crate::place::{self, Place};
use crate::{Branches, checkout, logic, repositories};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// The project folder, or the worktree in [`Draft::worktree_path`].
    #[default]
    Local,
    /// A worktree made when the thread starts.
    Worktree,
}

/// Who chose the machine a draft is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Machine {
    /// Nobody yet. With load balancing on, the least busy one is to be found.
    #[default]
    Unsettled,
    Balanced,
    /// The person, by naming it or by choosing something only it has.
    Picked,
}

/// Where finding the least busy machine stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Balancing {
    Checking,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    pub project: Id,
    /// Identifies this stay in the project, even after a move away and back.
    #[serde(skip)]
    pub generation: u64,
    pub mode: Mode,
    /// The branch to work on or, for a new worktree, to start from.
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    /// Starts a new worktree from the branch as its remote has it.
    pub start_from_origin: bool,
    /// The tracked repositories a new worktree covers. None leaves it to the server.
    pub repositories: Option<Vec<String>>,
    /// The person chose the workspace, so a late default leaves it alone.
    pub explicit: bool,
    pub machine: Machine,
    pub pull_request: Option<PullRequestCheckout>,
}

/// A pull request checked out for a draft. The thread is linked to it once it starts, unless it
/// has moved to another branch by then.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PullRequestCheckout {
    pub url: String,
    pub branch: String,
}

/// A draft changed project or machine. On another machine it is another thread, so its text and
/// settings move from `from` to `to`; the page has moved already.
pub struct DraftMoved {
    pub from: ThreadRef,
    pub to: ThreadRef,
    pub project: Id,
}

/// Starts a new thread's workspace choice with the project's defaults. Does nothing for a thread
/// that has one.
pub fn begin_draft(app: &mut App, tx: &mut Tx, thread: &ThreadRef, project: Id) {
    if !app.get::<Branches>().drafts.contains_key(thread) {
        begin(app, tx, thread, project);
    }
}

pub fn draft<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a Draft> {
    app.try_get::<Branches>()?.drafts.get(thread)
}

/// Has a draft start where another thread works: on its branch, in its worktree if it has one.
pub fn start_beside(app: &mut App, tx: &mut Tx, thread: &ThreadRef, other: &t3_store::Thread) {
    edit(app, thread, |draft| {
        draft.branch.clone_from(&other.branch);
        draft.worktree_path.clone_from(&other.worktree_path);
        draft.mode = if other.worktree_path.is_some() { Mode::Worktree } else { Mode::Local };
        draft.start_from_origin = false;
        draft.explicit = true;
        draft.machine = Machine::Picked;
    });
    tx.animated();
}

/// The machines load balancing can choose from for a new thread, with its project on each. None
/// when the machine is settled by hand, or there is no choice.
pub fn balanced_machines(app: &App, thread: &ThreadRef) -> Option<Vec<(EnvironmentId, Id)>> {
    let place = Place::of(app, thread)?;
    let picked = place.draft?.machine == Machine::Picked;
    if picked || !place::can_balance(app, &place) {
        return None;
    }
    let machines = place::machines(app, &place).into_iter();
    Some(machines.filter_map(|(id, project)| Some((id.clone(), project?.id.clone()))).collect())
}

/// Shows how the search for the least busy machine goes, where the machine's name is.
pub fn show_balancing(app: &mut App, thread: &ThreadRef, state: Option<Balancing>) {
    let shown = &mut app.get_mut::<Branches>().balancing;
    match state {
        Some(state) => shown.insert(thread.clone(), state),
        None => shown.remove(thread),
    };
}

/// Puts a draft on the machine load balancing found. Returns the draft as it is known there.
pub fn balance_draft(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    environment: &EnvironmentId,
    project: &Id,
) -> ThreadRef {
    let to = ThreadRef { environment: environment.clone(), thread: thread.thread.clone() };
    if to != *thread && !move_draft(app, tx, thread, environment, project) {
        return thread.clone();
    }
    settle(app, &to, Machine::Balanced);
    tx.animated();
    to
}

pub(crate) fn settle(app: &mut App, thread: &ThreadRef, machine: Machine) {
    show_balancing(app, thread, None);
    edit(app, thread, |draft| draft.machine = machine);
}

/// Lets load balancing choose again, for a thread that can start on any machine.
pub(crate) fn unsettle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    settle(app, thread, Machine::Unsettled);
    edit(app, thread, |draft| {
        let had_folder = draft.worktree_path.take().is_some();
        if had_folder || draft.mode == Mode::Local {
            draft.branch = None;
        }
    });
    tx.animated();
}

/// Has the picker leave the machine alone while `reason` holds, as the message names something only
/// that machine has.
pub fn keep_machine_while(app: &mut App, reason: fn(&App, &ThreadRef) -> bool) {
    app.get_mut::<Branches>().keeps_machine = Some(reason);
}

/// Whether both projects are the same repository, on whatever machine.
pub fn is_same_repository(app: &App, one: (&str, &str), other: (&str, &str)) -> bool {
    let store = app.get::<Store>();
    let repository = |(environment, project)| {
        let project = store.project(environment, project)?;
        Some(&project.repository_identity.as_ref()?.canonical_key)
    };
    repository(one).is_some_and(|own| repository(other) == Some(own))
}

/// The branch a new worktree starts from is still being looked up.
pub fn is_finding_base(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Branches>().carrying.contains(thread)
        || Place::of(app, thread)
            .is_some_and(|it| it.starts_worktree() && it.branch.is_none() && it.is_repo(app))
}

/// Whether the next message has to go through [`t3_store::launch_thread`]: the thread is not on
/// the server, or it is there, empty, and is to start in a workspace chosen here. For the second
/// kind set `reuse_existing`.
pub fn launches(app: &App, thread: &ThreadRef) -> bool {
    Place::of(app, thread).is_some_and(|place| !place.started && place.draft.is_some())
}

/// Where the thread starts, for [`t3_store::NewThread::workspace`]. The error is what to tell the
/// person instead of sending.
pub fn workspace(app: &App, thread: &ThreadRef) -> Result<Workspace, String> {
    let Some(place) = Place::of(app, thread) else {
        return Ok(Workspace::default());
    };
    let branch = place.branch.map(str::to_owned);
    if let Some(path) = place.worktree {
        return Ok(Workspace::ExistingWorktree { worktree_path: path.to_owned(), branch });
    }
    if !place.starts_worktree() {
        // Its own record of the branch may be older than what the folder has checked out.
        let branch = checkout::current_branch(app, &place).or(branch);
        return Ok(Workspace::Root { branch });
    }
    let base_ref = match (place.is_repo(app), branch) {
        (false, _) => {
            let named = repositories::base_branch(app, &thread.environment, &place.project.id);
            named.unwrap_or_else(|| "HEAD".into())
        }
        (true, Some(branch)) => branch,
        (true, None) => {
            return Err(t(app, "Select a base branch before sending in New worktree mode.", &[]));
        }
    };
    let draft = place.draft;
    let chosen = draft.and_then(|draft| draft.repositories.clone());
    let chosen = chosen.filter(|_| !place.project.tracked_folders.is_empty());
    Ok(Workspace::Worktree {
        base_ref: Some(base_ref),
        branch: None,
        start_from_origin: draft.is_some_and(|draft| draft.start_from_origin).then_some(true),
        repositories: chosen
            .map(|paths| paths.into_iter().map(|path| WorktreeRepository { path }).collect()),
    })
}

/// Forgets a draft that was thrown away.
pub fn end_draft(app: &mut App, thread: &ThreadRef) {
    let state = app.get_mut::<Branches>();
    state.drafts.remove(thread);
    state.holds.remove(thread);
    state.picks.remove(thread);
    state.carrying.remove(thread);
    state.balancing.remove(thread);
    ui_state::remove(app, &saved_key(thread));
}

/// Moves a draft to a project, which may be on another machine. It starts over with that project's
/// defaults, but keeps its workspace choice when it is the same repository.
pub fn move_draft(
    app: &mut App,
    tx: &mut Tx,
    from: &ThreadRef,
    environment: &EnvironmentId,
    project: &Id,
) -> bool {
    let Some(before) = draft(app, from).cloned() else { return false };
    if from.environment != *environment && place::keeps_machine(app, from) {
        return false;
    }
    let same =
        is_same_repository(app, (&from.environment, &before.project), (environment, project));
    let to = ThreadRef { environment: environment.clone(), thread: from.thread.clone() };
    end_draft(app, from);
    begin(app, tx, &to, project.clone());
    if same && before.explicit {
        edit(app, &to, |draft| {
            draft.mode = before.mode;
            draft.start_from_origin = before.start_from_origin;
            draft.explicit = true;
        });
        if let Some(branch) = before.branch.filter(|_| before.mode == Mode::Worktree) {
            checkout::carry_base(app, tx, &to, branch);
        }
    }
    if app.route == Route::Thread(from.clone()) && *from != to {
        app.emit(tx, intent::Navigate(Route::Thread(to.clone())));
    }
    app.emit(tx, DraftMoved { from: from.clone(), to, project: project.clone() });
    tx.animated();
    true
}

fn begin(app: &mut App, tx: &mut Tx, thread: &ThreadRef, project: Id) {
    let environment = &thread.environment;
    let configured = server::project_settings(app, environment, &project);
    let known = app.get::<Store>().project(environment, &project).cloned();
    let own = known.as_ref().and_then(|project| project.default_thread_env_mode.clone());
    let setting = |mode: Option<server::ThreadEnvMode>| match mode {
        Some(server::ThreadEnvMode::Worktree) => Mode::Worktree,
        _ => Mode::Local,
    };
    let overrides = &server::settings(app, environment).project_settings_overrides;
    let overridden =
        overrides.get(&*project).is_some_and(|own| own.contains_key("defaultThreadEnvMode"));
    let mode = match own {
        Some(own) if !overridden => {
            if &*own == "worktree" {
                Mode::Worktree
            } else {
                Mode::Local
            }
        }
        _ => setting(configured.default_thread_env_mode),
    };
    // A project just made by name has nothing committed to branch from yet.
    let from_environment =
        !overridden && known.as_ref().is_none_or(|it| it.default_thread_env_mode.is_none());
    let fresh = known.as_ref().is_some_and(|known| is_new_folder(app, environment, known));
    let mode = if from_environment && fresh { Mode::Local } else { mode };
    let generation = app.get_mut::<Branches>().ticket();
    let started = Draft {
        generation,
        repositories: repositories::remembered(app, environment, &project),
        start_from_origin: mode == Mode::Worktree && configured.new_worktrees_start_from_origin,
        mode,
        project,
        ..Draft::default()
    };
    save(app, thread, started);
    tx.animated();
    if from_environment
        && configured.default_thread_env_mode.is_none()
        && let Some(known) = known
    {
        read_project_file(app, thread, generation, &known.workspace_root);
    }
}

fn is_new_folder(app: &App, environment: &str, project: &t3_store::Project) -> bool {
    let root = server::config(app, environment).and_then(|config| config.get("newProjectsRoot"));
    let below = root
        .and_then(Value::as_str)
        .and_then(|root| logic::relative(&project.workspace_root, root))
        .is_some_and(|rest| !rest.is_empty() && !rest.contains(['/', '\\']));
    below && app.get::<Store>().threads_of(environment, &project.id).is_empty()
}

/// The repository's own default in `t3.json`. It lands late, so it gives way to anything chosen.
fn read_project_file(app: &App, thread: &ThreadRef, generation: u64, root: &str) {
    let payload = json!({ "cwd": root, "relativePath": "t3.json", "allowMissing": true });
    let target = thread.clone();
    app.call(&thread.environment, "projects.readFile", payload, move |app, tx, reply| {
        let contents =
            reply.ok().and_then(|reply| Some(reply.get("contents")?.as_str()?.to_owned()));
        let file: Option<Value> = contents.and_then(|text| serde_json::from_str(&text).ok());
        let mode = file.as_ref().and_then(|file| file.get("defaultThreadEnvMode")?.as_str());
        if mode != Some("worktree")
            || draft(app, &target)
                .is_none_or(|draft| draft.generation != generation || draft.explicit)
        {
            return;
        }
        let from_origin =
            server::settings(app, &target.environment).new_worktrees_start_from_origin;
        edit(app, &target, |draft| {
            draft.mode = Mode::Worktree;
            draft.start_from_origin = from_origin;
        });
        tx.animated();
    });
}

/// Changes the choice of a thread that has not started, taking an empty server thread's record as
/// the starting point.
pub(crate) fn edit(app: &mut App, thread: &ThreadRef, change: impl FnOnce(&mut Draft)) {
    let Some(place) = Place::of(app, thread).filter(|place| !place.started) else { return };
    let mut draft = place.draft.cloned().unwrap_or_else(|| Draft {
        project: place.project.id.clone(),
        branch: place.branch.map(str::to_owned),
        worktree_path: place.worktree.map(str::to_owned),
        ..Draft::default()
    });
    change(&mut draft);
    let state = app.get_mut::<Branches>();
    state.picks.remove(thread);
    state.holds.remove(thread);
    save(app, thread, draft);
}

fn saved_key(thread: &ThreadRef) -> String {
    format!("draft-workspace:{}/{}", thread.environment, thread.thread)
}

fn save(app: &mut App, thread: &ThreadRef, draft: Draft) {
    ui_state::set(app, &saved_key(thread), &draft);
    app.get_mut::<Branches>().drafts.insert(thread.clone(), draft);
}

/// The drafts of the last time the app was open.
pub(crate) fn saved(app: &App) -> HashMap<ThreadRef, Draft> {
    let keys = ui_state::keys(app, "draft-workspace:");
    let read = |key: &str| {
        // Thread ids have no slash; an environment's might.
        let (environment, thread) = key.strip_prefix("draft-workspace:")?.rsplit_once('/')?;
        let thread = ThreadRef { environment: environment.into(), thread: thread.into() };
        Some((thread, ui_state::get::<Draft>(app, key)?))
    };
    keys.filter_map(read).collect()
}

/// Ends the drafts that have become threads.
pub(crate) fn retire(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let drafts = app.get::<Branches>().drafts.keys();
    let here = drafts.filter(|thread| thread.environment == *environment);
    let finished = |thread: &&ThreadRef| {
        app.get::<Store>().thread(thread).is_some_and(|row| {
            // Moving an empty server thread invalidates its old project's workspace choice.
            draft(app, thread).is_some_and(|draft| draft.project != row.project_id)
                || Place::of(app, thread).is_none_or(|place| place.started)
        })
    };
    let done: Vec<ThreadRef> = here.filter(finished).cloned().collect();
    for thread in done {
        let checkout = draft(app, &thread).and_then(|draft| {
            if app.get::<Store>().thread(&thread)?.project_id != draft.project {
                return None;
            }
            draft.pull_request.clone().filter(|it| draft.branch.as_ref() == Some(&it.branch))
        });
        end_draft(app, &thread);
        let link = checkout.and_then(|checkout| {
            let (host, repository, number) = logic::pull_request_path(&checkout.url)?;
            let source = "manual".into();
            Some(PullRequestLink {
                host,
                repository,
                number,
                url: checkout.url,
                source,
                ..Default::default()
            })
        });
        if let Some(link) = link {
            link_pull_request(app, tx, &thread, &link, quiet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(id: &str) -> (App, ThreadRef) {
        let mut app = App::default();
        t3_store::register(&mut app);
        let shown = t3_store::fixtures::fill(&mut app);
        crate::register(&mut app);
        let thread = ThreadRef { environment: shown.long.environment, thread: id.into() };
        (app, thread)
    }

    #[test]
    fn a_move_keeps_only_a_workspace_chosen_by_hand() {
        let (mut app, thread) = setup("draft");
        let mut tx = Tx::default();
        let project = Id::from("atlas");
        begin_draft(&mut app, &mut tx, &thread, project.clone());
        let default = draft(&app, &thread).unwrap().mode;
        let other = if default == Mode::Local { Mode::Worktree } else { Mode::Local };
        for explicit in [false, true] {
            edit(&mut app, &thread, |draft| {
                draft.mode = other;
                draft.explicit = explicit;
            });
            move_draft(&mut app, &mut tx, &thread, &thread.environment, &project);
            assert_eq!(draft(&app, &thread).unwrap().mode, if explicit { other } else { default });
        }
    }

    #[test]
    fn a_moved_empty_thread_sends_in_its_server_workspace() {
        let (mut app, thread) = setup("new");
        let old = Draft { project: "atlas".into(), mode: Mode::Worktree, ..Default::default() };
        app.get_mut::<Branches>().drafts.insert(thread.clone(), old);
        app.emit(&mut Tx::default(), t3_store::ShellChanged(thread.environment.clone()));
        assert!(!launches(&app, &thread));
        assert_eq!(&*Place::of(&app, &thread).unwrap().project.id, "field-notes");
    }

    #[test]
    fn choosing_a_base_cancels_the_carried_branch_lookup() {
        let (mut app, thread) = setup("draft");
        t3_ui::register(&mut app);
        let mut tx = Tx::default();
        begin_draft(&mut app, &mut tx, &thread, "atlas".into());
        edit(&mut app, &thread, |it| it.mode = Mode::Worktree);
        app.get_mut::<Branches>().carrying.insert(thread.clone());
        let picked = logic::Ref { name: "chosen".into(), is_remote: true, ..Default::default() };
        crate::actions::pick_ref(&mut app, &mut tx, &thread, picked);
        assert!(!is_finding_base(&app, &thread));
        assert_eq!(draft(&app, &thread).unwrap().branch.as_deref(), Some("chosen"));
    }
}
