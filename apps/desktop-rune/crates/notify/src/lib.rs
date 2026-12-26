//! Tells the user when a thread finishes, fails or needs them, by sound, toast, system
//! notification and badge. Follows `ThreadNotificationCoordinator.tsx`. A bot speaks under its own
//! name, by the rules in `t3_bots::notices`.

mod answer;
mod gate;
mod present;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::Tx;
use t3_bots::notices::{self, BotNews, ChatOpened, Need, News};
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_desktop::{Quitting, WindowFocused};
use t3_prefs::client::{self, ClientSettings, ClientSettingsChanged, NotificationMode};
use t3_store::{
    ChildRequest, DetailChanged, Shell, ShellChanged, Status, Store, TaskKind, Thread,
    ThreadStatus, Timestamp,
};

use gate::{GRACE, Gate, Kind, Seen, Silence, Verdict};

pub use present::configure;

struct State {
    thread: Arc<Thread>,
    child: Option<ChildRequest>,
    status: ThreadStatus,
    seen: Seen,
}

#[derive(Default)]
struct Watched {
    threads: HashMap<Arc<str>, State>,
    /// The next look compares every thread again, since a gap may have hidden changes.
    reconnecting: bool,
    gate: Gate,
}

/// Who the news is from.
enum From {
    Thread { status: ThreadStatus, title: String },
    Bot(Box<News>),
}

struct Notice {
    /// Where it leads.
    thread: ThreadRef,
    kind: Kind,
    visited: Option<Timestamp>,
    request: Option<Arc<str>>,
    from: From,
}

struct Pending {
    id: String,
    visited: Option<Timestamp>,
    /// The request a bot told of.
    request: Option<Arc<str>>,
}

#[derive(Default)]
struct Notices {
    environments: HashMap<EnvironmentId, Watched>,
    /// System notifications still showing.
    pending: HashMap<ThreadRef, Pending>,
    badged: HashSet<ThreadRef>,
    /// The thread the toast on screen is about.
    toast: Option<ThreadRef>,
    posted: u64,
    /// System notifications that wait to learn what their thread asks.
    waiting: Vec<answer::Waiting>,
    tickets: u64,
}

pub fn register(app: &mut App) {
    app.insert(Notices::default());
    app.on::<WindowFocused>(|app, _, _| present::window_focused(app));
    app.on::<Quitting>(|app, _, _| present::forget_all(app));
    app.on::<ShellChanged>(|app, tx, ShellChanged(environment)| look(app, tx, environment));
    app.on::<Connected>(|app, tx, Connected(environment)| look(app, tx, environment));
    app.on::<Disconnected>(|app, _, Disconnected(environment)| pause(app, environment));
    app.on::<DetailChanged>(|app, _, DetailChanged(thread)| answer::known(app, thread));
    app.on::<Navigate>(|app, tx, _| {
        if let Route::Thread(thread) = app.route.clone() {
            present::opened(app, tx, &thread);
        }
    });
    app.on::<ChatOpened>(|app, tx, ChatOpened(chat)| present::opened(app, tx, chat));
    app.on::<BotNews>(|app, tx, BotNews(news)| tell_of_bot(app, tx, news));
    app.on::<ClientSettingsChanged>(|app, tx, change| {
        let (before, now) = (&change.before, client::settings(app));
        let (was_on, is_on) = (is_on(before), is_on(now));
        if before.notification_mode != now.notification_mode {
            present::forget_all(app);
        }
        if !is_on {
            present::close_toast(app, tx);
            notices::close_all(app, tx);
            app.get_mut::<Notices>().environments.clear();
        } else if !was_on {
            let known: Vec<_> = app.get::<Store>().shells().map(|(id, _)| id.clone()).collect();
            known.iter().for_each(|environment| look(app, tx, environment));
        }
    });
}

fn is_on(settings: &ClientSettings) -> bool {
    settings.notification_mode != NotificationMode::Off || settings.in_app_notifications_enabled
}

fn pause(app: &mut App, environment: &EnvironmentId) {
    if let Some(watched) = app.get_mut::<Notices>().environments.get_mut(environment) {
        watched.reconnecting = true;
        watched.gate.pause();
    }
}

/// Compares an environment's threads with how they last looked.
fn look(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    if !is_on(client::settings(app)) {
        return;
    }
    let Some(shell) = app.get::<Store>().shell(environment) else { return };
    if !shell.is_loaded() || shell.is_stale() {
        return pause(app, environment);
    }
    let mut watched = app.get_mut::<Notices>().environments.remove(environment).unwrap_or_default();
    let now = Timestamp::now();
    let shell = app.get::<Store>().shell(environment).expect("the shell was here above");
    let all = std::mem::take(&mut watched.reconnecting);
    let mut next = HashMap::with_capacity(watched.threads.len());
    let mut news = Vec::new();
    let mut visited = Vec::new();
    for thread in shell.threads() {
        if !thread.lineage.side_chat && !thread.is_listed() {
            continue;
        }
        let prior = watched.threads.remove(&thread.id);
        // A side chat first seen at rest has nothing to tell until its next run.
        if thread.lineage.side_chat && prior.is_none() && is_at_rest(thread) {
            continue;
        }
        let child = shell.child_request(&thread.id);
        let same = |prior: &State| Arc::ptr_eq(&prior.thread, thread) && prior.child == child;
        let prior = match prior {
            Some(prior) if !all && same(&prior) => {
                next.insert(thread.id.clone(), prior);
                continue;
            }
            prior => prior,
        };
        let at = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
        let run = thread.latest_run_id.as_deref();
        // A bot's run that nobody asked for is told by its bot.
        let alone = notices::runs_alone(app, &at, run);
        let state = observe(shell, thread, child, alone);
        let completed_at = state.seen.completed_at;
        let mut silence = silence(shell, thread, completed_at, now);
        silence.quiet |= notices::keeps_quiet(app, &at, run, completed_at);
        let before = prior.as_ref().map(|prior| &prior.seen);
        match watched.gate.observe(&thread.id, before, &state.seen, silence) {
            Verdict::Nothing => {}
            verdict => news.push((thread.id.clone(), verdict)),
        }
        visited.push((thread.id.clone(), thread.last_visited_at));
        next.insert(thread.id.clone(), state);
    }
    watched.gate.retain(|key| next.contains_key(key));
    watched.threads = next;
    app.get_mut::<Notices>().environments.insert(environment.clone(), watched);

    for (thread, visited) in visited {
        let thread = ThreadRef { environment: environment.clone(), thread };
        present::visited(app, &thread, visited);
    }
    for (thread, verdict) in news {
        let thread = ThreadRef { environment: environment.clone(), thread };
        match verdict {
            Verdict::Notify(kind) => tell(app, tx, &thread, kind),
            Verdict::Wait(ticket) => wait(app, thread, ticket),
            Verdict::Nothing => {}
        }
    }
}

fn wait(app: &App, thread: ThreadRef, ticket: u64) {
    let Some(handle) = app.handle.clone() else { return };
    // Without a thread to wait on, a progress wake goes untold rather than told too early.
    let _ = rune::task::spawn_after("notification-grace", GRACE, move || {
        handle.update_if(move |app: &mut App, tx: &mut Tx| {
            let notices = app.get_mut::<Notices>();
            let due = notices
                .environments
                .get_mut(&thread.environment)
                .is_some_and(|watched| watched.gate.released(&thread.thread, ticket));
            if due {
                tell(app, tx, &thread, Kind::Completion);
            }
            due
        });
    });
}

fn tell(app: &mut App, tx: &mut Tx, thread: &ThreadRef, kind: Kind) {
    let watched = app.get::<Notices>().environments.get(&thread.environment);
    let Some(state) = watched.and_then(|watched| watched.threads.get(&thread.thread)) else {
        return;
    };
    let (status, title) = (state.status, state.thread.title.clone());
    let visited = state.thread.last_visited_at;
    // One of a subagent is answered in its own thread.
    let request = state.thread.pending_runtime_request.as_ref().map(|request| request.id.clone());
    let need = match (kind, status) {
        (Kind::Completion, _) => Some(None),
        (_, ThreadStatus::Approval) => Some(Some(Need::Approval)),
        (_, ThreadStatus::Input) => Some(Some(Need::Question)),
        _ => None,
    };
    if let Some(news) = need.and_then(|need| notices::in_chat(app, thread, need)) {
        let thread = thread.clone();
        let from = From::Bot(Box::new(news));
        return present::present(app, tx, Notice { thread, kind, visited, request, from });
    }
    // The bot that watches this session has asked it already.
    if request.as_ref().is_some_and(|request| present::is_told(app, thread, request)) {
        return;
    }
    let (thread, from) = (thread.clone(), From::Thread { status, title });
    present::present(app, tx, Notice { thread, kind, visited, request, from });
}

/// Something happened while a bot worked on its own.
fn tell_of_bot(app: &mut App, tx: &mut Tx, news: &News) {
    if !is_on(client::settings(app)) {
        return;
    }
    let threads = |thread: &ThreadRef| {
        app.get::<Notices>().environments.get(&thread.environment)?.threads.get(&thread.thread)
    };
    // Its own thread is not listed yet, or no longer.
    let Some(chat) = threads(&news.chat).filter(|chat| !chat.thread.is_archived()) else { return };
    let shell = app.get::<Store>().shell(&news.chat.environment);
    let asleep = shell.is_some_and(|shell| {
        silence(shell, &chat.thread, chat.seen.completed_at, Timestamp::now()).snoozed
    });
    if asleep && news.need.is_none() {
        return;
    }
    // Under the session that waits, it takes the place of the session's own notification.
    let thread = news.opens(app);
    let visited = threads(&thread).unwrap_or(chat).thread.last_visited_at;
    let kind = if news.need.is_some() { Kind::Input } else { Kind::Completion };
    let request = news.request.clone();
    let from = From::Bot(Box::new(news.clone()));
    present::present(app, tx, Notice { thread, kind, visited, request, from });
}

/// No run works or waits, and no background work holds the last one open.
fn is_at_rest(thread: &Thread) -> bool {
    !thread.status.is_active() && thread.pending_background_tasks.is_empty()
}

/// `alone` is for a run of a bot that started without the user.
fn observe(shell: &Shell, thread: &Arc<Thread>, child: Option<ChildRequest>, alone: bool) -> State {
    let mut status = shell.status(thread);
    // The row calms down once a failure was opened. Here that would make it new again.
    if status == ThreadStatus::Ready && thread.status == Status::Failed {
        status = ThreadStatus::Failed;
    }
    let needs_user = status == ThreadStatus::Failed && !alone
        || status == ThreadStatus::Limited
        // A side chat's requests are told through its parent.
        || (!thread.lineage.side_chat && status.needs_user());
    let request = needs_user.then(|| request_id(shell, thread, child)).flatten();
    let attention = needs_user.then(|| match (&request, &thread.latest_run_id) {
        (Some(request), _) => format!("{status:?}:{request}"),
        (None, Some(run)) => format!("{run}:{status:?}"),
        (None, None) => format!(":{status:?}"),
    });
    let background_wake = thread.latest_run_background_wake == Some(true);
    // A monitor wakes the agent once per line. A pull request watch wakes it only for news.
    let monitored = background_wake
        && thread.pending_background_tasks.iter().any(|task| {
            task.kind == TaskKind::Monitor && !task.task_id.starts_with("pull-request-watch:")
        });
    let settled = status == ThreadStatus::Ready && thread.status == Status::Completed && !monitored;
    let seen = Seen {
        attention,
        has_request: request.is_some(),
        completed_at: thread.result_at().filter(|_| settled),
        background_wake,
    };
    State { thread: thread.clone(), child, status, seen }
}

/// The thread's own request, else the one a thread below it raised.
fn request_id(shell: &Shell, thread: &Thread, child: Option<ChildRequest>) -> Option<Arc<str>> {
    if let Some(request) = &thread.pending_runtime_request {
        return Some(request.id.clone());
    }
    child?;
    let below = |one: &&Arc<Thread>| {
        let mut parent = one.lineage.parent_thread_id.as_ref();
        // Lineage is server data: a loop in it must not hang the window.
        for _ in 0..16 {
            match parent {
                Some(id) if *id == thread.id => return true,
                Some(id) => {
                    parent = shell.thread(id).and_then(|up| up.lineage.parent_thread_id.as_ref());
                }
                None => return false,
            }
        }
        false
    };
    let asking = shell.threads().filter(|one| one.pending_runtime_request.is_some());
    asking.filter(below).find_map(|one| Some(one.pending_runtime_request.as_ref()?.id.clone()))
}

fn silence(
    shell: &Shell,
    thread: &Thread,
    completed_at: Option<Timestamp>,
    now: Timestamp,
) -> Silence {
    // A completion that landed during a snooze stays silent when it is seen after the wake.
    let landed_asleep = completed_at.is_some_and(|at| {
        thread.snoozed_at.is_none_or(|from| at >= from) && shell.is_snoozed(thread, at)
    });
    Silence {
        archived: thread.is_archived(),
        quiet: thread.latest_run_stop_requested == Some(true)
            || (thread.latest_run_quiet == Some(true) && !thread.is_unread()),
        snoozed: shell.is_snoozed(thread, now) || landed_asleep,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_checks_surface_a_missed_report_once() {
        let shell = Shell::default();
        let mut gate = Gate::default();
        let mut row = Thread {
            id: "thread".into(),
            status: Status::Completed,
            latest_run_id: Some("check".into()),
            latest_run_quiet: Some(true),
            last_visited_at: Some(Timestamp(10)),
            last_result_at: Some(Timestamp(20)),
            latest_run_completed_at: Some(Timestamp(30)),
            ..Thread::default()
        };
        let mut check = |row: &Thread| {
            let state = observe(&shell, &Arc::new(row.clone()), None, false);
            let muted = silence(&shell, row, state.seen.completed_at, Timestamp(60));
            gate.observe(&row.id, Some(&Seen::default()), &state.seen, muted)
        };
        assert_eq!(check(&row), Verdict::Notify(Kind::Completion));
        row.latest_run_completed_at = Some(Timestamp(40));
        assert_eq!(check(&row), Verdict::Nothing);
        row.last_result_at = Some(Timestamp(45));
        row.last_visited_at = Some(Timestamp(50));
        assert_eq!(check(&row), Verdict::Nothing);
    }
}
