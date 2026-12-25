//! Search across threads: by title, branch, pull request, project and environment here, and by
//! what was said in them on every connected server.
//!
//! There is nothing to start or stop. Ask for the results while drawing, and the window redraws
//! as more arrive:
//!
//! ```ignore
//! let results = search::results(app, search_query(app), |env, project| scope.contains(env, project));
//! search::list(app, &results, highlighted_result(app), icon_of)
//! // Enter, or a press on a row: opens the thread, with find on the message that matched.
//! search::open(app, tx, &thread);
//! ```

mod order;
mod rank;
mod snippet;
mod view;
mod words;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::Navigate;
use t3_core::{App, EnvironmentId, Route, RpcError, ThreadRef};
use t3_prefs::server;
use t3_store::{Id, Store, Thread, Timestamp};
use t3_ui::after;

pub use rank::Hit;
pub use view::list;

use order::Order;
use rank::{Names, Typed, pull, rank};
use snippet::Tokens;
use words::fold;

use crate::bar::MAX_QUERY;
use crate::find::open_on;

/// Message matches listed at once.
const LIMIT: usize = 50;
/// How long answers from slower servers may still reorder the list.
const SETTLE: Duration = Duration::from_millis(250);

/// A thread that matched.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub thread: ThreadRef,
    /// Bytes of the title that matched.
    pub title: Vec<Range<usize>>,
    /// A linked pull request whose number matched.
    pub pull_request: Option<u64>,
    /// The message that matched, when the thread's own names did not.
    pub message: Option<Message>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub by_user: bool,
    pub snippet: String,
    /// Bytes of the snippet that matched.
    pub marks: Vec<Range<usize>>,
    /// Absent from servers that cannot open a thread at a match.
    pub id: Option<Id>,
    quality: Option<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Progress {
    #[default]
    Done,
    /// Servers are still searching messages.
    Searching,
    /// No server could search messages.
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Results {
    /// Best first.
    pub threads: Vec<Found>,
    pub progress: Progress,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Match {
    #[serde(skip, default = "nowhere")]
    environment: EnvironmentId,
    thread_id: Id,
    source: String,
    snippet: String,
    message_created_at: Option<Timestamp>,
    quality: Option<f64>,
    hits: Option<f64>,
    message_id: Option<Id>,
}

fn nowhere() -> EnvironmentId {
    "".into()
}

impl Match {
    fn thread(&self) -> ThreadRef {
        ThreadRef { environment: self.environment.clone(), thread: self.thread_id.clone() }
    }

    /// Whether whole words matched, rather than parts of them.
    fn is_strong(&self) -> bool {
        self.quality.is_none_or(|quality| quality >= 0.8)
    }

    fn key(&self, thread: &Thread, now: Timestamp) -> (u8, f64, f64, i64) {
        let quality = self.quality.unwrap_or(1.0);
        let tier = if quality >= 1.25 { 2 } else { u8::from(quality >= 0.8) };
        let often = 1.0 + (1.0 + self.hits.unwrap_or(1.0)).log2();
        let own = if self.source == "user" { 1.35 } else { 1.0 };
        let score = often * pull(thread, now).min(2.5) * own;
        (tier, quality, score, self.message_created_at.map_or(0, |at| at.0))
    }
}

#[derive(Default)]
struct Search {
    query: String,
    scope: Vec<(EnvironmentId, Id)>,
    revisions: Vec<u64>,
    /// Counts searches, so a late answer to an earlier one is ignored.
    turn: u64,
    /// Servers that have not answered.
    waiting: usize,
    failed: bool,
    /// What the servers found, and for which query: an earlier one until the first answer.
    matches: Vec<Match>,
    matched: String,
    first_answer: Option<Instant>,
    order: Order,
    /// The highlight has moved, so nothing may shift under it.
    moved: bool,
    names: HashMap<ThreadRef, (u64, u64, Names)>,
    results: Rc<Results>,
}

pub(crate) fn register(app: &mut App) {
    app.insert(RefCell::new(Search::default()));
}

/// Threads matching `query`, in the projects `within` allows. Cheap to call again for the same
/// query. A new one is answered from the names at once, then from messages as servers reply.
pub fn results(
    app: &App,
    query: &str,
    within: impl Fn(&EnvironmentId, &Id) -> bool,
) -> Rc<Results> {
    let query: String = query.trim().chars().take(MAX_QUERY).collect();
    let store = app.get::<Store>();
    let cell = app.get::<RefCell<Search>>();
    let mut search = cell.borrow_mut();
    if query.is_empty() {
        if !search.query.is_empty() {
            let turn = search.turn + 1;
            let names = std::mem::take(&mut search.names);
            *search = Search { turn, names, ..Search::default() };
        }
        return search.results.clone();
    }
    let allowed = store.projects().filter(|(env, project)| within(env, &project.id));
    let scope: Vec<_> = allowed.map(|(env, project)| (env.clone(), project.id.clone())).collect();
    let revisions: Vec<u64> = store.shells().map(|(_, shell)| shell.revision()).collect();
    if search.query != query || search.scope != scope {
        (search.query, search.scope) = (query, scope);
        begin(app, &mut search);
    } else if search.revisions == revisions {
        return search.results.clone();
    }
    search.revisions = revisions;
    update(app, &mut search, true);
    search.results.clone()
}

/// Someone right-clicked a result, at this window point.
pub struct ThreadMenu {
    pub thread: ThreadRef,
    pub point: [f32; 2],
}

/// Opens a thread from the results. One found by its messages opens with find on that message.
pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let target = {
        let search = app.get::<RefCell<Search>>().borrow();
        let found = search.results.threads.iter().find(|found| found.thread == *thread);
        found.and_then(|found| found.message.as_ref()).and_then(|message| {
            let id = message.id.as_ref()?;
            Some(Tokens::new(&search.query).target(&message.snippet, id, message.quality))
        })
    };
    app.emit(tx, Navigate(Route::Thread(thread.clone())));
    if let Some((query, start)) = target {
        open_on(app, tx, thread, &query, Some(start));
    }
}

/// Keeps rows where they are from now on: someone is moving through them.
pub(crate) fn hold(app: &App) {
    app.get::<RefCell<Search>>().borrow_mut().moved = true;
}

fn begin(app: &App, search: &mut Search) {
    search.turn += 1;
    (search.failed, search.moved, search.first_answer) = (false, false, None);
    let (now, before) = (fold(&search.query), fold(&search.matched));
    if !(now.starts_with(&before) || before.starts_with(&now)) {
        (search.matches, search.matched) = (Vec::new(), String::new());
    }
    let servers: HashSet<_> = search.scope.iter().map(|(env, _)| env).collect();
    let servers = servers.into_iter().filter(|env| app.environments.contains_key(*env)).count();
    if servers == 0 || Tokens::new(&search.query).long.is_empty() {
        search.waiting = 0;
        (search.matches, search.matched) = (Vec::new(), search.query.clone());
        return;
    }
    search.waiting = servers;
    let turn = search.turn;
    let delay = Duration::from_millis(if servers > 1 { 180 } else { 120 });
    after(app, delay, move |app, _| ask(app, turn));
}

fn ask(app: &App, turn: u64) {
    let search = app.get::<RefCell<Search>>().borrow();
    if search.turn != turn {
        return;
    }
    let mut projects: HashMap<EnvironmentId, Vec<Id>> = HashMap::new();
    for (environment, project) in &search.scope {
        projects.entry(environment.clone()).or_default().push(project.clone());
    }
    projects.retain(|environment, _| app.environments.contains_key(environment));
    for (environment, projects) in projects {
        let mut input = json!({ "query": search.query, "limit": LIMIT });
        // Older servers refuse a field they do not know. Matches are filtered here as well.
        if server::capability(app, &environment, "shellOlderSettled") {
            input["projectIds"] = json!(projects);
        }
        let from = environment.clone();
        app.call(&environment, "orchestration.searchThreads", input, move |app, _, reply| {
            receive(app, turn, &from, reply);
        });
    }
}

fn receive(app: &App, turn: u64, environment: &EnvironmentId, reply: Result<Value, RpcError>) {
    let mut search = app.get::<RefCell<Search>>().borrow_mut();
    if search.turn != turn {
        return;
    }
    search.waiting = search.waiting.saturating_sub(1);
    let matches =
        reply.ok().and_then(|reply| Vec::<Match>::deserialize(reply.get("matches")?).ok());
    let Some(mut matches) = matches else {
        search.failed = search.waiting == 0 && search.first_answer.is_none();
        if search.failed {
            search.matches.clear();
        }
        update(app, &mut search, true);
        return;
    };
    let locked = match search.first_answer {
        Some(first) => first.elapsed() >= SETTLE,
        None => {
            search.first_answer = Some(Instant::now());
            search.matches.clear();
            search.matched = search.query.clone();
            false
        }
    };
    matches.iter_mut().for_each(|found| found.environment = environment.clone());
    search.matches.extend(matches);
    let locked = locked || search.moved;
    update(app, &mut search, locked);
}

/// Works out the list again. Shown message matches keep their places when `locked`.
fn update(app: &App, search: &mut Search, locked: bool) {
    let store = app.get::<Store>();
    let now = Timestamp::now();
    let scope: HashSet<_> = search.scope.iter().map(|(env, id)| (&**env, &**id)).collect();
    let named = app.environments.len() > 1;
    let departed = |thread: &Thread| {
        thread.handoff.as_ref().is_some_and(|handoff| &*handoff.state == "departed")
    };
    let mut threads = HashMap::new();
    for (environment, thread) in store.threads() {
        if !scope.contains(&(&**environment, &*thread.project_id)) || departed(thread) {
            continue;
        }
        let id = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
        let project = store.project(environment, &thread.project_id);
        let revision = (thread.revision, project.map_or(0, |project| project.revision));
        if search.names.get(&id).is_none_or(|(t, p, _)| (*t, *p) != revision) {
            let label = app.environments.get(environment).filter(|_| named).map(|e| &*e.label);
            let title = project.map_or("", |project| &project.title);
            let names = Names::new(thread, title, label);
            search.names.insert(id.clone(), (revision.0, revision.1, names));
        }
        threads.insert(id, thread);
    }
    search.names.retain(|id, _| threads.contains_key(id));

    let typed = Typed::new(&search.query);
    let mut rows: Vec<_> = threads.iter().map(|(id, thread)| (id, *thread)).collect();
    rows.sort_by(|a, b| b.1.active_at().cmp(&a.1.active_at()).then_with(|| a.0.cmp(b.0)));
    let rows = rows.into_iter().map(|(id, thread)| (id.clone(), thread, &search.names[id].2));
    let hits = if typed.is_empty() { Vec::new() } else { rank(&typed, rows, now) };

    let mut best: HashMap<ThreadRef, (&Match, _)> = HashMap::new();
    for found in &search.matches {
        let id = found.thread();
        let Some(thread) = threads.get(&id) else { continue };
        let key = found.key(thread, now);
        if best.get(&id).is_none_or(|(_, held)| key > *held) {
            best.insert(id, (found, key));
        }
    }
    let mut ranked: Vec<_> = best.iter().collect();
    ranked.sort_by(|(a, (_, x)), (b, (_, y))| {
        y.partial_cmp(x).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.cmp(b))
    });
    let listed: HashSet<&ThreadRef> = hits.iter().map(|hit| &hit.thread).collect();
    let can_lead = |id: &ThreadRef| {
        let open = matches!(&app.route, Route::Thread(open) if open == id);
        !open && !listed.contains(id) && best[id].0.is_strong()
    };
    let ranked: Vec<ThreadRef> = ranked.into_iter().map(|(id, _)| id.clone()).collect();
    search.order.update(&search.matched, ranked, LIMIT, locked, can_lead);

    let tokens = Tokens::new(&search.query);
    let by_message = |id: &ThreadRef| {
        let found = best[id].0;
        Found {
            thread: id.clone(),
            title: Vec::new(),
            pull_request: None,
            message: Some(Message {
                by_user: found.source == "user",
                marks: tokens.ranges(&found.snippet),
                snippet: found.snippet.clone(),
                id: found.message_id.clone(),
                quality: found.quality,
            }),
        }
    };
    let context = hits.iter().position(|hit| hit.context_only);
    let lead =
        search.order.lead(&search.query).filter(|lead| context.is_some() && !listed.contains(lead));
    let messages = search.order.shown().filter(|id| !listed.contains(id) && Some(*id) != lead);
    let messages: Vec<Found> = messages.map(by_message).collect();
    let lead = lead.map(by_message);
    let by_name = |hit: Hit| Found {
        thread: hit.thread,
        title: hit.title,
        pull_request: hit.pull_request,
        message: None,
    };
    let mut found: Vec<Found> = hits.into_iter().map(by_name).collect();
    if let (Some(lead), Some(at)) = (lead, context) {
        found.insert(at, lead);
    }
    found.extend(messages);
    let progress = match (search.waiting, search.failed) {
        (1.., _) => Progress::Searching,
        (0, true) => Progress::Failed,
        (0, false) => Progress::Done,
    };
    let results = Results { threads: found, progress };
    if *search.results != results {
        search.results = Rc::new(results);
    }
}
