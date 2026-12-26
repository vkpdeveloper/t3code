//! One thread's workspace as it stands, whether it is a draft, empty on the server or at work.

use std::sync::Arc;

use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{client, server, t};
use t3_store::{Project, Store, Thread};

use crate::draft::{Draft, Mode};
use crate::{Branches, checkout, draft, repositories};

/// The folder on disk now. A new worktree uses the project root until its first message creates it.
pub fn project_folder<'a>(app: &'a App, thread: &'a ThreadRef) -> Option<(&'a Project, &'a str)> {
    let place = Place::resolve(app, thread)?;
    Some((place.project, place.cwd()))
}

pub(crate) struct Place<'a> {
    pub thread: &'a ThreadRef,
    pub project: &'a Arc<Project>,
    pub draft: Option<&'a Draft>,
    pub server: Option<&'a Thread>,
    pub started: bool,
    /// What the thread is recorded on, or a new worktree's base.
    pub branch: Option<&'a str>,
    pub worktree: Option<&'a str>,
    mode: Mode,
}

impl<'a> Place<'a> {
    pub fn of(app: &'a App, thread: &'a ThreadRef) -> Option<Self> {
        Self::resolve(app, thread).map(|place| place.within(app))
    }

    fn resolve(app: &'a App, thread: &'a ThreadRef) -> Option<Self> {
        let store = app.try_get::<Store>()?;
        let draft = draft(app, thread);
        let detail = store.detail(thread).filter(|detail| detail.is_loaded());
        let server = store.thread(thread).map(Arc::as_ref).or_else(|| detail.map(|it| &it.thread));
        let started = store.sending(thread).next().is_some()
            || server.is_some_and(|thread| {
                thread.latest_run_id.is_some()
                    || thread.latest_user_message_at.is_some()
                    || thread.active_provider_thread_id.is_some()
            })
            || detail.is_some_and(|detail| !detail.provider_sessions.is_empty());
        // A thread on its way out keeps showing what it was launched with.
        let draft = draft.filter(|_| !started || server.is_none());
        let (project, branch, worktree, mode) = match draft {
            Some(draft) => (&draft.project, &draft.branch, &draft.worktree_path, draft.mode),
            None => {
                let row = server?;
                (&row.project_id, &row.branch, &row.worktree_path, Mode::Local)
            }
        };
        let project = store.project(&thread.environment, project)?;
        let (branch, worktree) = (branch.as_deref(), worktree.as_deref());
        Some(Self { thread, project, draft, server, started, branch, worktree, mode })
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
        server::is_scratch(app, self.environment(), self.root())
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

/// The machines this thread could run on, with its project on each: the usual one first, then by
/// name. A thread without a project can run on any that has a folder for those, and has no project
/// there until the folder is first used.
pub(crate) fn machines<'a>(
    app: &'a App,
    place: &Place<'a>,
) -> Vec<(&'a EnvironmentId, Option<&'a Arc<Project>>)> {
    let key = |project: &Project| {
        project.repository_identity.as_ref().map(|identity| identity.canonical_key.clone())
    };
    let store = app.get::<Store>();
    let own = key(place.project);
    let mut found = vec![(place.environment(), Some(place.project))];
    if place.is_scratch(app) {
        let others = app.environments.keys().filter(|id| *id != place.environment());
        found.extend(others.filter(|id| server::has_scratch(app, id)).map(|id| {
            let is_folder = |(at, project): &(&EnvironmentId, &Arc<Project>)| {
                *at == id && server::is_scratch(app, id, &project.workspace_root)
            };
            (id, store.projects().find(is_folder).map(|(_, project)| project))
        }));
    } else if own.is_some() {
        for (environment, project) in store.projects() {
            let known = found.iter().any(|(id, _)| *id == environment);
            if !known && key(project) == own {
                found.push((environment, Some(project)));
            }
        }
    }
    let primary = server::primary_environment(app);
    found.sort_by_key(|(id, _)| {
        (primary.as_ref() != Some(*id), machine_label(app, id).to_lowercase(), (*id).clone())
    });
    found
}

/// The message names something only its machine has.
pub(crate) fn keeps_machine(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Branches>().keeps_machine.is_some_and(|reason| reason(app, thread))
}

/// Load balancing is on, and could find this thread another machine.
pub(crate) fn can_balance(app: &App, place: &Place) -> bool {
    client::settings(app).load_balancing_enabled
        && !place.started
        && place.server.is_none()
        && place.worktree.is_none()
        && !place.is_scratch(app)
        && !keeps_machine(app, place.thread)
        && machines(app, place).len() > 1
}

/// Whether to say which machine it is: there is a choice, or it is not the usual one.
pub(crate) fn shows_machine(app: &App, place: &Place) -> bool {
    let primary = server::primary_environment(app);
    primary.is_some_and(|primary| primary != *place.environment()) || machines(app, place).len() > 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Branches;

    #[test]
    fn files_follow_the_chosen_folder_until_the_thread_starts() {
        let mut app = App::default();
        t3_store::register(&mut app);
        let shown = t3_store::fixtures::fill(&mut app);
        let home =
            ThreadRef { environment: shown.long.environment.clone(), thread: "unsent".into() };
        assert!(project_folder(&app, &home).is_none());
        let (_, checkout) = project_folder(&app, &shown.long).unwrap();
        assert_eq!(checkout, "/home/dev/.worktrees/atlas/search");

        app.insert(Branches::default());
        let draft = Draft { project: shown.project, mode: Mode::Worktree, ..Draft::default() };
        app.get_mut::<Branches>().drafts.insert(home.clone(), draft.clone());
        let (project, cwd) = project_folder(&app, &home).unwrap();
        assert_eq!(cwd, project.workspace_root);

        let draft = Draft { worktree_path: Some("/chosen".into()), ..draft };
        let drafts = &mut app.get_mut::<Branches>().drafts;
        drafts.insert(home.clone(), draft.clone());
        drafts.insert(shown.long.clone(), draft);
        assert_eq!(project_folder(&app, &home).unwrap().1, "/chosen");
        assert_eq!(
            project_folder(&app, &shown.long).unwrap().1,
            "/home/dev/.worktrees/atlas/search"
        );
    }
}
