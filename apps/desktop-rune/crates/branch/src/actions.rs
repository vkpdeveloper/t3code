//! Moving a thread to another branch, worktree or mode.

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, RpcError, ThreadRef, intent};
use t3_prefs::{server, t};
use t3_store::{Store, restore_workspace, set_workspace};
use t3_ui::{Toast, toast};

use crate::draft::{Machine, Mode, edit};
use crate::logic::{self, Ref};
use crate::place::Place;
use crate::{Branches, checkout, picker};

/// The branch a pick leads to, shown until the folder's own status says the same.
pub(crate) struct Hold {
    pub branch: String,
    cwd: String,
    /// What the folder was on. Its status still says this until Git's change reaches it.
    replaces: Option<String>,
    /// Git has not answered yet.
    pub pending: bool,
}

/// [`App::call`] that also answers when the environment is not connected.
pub(crate) fn request(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    method: &str,
    payload: Value,
    reply: impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) + Send + 'static,
) {
    if app.environments.contains_key(environment) {
        app.call(environment, method, payload, reply);
    } else {
        reply(app, tx, Err(RpcError::Disconnected("not connected".into())));
    }
}

pub(crate) fn focus_composer(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    app.emit(tx, intent::InsertText { thread: thread.clone(), text: String::new() });
}

/// The branch to show: where a pick is going, else what the folder has checked out, or for a new
/// worktree the base.
pub(crate) fn shown_branch(app: &App, place: &Place) -> Option<String> {
    if let Some(hold) = app.get::<Branches>().holds.get(place.thread) {
        return Some(hold.branch.clone());
    }
    let recorded = || place.branch.map(str::to_owned);
    if place.starts_worktree() {
        return recorded().or_else(|| checkout::current_branch(app, place));
    }
    let known = checkout::status(app, place.environment(), place.cwd());
    match known.filter(|status| status.is_repo) {
        Some(status) => status.branch.clone(),
        None => checkout::current_branch(app, place).or_else(recorded),
    }
}

/// A server move now precedes the checkout. Once Git answers, a different folder means
/// another pick has already moved the thread on.
pub(crate) fn prune_holds(app: &mut App) {
    let caught_up = |(thread, hold): &(&ThreadRef, &Hold)| {
        let Some(place) = Place::of(app, thread) else { return true };
        let status = checkout::status(app, place.environment(), &hold.cwd);
        !hold.pending
            && (place.cwd() != hold.cwd
                || status.is_some_and(|status| status.branch != hold.replaces))
    };
    let holds = app.get::<Branches>().holds.iter();
    let done: Vec<ThreadRef> = holds.filter(caught_up).map(|(thread, _)| thread.clone()).collect();
    for thread in done {
        app.get_mut::<Branches>().holds.remove(&thread);
    }
}

pub(crate) fn is_switching(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Branches>().holds.get(thread).is_some_and(|hold| hold.pending)
}

/// Where picking `item` leads. None for the base of a new worktree, which moves nothing.
pub(crate) fn target(app: &App, place: &Place, item: &Ref) -> Option<logic::Target> {
    if place.starts_worktree() {
        return None;
    }
    let status = checkout::status(app, place.environment(), place.root());
    let checkout = status.and_then(|status| status.root.as_deref());
    Some(logic::target(place.root(), checkout, place.worktree, item))
}

/// A thread at work keeps its folder.
pub(crate) fn is_blocked(app: &App, place: &Place, item: &Ref) -> bool {
    place.is_running() && target(app, place, item).is_some_and(|target| !target.stays)
}

pub(crate) fn pick_ref(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: Ref) {
    let Some(place) = Place::of(app, thread) else { return };
    let base = place.starts_worktree();
    if !base && is_switching(app, thread) {
        return;
    }
    picker::close(app, tx);
    focus_composer(app, tx, thread);
    if base {
        app.get_mut::<Branches>().carrying.remove(thread);
        edit(app, thread, |draft| {
            draft.explicit = true;
            // Another machine may not have a local branch.
            if !item.is_remote {
                draft.machine = Machine::Picked;
            }
            draft.branch = Some(item.name);
        });
        return;
    }
    let state = app.get_mut::<Branches>();
    let pick = state.ticket();
    state.picks.insert(thread.clone(), pick);
    let Some(path) = item.worktree_path.clone() else {
        return switch(app, tx, thread, &item, pick);
    };
    // The list, even a fresh one, can predate a checkout an agent made itself.
    let payload = json!({ "cwd": path, "query": &item.name, "refKind": "local", "limit": 1 });
    let target = thread.clone();
    checkout::find_refs(app, tx, &thread.environment, payload, move |app, tx, fresh| {
        if app.get::<Branches>().picks.get(&target) == Some(&pick) {
            let item = logic::confirm(&item, fresh.as_deref());
            switch(app, tx, &target, &item, pick);
        }
    });
}

fn switch(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Ref, pick: u64) {
    let Some(place) = Place::of(app, thread) else { return };
    if is_blocked(app, &place, item) {
        let title = t(app, "Stop the current turn to switch worktrees.", &[]);
        return toast(app, tx, Toast::warning(title));
    }
    let Some(target) = target(app, &place, item) else { return };
    let selection = target.selection(place.server.is_some());
    if selection == logic::Selection::Reuse {
        return apply(app, tx, thread, &item.name, target.worktree.as_deref());
    }
    let payload = json!({ "cwd": &target.cwd, "refName": &item.name });
    let name = logic::local_name(item).to_owned();
    let previous = place
        .server
        .filter(|_| selection == logic::Selection::MoveThenSwitch)
        .map(|row| (row.branch.clone(), row.worktree_path.clone()));
    let is_remote = item.is_remote;
    let read = move |reply: &Value, name: String| {
        let made = reply.get("refName").and_then(Value::as_str).filter(|_| is_remote);
        made.map_or(name, str::to_owned)
    };
    let failed = "Failed to switch ref.";
    let change = Change { method: "vcs.switchRef", payload, name, target, pick, failed, previous };
    run(app, tx, thread, change, read);
}

/// Makes a branch in the thread's folder and switches to it.
pub(crate) fn create_ref(app: &mut App, tx: &mut Tx, thread: &ThreadRef, typed: &str) {
    let name = logic::new_ref_name(typed);
    let Some(place) = Place::of(app, thread) else { return };
    if name.is_empty() || place.starts_worktree() || is_switching(app, thread) {
        return;
    }
    let target = logic::Target {
        cwd: place.cwd().to_owned(),
        worktree: place.worktree.map(str::to_owned),
        reuse: false,
        stays: true,
    };
    picker::close(app, tx);
    focus_composer(app, tx, thread);
    let state = app.get_mut::<Branches>();
    let pick = state.ticket();
    state.picks.insert(thread.clone(), pick);
    let payload = json!({ "cwd": &target.cwd, "refName": &name, "switchRef": true });
    let failed = "Failed to create and switch ref.";
    let change =
        Change { method: "vcs.createRef", payload, name, target, pick, failed, previous: None };
    run(app, tx, thread, change, |reply, name| {
        reply.get("refName").and_then(Value::as_str).map_or(name, str::to_owned)
    });
}

struct Change {
    method: &'static str,
    payload: Value,
    /// Shown before Git answers.
    name: String,
    target: logic::Target,
    pick: u64,
    failed: &'static str,
    previous: Option<(Option<String>, Option<String>)>,
}

fn run(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    change: Change,
    read: impl FnOnce(&Value, String) -> String + Send + 'static,
) {
    let Change { ref name, ref target, .. } = change;
    let status = checkout::status(app, &thread.environment, &target.cwd);
    let hold = Hold {
        branch: name.clone(),
        cwd: target.cwd.clone(),
        replaces: status.and_then(|status| status.branch.clone()),
        pending: true,
    };
    app.get_mut::<Branches>().holds.insert(thread.clone(), hold);
    tx.animated();
    // Let the server refuse a move before touching a checkout other threads may share.
    if change.previous.is_some() {
        let picked = thread.clone();
        let branch = name.clone();
        let worktree = target.worktree.clone();
        set_workspace(
            app,
            tx,
            thread,
            Some(&branch),
            worktree.as_deref(),
            move |app, tx, result| match result {
                Ok(()) => checkout_ref(app, tx, &picked, change, read),
                Err(error) => {
                    app.get_mut::<Branches>().holds.remove(&picked);
                    switch_error(app, tx, change.failed, error);
                    tx.animated();
                }
            },
        );
    } else {
        checkout_ref(app, tx, thread, change, read);
    }
}

fn switch_error(app: &mut App, tx: &mut Tx, failed: &'static str, error: RpcError) {
    if error != RpcError::Interrupted {
        let title = t(app, failed, &[]);
        toast(app, tx, Toast::error(title).description(logic::failure(&error)));
    }
}

fn checkout_ref(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    change: Change,
    read: impl FnOnce(&Value, String) -> String + Send + 'static,
) {
    let Change { method, payload, name, target, pick, failed, previous } = change;
    let picked = thread.clone();
    request(app, tx, &thread.environment, method, payload, move |app, tx, reply| {
        let thread = picked;
        checkout::reload(app, &thread.environment, &target.cwd);
        tx.animated();
        let held = app.get_mut::<Branches>().holds.remove(&thread);
        match reply {
            Ok(reply) => {
                let branch = read(&reply, name.clone());
                // The draft was sent elsewhere meanwhile. A started thread stays with its folder.
                let latest = app.get::<Branches>().picks.get(&thread) == Some(&pick);
                if !latest && Place::of(app, &thread).is_none_or(|place| !place.started) {
                    return;
                }
                if previous.is_none() || branch != name {
                    apply(app, tx, &thread, &branch, target.worktree.as_deref());
                }
                if let Some(held) = held {
                    let hold = Hold { branch, pending: false, ..held };
                    app.get_mut::<Branches>().holds.insert(thread, hold);
                    prune_holds(app);
                }
            }
            Err(error) => {
                switch_error(app, tx, failed, error);
                if let Some((branch, worktree)) = previous {
                    let expected = name.clone();
                    let picked = thread.clone();
                    restore_workspace(
                        app,
                        tx,
                        &thread,
                        branch.as_deref(),
                        worktree.as_deref(),
                        &name,
                        move |app, tx, result| {
                            if let Err(error) = result
                                && app
                                    .get::<Store>()
                                    .thread(&picked)
                                    .and_then(|row| row.branch.as_ref())
                                    == Some(&expected)
                            {
                                switch_error(app, tx, failed, error);
                            }
                        },
                    );
                }
            }
        }
    });
}

/// Records the thread's new branch and folder.
fn apply(app: &mut App, tx: &mut Tx, thread: &ThreadRef, branch: &str, worktree: Option<&str>) {
    let Some(place) = Place::of(app, thread) else { return };
    let (started, on_server) = (place.started, place.server.is_some());
    // An empty server thread without a choice of its own stays the server's.
    if !started && (!on_server || place.draft.is_some()) {
        edit(app, thread, |draft| {
            draft.branch = Some(branch.to_owned());
            draft.worktree_path = worktree.map(str::to_owned);
            draft.mode = if worktree.is_some() { Mode::Worktree } else { Mode::Local };
            draft.machine = Machine::Picked;
        });
    }
    if on_server {
        let target = thread.clone();
        set_workspace(app, tx, thread, Some(branch), worktree, move |app, tx, result| {
            if let Err(error) = result {
                app.get_mut::<Branches>().holds.remove(&target);
                switch_error(app, tx, "Failed to switch ref.", error);
            }
        });
    }
    tx.animated();
}

pub(crate) fn set_mode(app: &mut App, tx: &mut Tx, thread: &ThreadRef, mode: Mode) {
    let Some(place) = Place::of(app, thread) else { return };
    if place.mode_locked() || !place.offers_modes(app) {
        return;
    }
    let (environment, root) = (place.environment().clone(), place.root().to_owned());
    let from_origin = server::project_settings(app, &environment, &place.project.id)
        .new_worktrees_start_from_origin;
    edit(app, thread, |draft| {
        draft.explicit = true;
        draft.start_from_origin = mode == Mode::Worktree && from_origin;
        draft.mode = mode;
        if mode == Mode::Worktree {
            draft.worktree_path = None;
        }
    });
    app.get_mut::<Branches>().carrying.remove(thread);
    checkout::ensure(app, &environment, &root, "");
    checkout::apply_default_base(app, &environment, &root);
    tx.animated();
}

pub(crate) fn set_start_from_origin(app: &mut App, tx: &mut Tx, thread: &ThreadRef, on: bool) {
    edit(app, thread, |draft| {
        draft.start_from_origin = on;
        draft.explicit = true;
    });
    tx.animated();
}

/// The worktree another thread of the project used last.
pub(crate) fn previous_worktree(app: &App, place: &Place) -> Option<(Option<String>, String)> {
    if place.server.is_some() || place.mode_locked() {
        return None;
    }
    let threads = app.get::<Store>().threads_of(place.environment(), &place.project.id);
    let others = threads.into_iter().filter(|thread| {
        let path = thread.worktree_path.as_deref();
        path.is_some() && path != place.worktree
    });
    let last = others.max_by_key(|thread| thread.updated_at)?;
    Some((last.branch.clone(), last.worktree_path.clone()?))
}

pub(crate) fn enter_worktree(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    branch: Option<String>,
    path: String,
) {
    edit(app, thread, |draft| {
        draft.branch = branch;
        draft.worktree_path = Some(path);
        draft.mode = Mode::Worktree;
        draft.machine = Machine::Picked;
        draft.explicit = true;
    });
    picker::close(app, tx);
    focus_composer(app, tx, thread);
}

/// The open thread, or on the home page the one being written.
pub(crate) fn on_screen(app: &App) -> Option<ThreadRef> {
    match &app.route {
        Route::Thread(thread) => Some(thread.clone()),
        Route::Home => app.get::<Branches>().shown.clone(),
        _ => None,
    }
}

pub(crate) fn toggle_worktree(app: &mut App, tx: &mut Tx) {
    let Some(thread) = on_screen(app) else { return };
    let Some(place) = Place::of(app, &thread) else { return };
    let mode = if place.starts_worktree() { Mode::Local } else { Mode::Worktree };
    set_mode(app, tx, &thread, mode);
}

pub(crate) fn use_previous_worktree(app: &mut App, tx: &mut Tx) {
    let Some(thread) = on_screen(app) else { return };
    let previous = Place::of(app, &thread)
        .filter(|place| place.offers_modes(app))
        .and_then(|place| previous_worktree(app, &place));
    if let Some((branch, path)) = previous {
        enter_worktree(app, tx, &thread, branch, path);
    }
}
