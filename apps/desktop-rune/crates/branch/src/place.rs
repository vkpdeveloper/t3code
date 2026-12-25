//! One thread's workspace as it stands, whether it is a draft, empty on the server or at work.

use std::sync::Arc;

use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Project, Store, Thread};

use crate::draft::{Draft, Mode};
use crate::{Branches, checkout, repositories};

pub(crate) struct Place<'a> {
    pub thread: &'a ThreadRef,
    pub project: &'a Arc<Project>,
    pub draft: Option<&'a Draft>,
    pub server: Option<&'a Arc<Thread>>,
    pub started: bool,
    /// What the thread is recorded on, or a new worktree's base.
    pub branch: Option<&'a str>,
    pub worktree: Option<&'a str>,
    mode: Mode,
}

impl<'a> Place<'a> {
    pub fn of(app: &'a App, thread: &'a ThreadRef) -> Option<Self> {
        let store = app.get::<Store>();
        let draft = app.get::<Branches>().drafts.get(thread);
        let server = store.thread(thread);
        let detail = store.detail(thread);
        let started = store.sending(thread).next().is_some()
            || server.is_some_and(|thread| {
                thread.latest_run_id.is_some()
                    || thread.latest_user_message_at.is_some()
                    || thread.active_provider_thread_id.is_some()
            })
            || detail.is_some_and(|detail| !detail.provider_sessions.is_empty());
        // A thread on its way out keeps showing what it was launched with.
        let draft = draft.filter(|_| !started || server.is_none());
        let project = match (draft, server) {
            (Some(draft), _) => &draft.project,
            (None, Some(server)) => &server.project_id,
            (None, None) => return None,
        };
        let project = store.project(&thread.environment, project)?;
        let (branch, worktree, mode) = match (draft, server) {
            (Some(draft), _) => (&draft.branch, &draft.worktree_path, draft.mode),
            (None, Some(server)) => (&server.branch, &server.worktree_path, Mode::Local),
            (None, None) => return None,
        };
        let (branch, worktree) = (branch.as_deref(), worktree.as_deref());
        Some(Self { thread, project, draft, server, started, branch, worktree, mode })
            .map(|place| place.within(app))
    }

    /// A new worktree needs a repository to make it from.
    fn within(mut self, app: &App) -> Self {
        if !self.offers_modes(app) {
            self.mode = Mode::Local;
        }
        self
    }

    pub fn environment(&self) -> &'a EnvironmentId {
        &self.thread.environment
    }

    pub fn root(&self) -> &'a str {
        &self.project.workspace_root
    }

    pub fn cwd(&self) -> &'a str {
        self.worktree.unwrap_or(self.root())
    }

    /// The first message will make a worktree, and `branch` is what it starts from.
    pub fn starts_worktree(&self) -> bool {
        self.mode == Mode::Worktree && self.worktree.is_none()
    }

    pub fn start_from_origin(&self) -> bool {
        self.draft.is_some_and(|draft| draft.start_from_origin)
    }

    /// Until the server has looked, a folder counts as a repository.
    pub fn is_repo(&self, app: &App) -> bool {
        checkout::is_repo(app, self.environment(), self.root()).unwrap_or(true)
    }

    pub fn is_scratch(&self, app: &App) -> bool {
        is_scratch(app, self.environment(), self.project)
    }

    pub fn offers_modes(&self, app: &App) -> bool {
        !self.is_scratch(app) && (self.is_repo(app) || repositories::tracks_any(app, self))
    }

    /// Where it runs can still change: nothing was sent, and no worktree was made for it.
    pub fn is_editable(&self) -> bool {
        !self.started && (self.server.is_none() || self.worktree.is_none() || self.draft.is_some())
    }

    pub fn mode_locked(&self) -> bool {
        self.started || self.server.is_some_and(|thread| thread.worktree_path.is_some())
    }

    pub fn is_running(&self) -> bool {
        self.server.is_some_and(|thread| thread.active_run_id.is_some() || thread.is_working())
    }

    /// Its folder, named by what it is.
    pub fn checkout_label(&self, app: &App) -> String {
        let label = if self.worktree.is_some() { "Current worktree" } else { "Current checkout" };
        t(app, label, &[])
    }
}

pub(crate) fn is_scratch(app: &App, environment: &str, project: &Project) -> bool {
    let config = server::config(app, environment);
    let root = config.and_then(|config| config.get("scratchWorkspaceRoot")?.as_str());
    root == Some(&project.workspace_root)
}

pub(crate) fn machine_label(app: &App, environment: &str) -> String {
    let label = app.environments.get(environment).map_or(environment, |it| it.label.trim());
    if matches!(label.to_lowercase().as_str(), "" | "local" | "local environment") {
        return t(app, "This device", &[]);
    }
    label.to_owned()
}

/// What [`t3_ui::machine_icon`] draws it with.
pub(crate) fn machine_kind(app: &App, environment: &str) -> String {
    let settings = serde_json::to_value(server::settings(app, environment).environment_icon);
    let chosen = settings.ok().and_then(|icon| icon.as_str().map(str::to_owned));
    let reported = || {
        let environment = server::config(app, environment)?.get("environment")?;
        Some(environment.get("platform")?.get("machine")?.as_str()?.to_owned())
    };
    chosen.or_else(reported).unwrap_or_else(|| "server".into())
}

/// The machines that have this project's repository, with the project on each: the usual one first,
/// then by name.
pub(crate) fn machines<'a>(
    app: &'a App,
    place: &Place<'a>,
) -> Vec<(&'a EnvironmentId, &'a Arc<Project>)> {
    let key = |project: &Project| {
        project.repository_identity.as_ref().map(|identity| identity.canonical_key.clone())
    };
    let own = key(place.project);
    let mut found = vec![(place.environment(), place.project)];
    for (environment, project) in app.get::<Store>().projects() {
        let known = found.iter().any(|(id, _)| *id == environment);
        if !known && own.is_some() && key(project) == own {
            found.push((environment, project));
        }
    }
    let primary = server::primary_environment(app);
    found.sort_by_key(|(id, _)| {
        (primary.as_ref() != Some(*id), machine_label(app, id).to_lowercase(), (*id).clone())
    });
    found
}

/// Whether to say which machine it is: there is a choice, or it is not the usual one.
pub(crate) fn shows_machine(app: &App, place: &Place) -> bool {
    let primary = server::primary_environment(app);
    primary.is_some_and(|primary| primary != *place.environment()) || machines(app, place).len() > 1
}
