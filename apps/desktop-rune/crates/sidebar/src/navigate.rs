//! Which thread is open in the store as the route changes, visits, and moving along the list. Page
//! history itself lives in `t3_sidebar_chrome`, which hears the same intent first.

use rune::Tx;
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::ui_state;
use t3_store::{Store, Timestamp, close_thread, open_thread, quiet, visit};

use crate::list::thread_key;
use crate::state::{self, Sidebar};

/// The thread that was open, as environment and id, so the next launch opens on it.
const LAST: &str = "sidebar.openThread";

pub fn last_open(app: &App) -> Option<ThreadRef> {
    let (environment, thread): (String, String) = ui_state::get(app, LAST)?;
    Some(ThreadRef { environment: environment.into(), thread: thread.into() })
}

/// Opens the thread the app was closed on once its machine has listed it, unless the person went
/// somewhere first.
fn reopen(app: &mut App, tx: &mut Tx, environment: &str) {
    let last = &app.get::<Sidebar>().reopen;
    let Some(thread) = last.clone().filter(|it| &*it.environment == environment) else { return };
    let store = app.get::<Store>();
    let is_there = store.thread(&thread).is_some_and(|it| !it.is_archived());
    if !is_there && !store.shell(environment).is_some_and(|it| it.is_loaded()) {
        return;
    }
    app.get_mut::<Sidebar>().reopen = None;
    if is_there && app.route == Route::Home {
        app.emit(tx, Navigate(Route::Thread(thread)));
    }
}

#[derive(Default)]
pub struct Open {
    thread: Option<ThreadRef>,
    /// The thread was in the store at some point, so its removal can be told from its launch.
    present: bool,
    /// The finished run it was last marked visited for.
    visited: Option<Timestamp>,
}

pub fn open_thread_of(app: &App) -> Option<&ThreadRef> {
    match &app.route {
        Route::Thread(thread) => Some(thread),
        _ => None,
    }
}

/// Where the open thread continues, when that is on another connected machine.
fn moved_to(app: &App) -> Option<ThreadRef> {
    let thread = app.get::<Store>().thread(open_thread_of(app)?)?;
    let there = t3_machines::continues_at(thread.handoff.as_ref()?)?;
    app.environments.contains_key(&there.environment).then_some(there)
}

pub fn on_navigate(app: &mut App, tx: &mut Tx, route: &Route) {
    app.route = route.clone();
    crate::select::clear(app);
    let sidebar = app.get_mut::<Sidebar>();
    sidebar.cursor = None;
    sidebar.reopen = None;
    sidebar.touch();
    tx.animated();
    if let Some(there) = moved_to(app) {
        return app.emit(tx, Navigate(Route::Thread(there)));
    }
    let next = open_thread_of(app).cloned();
    match (route, &next) {
        (_, Some(it)) => ui_state::set(app, LAST, &(&*it.environment, &*it.thread)),
        (Route::Home, None) => ui_state::remove(app, LAST),
        _ => {}
    }
    if app.get::<Sidebar>().open.thread == next {
        return;
    }
    if let Some(thread) = &next {
        open_thread(app, thread);
    }
    let known = next.as_ref().and_then(|thread| app.get::<Store>().thread(thread));
    let settled = known.is_some_and(|thread| thread.is_settled());
    let open = Open {
        present: known.is_some(),
        visited: known.and_then(|thread| thread.latest_run_completed_at),
        thread: next.clone(),
    };
    let present = open.present;
    let before = std::mem::replace(&mut app.get_mut::<Sidebar>().open, open);
    if let Some(thread) = before.thread {
        close_thread(app, &thread);
    }
    let Some(thread) = next else { return };
    if present {
        visit(app, tx, &thread, true, None, quiet);
    }
    // Pressing a row it already shows moves nothing; one further away scrolls into view.
    tx.scroll_into_view_in(state::LIST, thread_key(&thread, settled));
}

/// Keeps the open thread read as it finishes, and leaves it when it is deleted.
pub fn follow_open_thread(app: &mut App, tx: &mut Tx, environment: &str) {
    reopen(app, tx, environment);
    let open = &app.get::<Sidebar>().open;
    let Some(thread) = open.thread.clone().filter(|it| &*it.environment == environment) else {
        return;
    };
    let (was_present, visited) = (open.present, open.visited);
    let store = app.get::<Store>();
    if store.thread(&thread).is_none() {
        if was_present && store.shell(environment).is_none_or(|shell| shell.is_loaded()) {
            app.emit(tx, Navigate(Route::Home));
        }
        return;
    }
    if let Some(there) = moved_to(app) {
        return app.emit(tx, Navigate(Route::Thread(there)));
    }
    let store = app.get::<Store>();
    let Some(shell) = store.thread(&thread) else { return };
    let (completed, unread) = (shell.latest_run_completed_at, shell.is_unread());
    let open = &mut app.get_mut::<Sidebar>().open;
    (open.present, open.visited) = (true, completed);
    // Marking it unread by hand changes no run, so that stays.
    if unread && visited != completed {
        visit(app, tx, &thread, false, None, quiet);
    }
}

/// The next or previous thread as the list shows them, going round at the ends.
pub fn move_by(app: &mut App, tx: &mut Tx, forward: bool) {
    let list = state::list(app);
    let count = list.threads().count();
    if count == 0 {
        return;
    }
    let open = open_thread_of(app);
    let current = list.threads().position(|thread| Some(thread) == open);
    let next = match (current, forward) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(at), true) => (at + 1) % count,
        (Some(at), false) => (at + count - 1) % count,
    };
    jump(app, tx, next);
}

pub fn jump(app: &mut App, tx: &mut Tx, index: usize) {
    if let Some(thread) = state::list(app).threads().nth(index) {
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
    }
}
