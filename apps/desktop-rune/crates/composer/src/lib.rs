//! The composer: writing a message, sending it, stopping the agent, and starting threads.
//!
//! It keeps a draft per thread. Neighbours reach it with [`text`], [`set_text`], [`insert`],
//! [`focus`] and [`new_thread`], or without depending on it through `intent::InsertText` and
//! `intent::AddContext`.

mod balance;
mod clones;
mod commands;
mod dictation;
mod draft;
mod history;
mod home;
mod input;
mod limits;
mod markdown;
mod queued;
mod saved;
mod secrets;
mod send;
mod stop;
mod suggestion;
mod tokens;
mod typing;
mod unsent;
mod view;
mod welcome;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

use rune::{Live, TextEdit, Tx};
use t3_core::{App, EnvironmentId, Route, Slot, ThreadRef, intent};
use t3_prefs::client;

use draft::Draft;
pub use saved::save_all as save_drafts;
pub use unsent::{Unsent, discard_unsent, unsent};
pub use view::{drop_target, embedded};

#[derive(Default)]
pub(crate) struct Composer {
    pub drafts: HashMap<ThreadRef, Draft>,
    /// The drafts of threads whose queued message is being edited.
    pub aside: HashMap<ThreadRef, queued::Aside>,
    /// New threads being written, one per project and group. The home page shows the first.
    pub homes: Vec<home::Home>,
    pub preparing: HashSet<input::Worktree>,
    pub stops: HashMap<ThreadRef, stop::Stop>,
    /// Sends that wait for their attachments.
    pub held: HashMap<ThreadRef, send::How>,
    /// New threads whose least busy machine is being looked for.
    pub checks: HashMap<ThreadRef, balance::Check>,
    /// Sends that wait for that machine.
    pub finding: HashMap<ThreadRef, t3_store::Id>,
    /// Threads being resumed.
    pub resuming: HashSet<ThreadRef>,
    pub dictation: dictation::Dictation,
    pub suggestion: suggestion::Suggestion,
    /// The thread that shows its usage limits.
    pub limits: Option<ThreadRef>,
    /// The used up allowance whose fallback notice was closed.
    pub quiet_fallback: Option<(String, Option<i64>)>,
    /// Only the composer that requested a plain paste may bypass key detection.
    pub paste_as_text: Option<ThreadRef>,
    pub rich: bool,
    /// Shown for the moment before a thread's draft exists.
    pub blank: TextEdit,
}

#[derive(Default)]
struct EditorMotion {
    /// How tall each thread's text is, moving while it gets or loses a line.
    pub rooms: RefCell<HashMap<ThreadRef, Live<f32>>>,
    pub places: RefCell<HashMap<ThreadRef, EditorPlace>>,
}

/// Where the editor stands in the box, which a question takes over until it is answered.
pub(crate) struct EditorPlace {
    /// Moves only while the editor comes back.
    pub height: Live<f32>,
    /// How tall the editor was when the question took over.
    pub left: f32,
    pub away: bool,
    pub back: Option<Instant>,
}

impl Composer {
    pub fn draft_mut(&mut self, thread: &ThreadRef) -> &mut Draft {
        let rich = self.rich;
        self.drafts.entry(thread.clone()).or_insert_with(|| Draft::new("", Vec::new(), rich))
    }
}

fn keeps_machine(app: &App, thread: &ThreadRef) -> bool {
    t3_attachments::count(app, thread) > 0 || secrets::has_any(app, thread)
}

pub fn register(app: &mut App) {
    let composer = Composer {
        drafts: saved::load(app).into_iter().collect(),
        homes: home::load(app),
        rich: client::settings(app).composer_rich_text_enabled,
        ..Composer::default()
    };
    app.insert(composer);
    app.insert_per_window::<EditorMotion>();
    app.fill(Slot::Composer, view::composer);
    t3_branch::keep_machine_while(app, keeps_machine);
    clones::register(app);
    commands::register(app);
    dictation::register(app);
    home::register(app);
    input::register(app);
    stop::register(app);
    suggestion::register(app);
    app.on::<intent::InsertText>(|app, tx, it| {
        insert(app, tx, &it.thread, &it.text);
        focus(app, tx, &it.thread);
    });
    app.on::<intent::AddContext>(|app, tx, it| {
        input::add_context(app, tx, &it.thread, &it.label, &it.body);
        focus(app, tx, &it.thread);
    });
    app.on::<intent::Navigate>(|app, tx, it| {
        saved::save_all(app);
        if matches!(it.0, Route::Home | Route::Thread(_)) {
            home::ensure(app, tx);
            if let Some(thread) = current(app) {
                focus(app, tx, &thread);
            }
        }
    });
    app.on::<client::ClientSettingsChanged>(|app, _, _| {
        let rich = client::settings(app).composer_rich_text_enabled;
        let composer = app.get_mut::<Composer>();
        if std::mem::replace(&mut composer.rich, rich) != rich {
            let aside = composer.aside.values_mut().map(|aside| &mut aside.draft);
            for draft in composer.drafts.values_mut().chain(aside) {
                let keys = std::mem::take(&mut draft.keys);
                *draft = Draft::new(&draft.prompt(), std::mem::take(&mut draft.contexts), rich);
                draft.keys = keys;
            }
        }
    });
}

/// The thread whose composer is on screen: the open one, or on the home page the new one.
pub fn current(app: &App) -> Option<ThreadRef> {
    match &app.route {
        Route::Thread(thread) => Some(thread.clone()),
        Route::Home => home::current(app).map(home::Home::thread_ref),
        _ => None,
    }
}

/// What is written in a thread's composer, as the prompt it would send.
pub fn text(app: &App, thread: &ThreadRef) -> String {
    app.get::<Composer>().drafts.get(thread).map(Draft::prompt).unwrap_or_default()
}

pub fn is_empty(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Composer>().drafts.get(thread).is_none_or(Draft::is_empty)
}

/// Replaces what is written. Undo brings it back.
pub fn set_text(app: &mut App, tx: &mut Tx, thread: &ThreadRef, text: &str) {
    let all = 0..app.get_mut::<Composer>().draft_mut(thread).edit.text.len();
    input::replace(app, tx, thread, all, text);
}

/// Types into a composer at the cursor.
pub fn insert(app: &mut App, tx: &mut Tx, thread: &ThreadRef, text: &str) {
    let (start, end) = app.get_mut::<Composer>().draft_mut(thread).edit.range();
    input::replace(app, tx, thread, start..end, text);
}

pub fn focus(app: &App, tx: &mut Tx, thread: &ThreadRef) {
    if !read_only(app, thread) && !t3_requests::waiting(app, thread) {
        tx.focus_when_shown(view::field_key(thread), false);
    }
}

/// Opens the new thread page for a project, with whatever was written there before. Returns the
/// thread its first message will make.
pub fn new_thread(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &t3_store::Id,
) -> ThreadRef {
    new_thread_in_group(app, tx, environment, project, None)
}

pub fn new_thread_in_group(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &t3_store::Id,
    group: Option<&t3_store::ThreadGroup>,
) -> ThreadRef {
    let thread = home::start(app, tx, environment, project, group, false);
    show_draft(app, tx, &thread);
    thread
}

pub fn resume_draft(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let homes = &mut app.get_mut::<Composer>().homes;
    let Some(at) = homes.iter().position(|home| home.thread_ref() == *thread) else { return };
    let home = homes.remove(at);
    home::open(app, tx, home);
    show_draft(app, tx, thread);
}

fn show_draft(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if app.route == Route::Home {
        focus(app, tx, thread);
        tx.animated();
    } else {
        app.emit(tx, intent::Navigate(Route::Home));
    }
}

/// [`new_thread`] in another thread's project, to work on that thread's branch.
pub fn new_thread_on_branch(app: &mut App, tx: &mut Tx, other: &ThreadRef) {
    let Some(found) = app.get::<t3_store::Store>().thread(other).cloned() else { return };
    let thread = home::start(app, tx, &other.environment, &found.project_id, None, true);
    t3_branch::start_beside(app, tx, &thread, &found);
    show_draft(app, tx, &thread);
}

fn provider_agent<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a t3_store::Thread> {
    let store = app.get::<t3_store::Store>();
    store
        .thread(thread)
        .map(|t| &**t)
        .or_else(|| store.detail(thread).map(|d| &d.thread))
        .filter(|it| it.is_provider_subagent())
}

fn read_only(app: &App, thread: &ThreadRef) -> bool {
    provider_agent(app, thread).is_some()
}

fn focused(app: &App, tx: &Tx) -> Option<ThreadRef> {
    let thread = match t3_core::ChatPane::focused(tx) {
        t3_core::ChatPane::Side => t3_core::ChatPane::Side.thread(app).cloned(),
        t3_core::ChatPane::Main => current(app),
    }?;
    (!read_only(app, &thread)).then_some(thread)
}

pub fn add_thread(app: &mut App, tx: &mut Tx, parent: &ThreadRef, child: &ThreadRef) {
    let Some(it) = app.get::<t3_store::Store>().thread(child) else { return };
    if it.latest_user_message_at.is_none() || read_only(app, parent) {
        return;
    }
    let (link, t3_composer_menus::Pill::Context { record }) =
        t3_composer_menus::thread_link(&child.environment, it)
    else {
        return;
    };
    let draft = app.get_mut::<Composer>().draft_mut(parent);
    let at = draft.edit.text.len();
    let gap = if at == 0 || draft.edit.text.ends_with(char::is_whitespace) { "" } else { " " };
    draft.add_context(record);
    input::replace(app, tx, parent, at..at, &format!("{gap}{link}"));
    focus(app, tx, parent);
}
