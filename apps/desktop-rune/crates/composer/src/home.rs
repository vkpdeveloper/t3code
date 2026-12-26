//! The threads written on the home page before they exist on a server, one per project and group.

use rune::Tx;
use serde::{Deserialize, Serialize};
use t3_branch::DraftMoved;
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::ui_state;
use t3_store::{Id, ShellChanged, Store, ThreadGroup, new_id};

use crate::Composer;

const SAVED: &str = "composer.homes";
const LAST_PROJECT: &str = "composer.lastProject";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Home {
    pub environment: EnvironmentId,
    pub thread: Id,
    pub project: Id,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<ThreadGroup>,
    /// Its machine has listed the project. A new one is answered for before it is listed, so only
    /// a project that was there can be gone.
    #[serde(default)]
    listed: bool,
}

impl Home {
    fn in_group(&self, group: Option<&ThreadGroup>) -> bool {
        self.group.as_ref().map(|it| &it.id) == group.map(|it| &it.id)
    }

    pub fn thread_ref(&self) -> ThreadRef {
        ThreadRef { environment: self.environment.clone(), thread: self.thread.clone() }
    }
}

pub(crate) fn load(app: &App) -> Vec<Home> {
    ui_state::get(app, SAVED).unwrap_or_default()
}

fn save(app: &mut App) {
    let homes = app.get::<Composer>().homes.clone();
    ui_state::set(app, SAVED, &homes);
}

pub(crate) fn register(app: &mut App) {
    app.on::<ShellChanged>(|app, tx, _| ensure(app, tx));
    app.on::<DraftMoved>(|app, tx, moved| {
        let listed = app.get::<Store>().project(&moved.to.environment, &moved.project).is_some();
        let composer = app.get_mut::<Composer>();
        // A move ends the old project's pending work, even when the thread id stays the same.
        composer.checks.remove(&moved.from);
        composer.finding.remove(&moved.from);
        composer.held.remove(&moved.from);
        if moved.from != moved.to
            && let Some(mut draft) = composer.drafts.remove(&moved.from)
        {
            draft.unsaved = false;
            composer.drafts.insert(moved.to.clone(), draft);
        }
        for home in &mut composer.homes {
            if home.thread_ref() == moved.from {
                home.environment = moved.to.environment.clone();
                home.project = moved.project.clone();
                home.listed = listed;
            }
        }
        if moved.from != moved.to {
            crate::saved::forget(app, &moved.from);
            crate::saved::touch(app, &moved.to);
            if app.route == Route::Home {
                crate::focus(app, tx, &moved.to);
            }
        }
        if moved.from.environment != moved.to.environment {
            t3_model_picker::discard_draft(app, &moved.from);
        }
        t3_model_picker::start_draft(app, &moved.to, &moved.project, None);
        remember(app, &moved.to.environment, &moved.project);
        save(app);
    });
}

pub(crate) fn current(app: &App) -> Option<&Home> {
    app.try_get::<Composer>()?.homes.first()
}

/// Makes sure the home page has a thread to write, in a project that exists.
pub(crate) fn ensure(app: &mut App, tx: &mut Tx) {
    let store = app.get::<Store>();
    if let Some(home) = current(app) {
        let listed = store.project(&home.environment, &home.project).is_some();
        // Until its machine connects nobody knows whether the project is still there.
        if listed || !home.listed || store.shell(&home.environment).is_none() {
            if listed && !home.listed {
                app.get_mut::<Composer>().homes[0].listed = true;
                save(app);
            }
            return;
        }
    }
    let last: Option<(EnvironmentId, Id)> = ui_state::get(app, LAST_PROJECT);
    let last = last.filter(|(environment, project)| store.project(environment, project).is_some());
    let project = last.or_else(|| {
        let mut open = store.projects().filter(|(_, project)| project.archived_at.is_none());
        open.next().map(|(environment, project)| (environment.clone(), project.id.clone()))
    });
    let Some((environment, project)) = project else { return };
    // What was written for a project that is gone goes on in the next one.
    if let Some(gone) = current(app).map(Home::thread_ref)
        && t3_branch::move_draft(app, tx, &gone, &environment, &project)
    {
        return;
    }
    start(app, tx, &environment, &project, None, false);
    if app.route == Route::Home
        && let Some(home) = current(app)
    {
        crate::focus(app, tx, &home.thread_ref());
    }
}

/// Brings the project's unsent thread to the home page, or begins one.
pub(crate) fn start(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    group: Option<&ThreadGroup>,
    exact: bool,
) -> ThreadRef {
    let listed = app.get::<Store>().project(environment, project).is_some();
    // Load balancing may have taken what was written for it to another machine.
    let homes = &app.get::<Composer>().homes;
    let balanced = homes.iter().position(|home| {
        let there = (&*home.environment, &*home.project);
        !exact
            && home.in_group(group)
            && t3_branch::draft(app, &home.thread_ref())
                .is_some_and(|draft| draft.machine == t3_branch::Machine::Balanced)
            && t3_branch::is_same_repository(app, there, (&**environment, &**project))
    });
    let own = |home: &Home| {
        home.environment == *environment && home.project == *project && home.in_group(group)
    };
    let at = homes.iter().position(own).or(balanced);
    let homes = &mut app.get_mut::<Composer>().homes;
    let home = match at {
        Some(at) => Home { group: group.cloned(), ..homes.remove(at) },
        None => {
            let (environment, project) = (environment.clone(), project.clone());
            Home { environment, thread: new_id(), project, group: group.cloned(), listed }
        }
    };
    open(app, tx, home)
}

pub(crate) fn open(app: &mut App, tx: &mut Tx, home: Home) -> ThreadRef {
    let thread = home.thread_ref();
    let (environment, project) = (home.environment.clone(), home.project.clone());
    app.get_mut::<Composer>().homes.insert(0, home);
    let (environment, project) = (&environment, &project);
    t3_branch::begin_draft(app, tx, &thread, project.clone());
    let from = match &app.route {
        Route::Thread(from) => Some(from.clone()),
        _ => None,
    };
    t3_model_picker::start_draft(app, &thread, project, from.as_ref());
    remember(app, environment, project);
    save(app);
    tx.animated();
    thread
}

/// The thread was sent, so the page needs another one.
pub(crate) fn finish(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let homes = &mut app.get_mut::<Composer>().homes;
    let Some(at) = homes.iter().position(|home| home.thread_ref() == *thread) else { return };
    let Home { environment, project, .. } = homes.remove(at);
    start(app, tx, &environment, &project, None, false);
}

/// Drops a new thread. The one on the home page is replaced by an empty one.
pub(crate) fn remove(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if current(app).is_some_and(|home| home.thread_ref() == *thread) {
        return finish(app, tx, thread);
    }
    app.get_mut::<Composer>().homes.retain(|home| home.thread_ref() != *thread);
    save(app);
}

/// Where the text of a thread that could not start goes: the project's new thread. It is that
/// thread again unless something else has been written there since.
pub(crate) fn reopen(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    project: &Id,
    group: Option<ThreadGroup>,
) -> ThreadRef {
    let homes = &app.get::<Composer>().homes;
    let own = |home: &&Home| {
        home.environment == thread.environment
            && home.project == *project
            && home.in_group(group.as_ref())
    };
    let other = homes.iter().find(own).map(Home::thread_ref);
    if let Some(other) = other {
        if !crate::is_empty(app, &other) || t3_attachments::count(app, &other) > 0 {
            return other;
        }
        app.get_mut::<Composer>().homes.retain(|home| home.thread_ref() != other);
        t3_branch::end_draft(app, &other);
        t3_model_picker::discard_draft(app, &other);
    }
    let (environment, id) = (thread.environment.clone(), thread.thread.clone());
    let listed = app.get::<Store>().project(&environment, project).is_some();
    let home = Home { environment, thread: id, project: project.clone(), group, listed };
    app.get_mut::<Composer>().homes.insert(0, home);
    t3_branch::begin_draft(app, tx, thread, project.clone());
    save(app);
    thread.clone()
}

fn remember(app: &mut App, environment: &EnvironmentId, project: &Id) {
    ui_state::set(app, LAST_PROJECT, &(environment, project));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_within_a_machine_cancels_the_pending_send() {
        let mut app = App::default();
        let mut tx = Tx::default();
        let dir = std::env::temp_dir().join(&*new_id());
        t3_prefs::register_in(&mut app, &dir);
        t3_store::register(&mut app);
        t3_model_picker::register(&mut app);
        t3_branch::register(&mut app);
        app.insert(Composer::default());
        register(&mut app);
        let thread = ThreadRef { environment: "a".into(), thread: "t".into() };
        t3_branch::begin_draft(&mut app, &mut tx, &thread, "one".into());
        app.get_mut::<Composer>().finding.insert(thread.clone(), new_id());
        t3_branch::move_draft(&mut app, &mut tx, &thread, &thread.environment, &"two".into());
        assert!(!app.get::<Composer>().finding.contains_key(&thread));
        drop(app);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_upload_pins_the_draft_to_its_machine() {
        let mut app = App::default();
        let mut tx = Tx::default();
        t3_store::register(&mut app);
        t3_attachments::register(&mut app);
        t3_branch::register(&mut app);
        t3_branch::keep_machine_while(&mut app, crate::keeps_machine);
        app.insert(Composer::default());
        let thread = ThreadRef { environment: "a".into(), thread: "t".into() };
        t3_branch::begin_draft(&mut app, &mut tx, &thread, "one".into());
        let file =
            t3_store::Attachment { id: "upload".into(), kind: "file".into(), ..Default::default() };
        t3_attachments::put_back(&mut app, &mut tx, &thread, vec![file]);
        t3_branch::move_draft(&mut app, &mut tx, &thread, &"b".into(), &"two".into());
        assert!(t3_branch::draft(&app, &thread).is_some());
        assert_eq!(t3_attachments::count(&app, &thread), 1);
    }
}
