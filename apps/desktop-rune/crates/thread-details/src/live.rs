//! Keeps what the card shows up to date, and only that: a stream or a poll runs while the card is
//! open and the part that needs it shows.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use t3_core::{App, RpcError, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{now_ms, server};
use t3_store::{Id, Store};
use t3_ui::after;

use crate::feed::{
    Checks, Folder, Host, IssueDetail, LocalServer, PullDetail, TaskFolder, Vcs, read, read_list,
};
use crate::state::{self, Details, state};
use crate::{checks, issues, items, lineage, pulls, repositories, workspace};

const MINUTE: i64 = 60_000;

/// Something the server is asked to send or is asked for again and again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Topic {
    Servers,
    Tasks,
    Host,
    Vcs {
        cwd: String,
        remote: bool,
    },
    TaskFolder(String),
    Folders(Id),
    Pull(PullRef),
    Checks(PullRef),
    Issue(IssueRef),
    /// Names of related threads the sidebar leaves out, such as idle subagents.
    Titles(Vec<Id>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PullRef {
    pub project: Id,
    pub host: String,
    pub repository: String,
    pub number: u64,
}

impl PullRef {
    pub fn payload(&self) -> Value {
        json!({
            "projectId": self.project, "host": self.host,
            "repository": self.repository, "number": self.number,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct IssueRef {
    pub project: Id,
    pub tracker: Id,
    pub host: String,
    pub scope: String,
    pub key: String,
}

enum Follow {
    /// Empty once the server ended it. It is not asked again until the connection is new.
    Stream { _subscription: Option<Subscription> },
    /// `None` while an answer is on its way.
    Poll { due: Option<i64> },
}

#[derive(Default)]
pub(crate) struct Live {
    thread: Option<ThreadRef>,
    /// Tells answers for this thread and connection from late ones for the last.
    generation: u64,
    topics: HashMap<Topic, Follow>,
    /// When the pending wake-up comes, and which one it is.
    wake: Option<(i64, u64)>,
    wakes: u64,
    pub servers: Vec<LocalServer>,
    pub tasks_error: Option<String>,
    pub host: Option<Host>,
    pub vcs: HashMap<String, Vcs>,
    pub task_folder: Option<TaskFolder>,
    pub folders: Option<Vec<Folder>>,
    pub pulls: HashMap<PullRef, PullDetail>,
    pub issues: HashMap<IssueRef, IssueDetail>,
    pub titles: HashMap<String, String>,
}

impl Topic {
    fn request(&self) -> (&'static str, Value) {
        match self {
            Topic::Servers => ("subscribeDiscoveredLocalServers", json!({})),
            Topic::Tasks => ("scheduledTasks.subscribe", json!({})),
            Topic::Host => ("server.getHostResources", json!({})),
            Topic::Vcs { cwd, remote } => (
                "subscribeVcsStatus",
                json!({ "cwd": cwd, "includeRemote": remote, "omitWorkingTreeFiles": true }),
            ),
            Topic::TaskFolder(path) => ("workspace.taskFolder", json!({ "worktreePath": path })),
            Topic::Folders(project) => ("workspace.listFolders", json!({ "projectId": project })),
            Topic::Pull(pull) => {
                let mut payload = pull.payload();
                payload["allowStale"] = false.into();
                ("pullRequests.detail", payload)
            }
            Topic::Checks(pull) => ("pullRequests.checks", pull.payload()),
            Topic::Titles(threads) => {
                ("orchestration.getThreadTitles", json!({ "threadIds": threads }))
            }
            Topic::Issue(issue) => (
                "issues.detail",
                json!({
                    "projectId": issue.project, "tracker": issue.tracker, "host": issue.host,
                    "scope": issue.scope, "key": issue.key,
                }),
            ),
        }
    }

    fn is_stream(&self) -> bool {
        matches!(self, Topic::Servers | Topic::Tasks | Topic::Vcs { .. })
    }

    /// How long an answer holds. The folders of a thread do not change behind its back.
    fn holds_for(&self, live: &Live) -> Option<i64> {
        match self {
            Topic::Host => Some(15_000),
            Topic::Pull(_) | Topic::Issue(_) => Some(10 * MINUTE),
            Topic::Checks(pull) => {
                let known = live.pulls.get(pull).map_or(&[][..], |detail| &detail.checks);
                Some(if checks::is_settled(known) { MINUTE } else { 45_000 })
            }
            _ => None,
        }
    }
}

/// Points the card's streams at `thread`, dropping what the last one had.
pub(crate) fn follow(app: &mut App, thread: &ThreadRef) {
    if state(app).live.thread.as_ref() != Some(thread) {
        restart(app, Some(thread.clone()));
    }
    sync(app);
}

pub(crate) fn followed(app: &App) -> Option<&ThreadRef> {
    state(app).live.thread.as_ref()
}

pub(crate) fn stop(app: &mut App) {
    restart(app, None);
}

fn restart(app: &mut App, thread: Option<ThreadRef>) {
    let live = &mut app.get_mut::<Details>().live;
    let (generation, wakes) = (live.generation + 1, live.wakes);
    *live = Live { thread, generation, wakes, ..Live::default() };
}

/// The connection is new, so every stream starts over. What it said last stays until it answers.
pub(crate) fn reconnect(app: &mut App) {
    let live = &mut app.get_mut::<Details>().live;
    live.generation += 1;
    live.topics.clear();
    sync(app);
}

/// Asks again right away, after something here changed it.
pub(crate) fn refresh(app: &mut App, topic: &Topic) {
    if let Some(Follow::Poll { due }) = app.get_mut::<Details>().live.topics.get_mut(topic) {
        *due = Some(0);
    }
    sync(app);
}

/// Starts what the card now needs and stops the rest. Cheap enough to call after any change.
pub(crate) fn sync(app: &mut App) {
    let Some(thread) = state(app).live.thread.clone() else { return };
    let is_open = state::is_open(app, &thread);
    let wanted = if is_open { wanted(app, &thread) } else { Vec::new() };
    let live = &mut app.get_mut::<Details>().live;
    live.topics.retain(|topic, _| wanted.contains(topic));
    let now = now_ms();
    for topic in wanted {
        let is_due = match app.get::<Details>().live.topics.get(&topic) {
            None => true,
            Some(Follow::Stream { .. }) => false,
            Some(Follow::Poll { due }) => due.is_some_and(|due| due <= now),
        };
        if is_due {
            start(app, &thread, topic);
        }
    }
    let ticks = is_open.then(|| lineage::next_tick(app, &thread, now)).flatten();
    wake_for(app, now, ticks);
}

fn wanted(app: &App, thread: &ThreadRef) -> Vec<Topic> {
    let mut wanted = Vec::new();
    let shows = |id| items::shows(app, id);
    let Some(record) = app.get::<Store>().thread(thread) else { return wanted };
    if shows("servers") {
        wanted.push(Topic::Servers);
    }
    if shows("automations") {
        wanted.push(Topic::Tasks);
    }
    let unnamed = lineage::unnamed(app, thread);
    if !unnamed.is_empty() && (shows("lineage") || shows("sideChats")) {
        wanted.push(Topic::Titles(unnamed));
    }
    if shows("machineLoad") {
        wanted.push(Topic::Host);
    }
    if (shows("branch") || shows("changes") || shows("repositories"))
        && let Some(cwd) = workspace::folder(app, thread)
    {
        wanted.push(Topic::Vcs { cwd, remote: true });
    }
    if shows("repositories") {
        if let Some(path) = &record.worktree_path {
            wanted.push(Topic::TaskFolder(path.clone()));
        }
        if repositories::can_reach_more(app, thread) {
            wanted.push(Topic::Folders(record.project_id.clone()));
        }
        let listed = repositories::listed(app, thread).into_iter();
        let shown = listed.take(repositories::shown_count(app, thread));
        wanted.extend(shown.map(|it| Topic::Vcs { cwd: it.cwd, remote: false }));
    }
    if shows("branch") {
        let reads_checks = server::capability(app, &thread.environment, "pullRequestChecks");
        for pull in pulls::on_screen(app, thread) {
            let detail = state(app).live.pulls.get(&pull);
            let has_moving_checks = detail
                .is_some_and(|it| it.state == "open" && !it.is_draft && !it.checks.is_empty());
            if reads_checks && has_moving_checks {
                wanted.push(Topic::Checks(pull.clone()));
            }
            wanted.push(Topic::Pull(pull));
        }
        if server::capability(app, &thread.environment, "issues") {
            wanted.extend(issues::on_screen(app, thread).into_iter().map(Topic::Issue));
        }
    }
    wanted
}

fn start(app: &mut App, thread: &ThreadRef, topic: Topic) {
    let (method, payload) = topic.request();
    let generation = state(app).live.generation;
    let is_current = move |app: &App, topic: &Topic| {
        let live = &state(app).live;
        live.generation == generation && live.topics.contains_key(topic)
    };
    let key = topic.clone();
    let follow = if topic.is_stream() {
        let subscription =
            app.subscribe(&thread.environment, method, payload, move |app, tx, event| {
                if !is_current(app, &topic) {
                    return;
                }
                match event {
                    StreamEvent::Values(values) => {
                        values.iter().for_each(|value| receive(app, &topic, Ok(value)));
                    }
                    StreamEvent::End(Err(error)) => receive(app, &topic, Err(error)),
                    StreamEvent::End(Ok(())) => {}
                }
                tx.animated();
                sync(app);
            });
        Follow::Stream { _subscription: subscription }
    } else {
        app.call(&thread.environment, method, payload, move |app, tx, answer| {
            if !is_current(app, &topic) {
                return;
            }
            receive(app, &topic, answer.as_ref().map_err(Clone::clone));
            let live = &mut app.get_mut::<Details>().live;
            let due = topic.holds_for(live).map_or(i64::MAX, |wait| now_ms() + wait);
            live.topics.insert(topic, Follow::Poll { due: Some(due) });
            tx.animated();
            sync(app);
        });
        Follow::Poll { due: None }
    };
    app.get_mut::<Details>().live.topics.insert(key, follow);
}

/// A failed read leaves what was known; the next one may work.
fn receive(app: &mut App, topic: &Topic, answer: Result<&Value, RpcError>) {
    let live = &mut app.get_mut::<Details>().live;
    let value = match answer {
        Ok(value) => value,
        Err(error) => {
            if *topic == Topic::Tasks {
                live.tasks_error = Some(error.to_string());
            }
            return;
        }
    };
    match topic {
        Topic::Servers => live.servers = read_list(value, "servers"),
        Topic::Tasks => {
            live.tasks_error = None;
            if let Some(thread) = live.thread.clone()
                && app.try_get::<t3_workflows::Automations>().is_some()
            {
                t3_workflows::show(app, &thread.environment, value.clone());
            }
        }
        Topic::Host => live.host = read(value),
        Topic::Vcs { cwd, .. } => live.vcs.entry(cwd.clone()).or_default().apply(value),
        Topic::TaskFolder(_) => live.task_folder = value.get("taskFolder").and_then(read),
        Topic::Folders(_) => live.folders = Some(read_list(value, "folders")),
        Topic::Titles(_) => {
            live.titles.extend(read::<HashMap<String, String>>(value).unwrap_or_default());
        }
        Topic::Pull(pull) => {
            if let Some(detail) = read(value) {
                live.pulls.insert(pull.clone(), detail);
            }
        }
        Topic::Checks(pull) => {
            if let (Some(detail), Some(checks)) = (live.pulls.get_mut(pull), read::<Checks>(value))
            {
                detail.checks = checks.checks;
                detail.state = checks.state;
            }
        }
        Topic::Issue(issue) => {
            if let Some(detail) = read(value) {
                live.issues.insert(issue.clone(), detail);
            }
        }
    }
}

/// Wakes for the next poll or the next change of a running time, whichever comes first.
fn wake_for(app: &mut App, now: i64, tick: Option<i64>) {
    let live = &mut app.get_mut::<Details>().live;
    let polls = live.topics.values().filter_map(|follow| match follow {
        Follow::Poll { due } => due.filter(|due| *due != i64::MAX),
        Follow::Stream { .. } => None,
    });
    let Some(at) = polls.chain(tick).min() else { return };
    // Timers cannot be cancelled, and this runs with every streamed word.
    if live.wake.is_some_and(|(pending, _)| pending <= at) {
        return;
    }
    live.wakes += 1;
    let turn = live.wakes;
    live.wake = Some((at, turn));
    after(app, Duration::from_millis((at - now).max(1) as u64), move |app, _| {
        let live = &mut app.get_mut::<Details>().live;
        if live.wake.is_some_and(|(_, pending)| pending == turn) {
            live.wake = None;
            sync(app);
        }
    });
}
