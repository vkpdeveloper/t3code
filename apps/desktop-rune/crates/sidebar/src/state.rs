//! The sidebar's own state and the cached list built from it and the store.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use rune::Tx;
use t3_core::{App, EnvironmentId, ThreadRef, motion};
use t3_prefs::{client, ui_state};
use t3_sidebar_chrome::Scope;
use t3_store::{Store, ThreadStatus, Timestamp};

use crate::drafts::OnHome;
use crate::drag::Dragging;
use crate::frame::Frame;
use crate::list::{self, Entry, FolderInput, Input, List, SETTLED_FIRST};
use crate::navigate::Open;
use crate::select::Selection;

/// Key of the scrolling list, for revealing rows and finding the one under the pointer.
pub const LIST: &str = "sidebar-list";

const TOGGLED: &str = "sidebar.toggled";
/// Headings of deleted groups would otherwise pile up.
const TOGGLED_LIMIT: usize = 200;

pub struct Sidebar {
    pub frame: Frame,
    pub open: Open,
    /// The thread from the last launch, until it opens or something else does.
    pub reopen: Option<ThreadRef>,
    pub selection: Selection,
    /// The row the arrow keys are on. The open thread when None.
    pub cursor: Option<String>,
    pub drag: Option<Dragging>,
    pub drop_target: Option<crate::drop_files::Target>,
    /// The unsent thread on the home page, as it was when it came there.
    pub on_home: RefCell<OnHome>,
    /// The unsent thread whose menu was last open.
    pub draft_menu: Option<ThreadRef>,
    /// The project whose menu was last open.
    pub folder_menu: String,
    pub settled_shown: usize,
    /// Oldest first, so the limit drops the stalest.
    toggled: Vec<String>,
    toggled_set: HashSet<String>,
    expanded: HashSet<String>,
    returns: Returns,
    edits: u64,
    armed: Option<Timestamp>,
    cache: RefCell<Option<Cache>>,
}

/// Differs whenever something the list reads has changed.
#[derive(Clone)]
pub struct Stamp {
    /// Another one whenever a project, the filter or a sort order changes.
    scope: Rc<Scope>,
    rest: u64,
}

impl PartialEq for Stamp {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.scope, &other.scope) && self.rest == other.rest
    }
}

struct Cache {
    stamp: Stamp,
    /// When a snooze or a grace period ends and the list changes by itself.
    until: Option<Timestamp>,
    list: Rc<List>,
}

impl Sidebar {
    pub fn load(app: &App) -> Self {
        let toggled: Vec<String> = ui_state::get(app, TOGGLED).unwrap_or_default();
        Self {
            frame: Frame::load(app),
            open: Open::default(),
            reopen: crate::navigate::last_open(app),
            selection: Selection::default(),
            cursor: None,
            drag: None,
            drop_target: None,
            on_home: RefCell::default(),
            draft_menu: None,
            folder_menu: String::new(),
            settled_shown: SETTLED_FIRST,
            toggled_set: toggled.iter().cloned().collect(),
            toggled,
            expanded: HashSet::new(),
            returns: Returns::default(),
            edits: 0,
            armed: None,
            cache: RefCell::default(),
        }
    }

    /// Call after changing anything the list is built from.
    pub fn touch(&mut self) {
        self.edits += 1;
    }

    pub fn toggle_all_in_folder(&mut self, folder: &str) {
        if !self.expanded.remove(folder) {
            self.expanded.insert(folder.to_owned());
        }
        self.touch();
    }
}

/// Lets the rows move to their new places.
pub fn glide(tx: &mut Tx) {
    tx.animated();
    tx.motion(motion::ROWS);
}

/// Opens or closes a heading and remembers it.
pub fn toggle(app: &mut App, tx: &mut Tx, key: &str) {
    let sidebar = app.get_mut::<Sidebar>();
    if sidebar.toggled_set.remove(key) {
        sidebar.toggled.retain(|known| known != key);
    } else {
        sidebar.toggled_set.insert(key.to_owned());
        sidebar.toggled.push(key.to_owned());
        if sidebar.toggled.len() > TOGGLED_LIMIT {
            let oldest = sidebar.toggled.remove(0);
            sidebar.toggled_set.remove(&oldest);
        }
    }
    sidebar.touch();
    let toggled = sidebar.toggled.clone();
    ui_state::set(app, TOGGLED, &toggled);
    glide(tx);
}

fn stamp(app: &App) -> Stamp {
    let mut hasher = DefaultHasher::new();
    let mut shells: Vec<_> =
        app.get::<Store>().shells().map(|(id, shell)| (id, shell.revision())).collect();
    shells.sort_unstable();
    (shells, app.get::<Sidebar>().edits, t3_bots::chat_threads(app)).hash(&mut hasher);
    Stamp { scope: t3_sidebar_chrome::scope(app), rest: hasher.finish() }
}

/// The rows to show now. Built again only when something it reads has changed.
pub fn list(app: &App) -> Rc<List> {
    let sidebar = app.get::<Sidebar>();
    let (now, stamp) = (Timestamp::now(), stamp(app));
    if let Some(cache) = &*sidebar.cache.borrow()
        && cache.stamp == stamp
        && cache.until.is_none_or(|until| now < until)
    {
        return cache.list.clone();
    }
    let (list, until) = build(app, sidebar, now);
    let list = Rc::new(list);
    *sidebar.cache.borrow_mut() = Some(Cache { stamp, until, list: list.clone() });
    list
}

/// [`list`] as it would be with nothing being dragged.
pub fn list_at_rest(app: &mut App) -> List {
    let drag = app.get_mut::<Sidebar>().drag.take();
    let list = build(app, app.get::<Sidebar>(), Timestamp::now()).0;
    app.get_mut::<Sidebar>().drag = drag;
    list
}

/// Every thread the project and environment filters let through, and when that or a snooze next
/// changes by itself.
fn gather(
    app: &App,
    sidebar: &Sidebar,
    scope: &Scope,
    now: Timestamp,
) -> (Vec<Entry>, Option<Timestamp>) {
    let store = app.get::<Store>();
    let bots = t3_bots::chat_threads(app);
    let mut until = sidebar.returns.next_deadline(now);
    let mut entries = Vec::new();
    for (environment, shell) in store.shells() {
        for thread in shell.threads() {
            if !scope.contains(environment, &thread.project_id) || !is_shown(store, thread) {
                continue;
            }
            let id = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
            if bots.contains(&id) {
                continue;
            }
            let snoozed = shell.is_snoozed(thread, now);
            if let Some(wakes) = thread.snoozed_until.filter(|_| snoozed) {
                until = Some(until.map_or(wakes, |at| at.min(wakes)));
            }
            entries.push(Entry {
                working: is_at_work(shell, thread) || sidebar.returns.is_waiting(&id, now),
                returned: sidebar.returns.returned(&id, thread.active_order_at),
                snoozed,
                shell: thread.clone(),
                thread: id,
            });
        }
    }
    (entries, until)
}

fn build(app: &App, sidebar: &Sidebar, now: Timestamp) -> (List, Option<Timestamp>) {
    let settings = client::settings(app);
    let scope = t3_sidebar_chrome::scope(app);
    let (entries, until) = gather(app, sidebar, &scope, now);
    let boring = settings.boring_sidebar_enabled;
    let open_thread = crate::navigate::open_thread_of(app);
    let folders = boring.then(|| folders(&scope, sidebar.drag.as_ref()));
    let list = list::arrange(Input {
        entries,
        working_shelf: settings.sidebar_working_shelf_enabled && !boring,
        folders,
        toggled: &sidebar.toggled_set,
        expanded: &sidebar.expanded,
        settled_shown: sidebar.settled_shown,
        open_thread,
        drag: sidebar.drag.as_ref().and_then(Dragging::shown),
    });
    (list, until)
}

/// Threads a task or another machine's copy already stands for have no row of their own.
fn is_shown(store: &Store, thread: &t3_store::Thread) -> bool {
    if thread.is_archived() || !thread.is_listed() {
        return false;
    }
    if let Some(from) = &thread.delegated_from
        && let Some(environment) = &from.environment_id
        && store
            .thread(&ThreadRef { environment: environment.clone(), thread: from.thread_id.clone() })
            .is_some()
    {
        return false;
    }
    let continued = thread.handoff.as_ref().and_then(t3_machines::continues_at);
    continued.is_none_or(|there| store.thread(&there).is_none())
}

fn is_at_work(shell: &t3_store::Shell, thread: &t3_store::Thread) -> bool {
    thread.is_working()
        && thread.pending_guest_message_count == 0
        && !shell.status(thread).needs_user()
}

fn folders(scope: &Scope, drag: Option<&Dragging>) -> Vec<FolderInput> {
    let narrowed = !scope.selected.is_empty();
    let shown = scope.groups.iter();
    let shown = shown.filter(|group| !narrowed || scope.selected.contains(&group.key));
    let mut folders: Vec<(bool, FolderInput)> = shown
        .map(|group| {
            let members = group.members.iter();
            let projects = members.map(|it| (it.environment.clone(), it.project.id.clone()));
            let folder = FolderInput {
                key: group.key.clone(),
                label: group.title.clone(),
                pinned: group.pinned,
                projects: projects.collect(),
                keep_empty: group.pinned || narrowed,
            };
            (group.archived, folder)
        })
        .collect();
    folders.sort_by_key(|(archived, folder)| (*archived, !folder.pinned));
    let mut folders: Vec<FolderInput> = folders.into_iter().map(|(_, folder)| folder).collect();
    if let Some((moved, (near, after))) = drag.and_then(Dragging::folder_move)
        && let Some(from) = folders.iter().position(|folder| folder.key == *moved)
    {
        let folder = folders.remove(from);
        let at = folders.iter().position(|folder| folder.key == *near);
        folders.insert(at.map_or(from, |at| at + usize::from(*after)), folder);
    }
    folders
}

/// A finished run can be followed by the next one at once, so a thread keeps its place among the
/// working ones this long.
const GRACE: i64 = 2_000;
/// Nothing follows a run that ended this long ago; it finished while this window was away.
const STALE: i64 = 60_000;

#[derive(Default)]
struct Returns {
    working: HashMap<ThreadRef, Option<Timestamp>>,
    /// When a thread was seen to finish, with the move it had then.
    finished: HashMap<ThreadRef, (Timestamp, Option<Timestamp>)>,
}

impl Returns {
    fn is_waiting(&self, thread: &ThreadRef, now: Timestamp) -> bool {
        self.working.get(thread).copied().flatten().is_some_and(|until| now < until)
    }

    fn next_deadline(&self, now: Timestamp) -> Option<Timestamp> {
        self.working.values().flatten().filter(|until| **until > now).min().copied()
    }

    /// A later move of the thread wins over its return.
    fn returned(&self, thread: &ThreadRef, moved: Option<Timestamp>) -> Option<Timestamp> {
        self.finished.get(thread).filter(|(_, then)| *then == moved).map(|(at, _)| *at)
    }

    fn observe(&mut self, store: &Store, environment: &EnvironmentId, now: Timestamp) {
        let Some(shell) = store.shell(environment) else {
            return;
        };
        let finished = &mut self.finished;
        self.working.retain(|id, waiting| {
            let here = (id.environment == *environment).then(|| shell.thread(&id.thread));
            let Some(thread) = here.flatten().filter(|thread| !is_at_work(shell, thread)) else {
                return true;
            };
            if let Some(until) = waiting {
                return *until > now;
            }
            let ended = thread.latest_run_completed_at.unwrap_or(now);
            finished.insert(id.clone(), (ended, thread.active_order_at));
            let status = shell.status(thread);
            *waiting = Some(now.plus(GRACE));
            !(status.needs_user()
                || status == ThreadStatus::Failed
                || thread.is_settled()
                || thread.is_pinned()
                || now.0 - ended.0 > STALE)
        });
        // Few of the threads are at work, so only those cost more than a look.
        for thread in shell.threads().filter(|thread| is_at_work(shell, thread)) {
            let id = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
            self.finished.remove(&id);
            self.working.insert(id, None);
        }
    }
}

/// Takes in a store change: rows glide when their order changed.
pub fn on_shell_changed(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let before = app.get::<Sidebar>().cache.borrow().as_ref().map(|cache| cache.list.version);
    let mut returns = std::mem::take(&mut app.get_mut::<Sidebar>().returns);
    returns.observe(app.get::<Store>(), environment, Timestamp::now());
    app.get_mut::<Sidebar>().returns = returns;
    crate::navigate::follow_open_thread(app, tx, environment);
    crate::select::forget_missing(app);
    if before.is_some_and(|before| before != list(app).version) {
        glide(tx);
    }
    arm(app);
}

/// Wakes the list for the next snooze or grace period that ends.
fn arm(app: &mut App) {
    let until = app.get::<Sidebar>().cache.borrow().as_ref().and_then(|cache| cache.until);
    let sidebar = app.get_mut::<Sidebar>();
    let Some(until) = until.filter(|until| sidebar.armed.is_none_or(|armed| *until < armed)) else {
        return;
    };
    // A long sleep can outlive a suspended machine's clock, so look again now and then.
    let wait = (until.0 - Timestamp::now().0).clamp(0, 15 * 60_000) as u64 + 20;
    let wakes = Timestamp::now().plus(wait as i64);
    sidebar.armed = Some(wakes);
    t3_ui::after(app, Duration::from_millis(wait), move |app, tx| {
        let sidebar = app.get_mut::<Sidebar>();
        if sidebar.armed == Some(wakes) {
            sidebar.armed = None;
        }
        list(app);
        glide(tx);
        arm(app);
    });
}
