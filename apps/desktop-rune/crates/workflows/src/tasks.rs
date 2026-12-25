//! The state of the tasks page: a board of one Plane project's work items, read through a server
//! that is signed in to Plane.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{TextEdit, Tx};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::intent::{Connected, InsertText, Navigate};
use t3_core::{App, EnvironmentId, Route, RpcError, ThreadRef};
use t3_issues::IssueChanged;
use t3_prefs::server::{self, ServerConfigChanged};
use t3_prefs::{t, ui_state};
use t3_store::{
    Id, IssueLink, ModelSelection, NewThread, Project, Store, Timestamp, create_thread, link_issue,
    new_id,
};
use t3_ui::{Toast, toast};

use crate::common::{Visit, environments, failed, is_connected};
use crate::tracker::{Category, Connection, Connections, HOST, PLANE, Page, Scope, State, Task};

const SAVED: &str = "tasks";
/// How many are read: every open task, and the latest finished ones.
const OPEN: u32 = 200;
const CLOSED: u32 = 50;

/// What the person picked, kept between runs. Each falls back when it is gone.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    pub environment: Option<EnvironmentId>,
    pub account: Option<String>,
    pub scope: Option<String>,
    /// Only tasks assigned to me.
    pub mine: bool,
}

#[derive(Default)]
pub struct Tasks {
    pub visit: Visit,
    pub picked: Picked,
    pub servers: HashMap<EnvironmentId, Server>,
    pub board: Option<Board>,
    /// The task beside the board.
    pub open: Option<Arc<Task>>,
    /// The task whose menu is open, and whether a right click opened it.
    pub menu: Option<(Arc<Task>, bool)>,
    /// The column a dragged task is over.
    pub over: Option<String>,
    moves: HashMap<String, Move>,
    reads: u64,
    /// Projects still being linked or unlinked.
    pub linking: usize,
    pub search: TextEdit,
}

#[derive(Default)]
pub struct Server {
    pub list: Option<Connections>,
    pub error: Option<String>,
    reading: bool,
}

/// One Plane project as it was last read.
pub struct Board {
    environment: EnvironmentId,
    from: Value,
    mine: bool,
    /// Which read of the page this is, so late answers to an older one are dropped.
    read: u64,
    waits: u32,
    open: Option<Page>,
    closed: Option<Page>,
    states: Vec<State>,
    error: Option<String>,
}

/// A task shown in the column it was moved to before the tracker's list says so.
struct Move {
    to: State,
    /// The first read made after the tracker took it.
    known_by: Option<u64>,
}

impl Board {
    pub fn is_loading(&self) -> bool {
        self.waits > 0
    }

    pub fn states(&self) -> &[State] {
        &self.states
    }

    pub fn tasks(&self, scope: &str) -> Vec<Arc<Task>> {
        let pages = self.open.iter().chain(&self.closed);
        let mut seen = HashSet::new();
        let all = pages.flat_map(|page| &page.entries);
        all.filter(|task| task.tracker == PLANE && task.scope == scope)
            .filter(|task| seen.insert(&task.key))
            .cloned()
            .collect()
    }

    /// Only the newest tasks of this kind were read.
    pub fn is_capped(&self, category: Category) -> bool {
        let page = if category == Category::Open { &self.open } else { &self.closed };
        page.as_ref().is_some_and(Page::is_capped)
    }

    pub fn error(&self, reader: &str) -> Option<&str> {
        let refused = || self.open.iter().chain(&self.closed).find_map(|page| page.error(reader));
        self.error.as_deref().or_else(refused)
    }
}

/// What the page shows, worked out from what was picked and what there is.
pub struct Chosen<'a> {
    pub environment: &'a EnvironmentId,
    pub account: &'a Connection,
    pub scope: &'a Scope,
    /// The projects here that this Plane project feeds.
    pub linked: Vec<&'a Project>,
    pub projects: Vec<&'a Project>,
    /// The project that carries the reads. One without a Plane binding will do.
    pub reader: Option<&'a Project>,
}

impl Chosen<'_> {
    /// What names the Plane project to the server.
    pub fn from(&self) -> Option<Value> {
        let mut from = json!({ "projectId": self.reader?.id, "tracker": PLANE, "host": HOST,
            "scope": self.scope.key });
        if let Some(account) = &self.account.account_id {
            from["accountId"] = json!(account);
        }
        Some(from)
    }

    /// Where an agent can take on a task: the linked projects, else all of them.
    pub fn run_in(&self) -> &[&Project] {
        if self.linked.is_empty() { &self.projects } else { &self.linked }
    }
}

pub fn state(app: &App) -> &Tasks {
    app.get::<Tasks>()
}

pub fn change(app: &mut App) -> &mut Tasks {
    app.get_mut::<Tasks>()
}

pub fn register(app: &mut App) {
    let picked = ui_state::get(app, SAVED).unwrap_or_default();
    app.insert(Tasks { picked, ..Tasks::default() });
    app.on::<Connected>(|app, tx, Connected(environment)| {
        change(app).servers.remove(environment);
        follow(app, tx);
    });
    app.on::<ServerConfigChanged>(|app, tx, _| follow(app, tx));
    app.on::<IssueChanged>(|app, tx, changed| {
        let here = |board: &Board| board.environment == changed.environment;
        let list = state(app);
        if list.visit.is_on() && list.board.as_ref().is_some_and(here) {
            load(app, tx, true);
        }
    });
    app.on::<Navigate>(|app, _, Navigate(route)| {
        if *route != Route::Page("tasks") {
            state(app).visit.end();
        }
    });
}

/// Each visit reads again, as accounts and links are also changed in settings and elsewhere.
pub fn visit(app: &mut App, tx: &mut Tx) {
    let ids: Vec<_> = capable(app).into_iter().map(|(id, _)| id.clone()).collect();
    for id in ids {
        read_server(app, &id, |_, _| {});
    }
    if state(app).board.is_some() {
        load(app, tx, false);
    }
}

/// The connected servers that can read tasks.
pub fn capable(app: &App) -> Vec<(&EnvironmentId, &str)> {
    let can = |id: &str| is_connected(app, id) && server::capability(app, id, "issues");
    let all = environments(app).into_iter().filter(|(id, _)| can(id));
    all.map(|(id, environment)| (id, &*environment.label)).collect()
}

pub fn environment(app: &App) -> Option<&EnvironmentId> {
    let capable = capable(app);
    let picked = state(app).picked.environment.as_ref();
    let picked = capable.iter().find(|(id, _)| Some(*id) == picked);
    picked.or_else(|| capable.first()).map(|(id, _)| *id)
}

pub fn accounts(app: &App) -> Vec<&Connection> {
    let server = environment(app).and_then(|id| state(app).servers.get(id));
    let list = server.and_then(|server| server.list.as_ref());
    list.map(|list| list.plane().collect()).unwrap_or_default()
}

pub fn account(app: &App) -> Option<&Connection> {
    let accounts = accounts(app);
    let picked = state(app).picked.account.as_deref().unwrap_or_default();
    accounts.iter().find(|found| found.id() == picked).or_else(|| accounts.first()).copied()
}

pub fn chosen(app: &App) -> Option<Chosen<'_>> {
    let environment = environment(app)?;
    let list = state(app).servers.get(environment)?.list.as_ref()?;
    let account = account(app)?;
    let store = app.get::<Store>();
    let mut projects: Vec<_> = store
        .projects()
        .filter(|(at, project)| *at == environment && project.archived_at.is_none())
        .map(|(_, project)| &**project)
        .collect();
    projects.sort_by_key(|project| project.title.to_lowercase());
    let feeds = |project: &Project, scope: &Scope| {
        account.bound(list.binding(&project.id)).contains(&&*scope.key)
    };
    let picked = state(app).picked.scope.as_ref();
    let scopes = &account.scopes;
    let scope = scopes
        .iter()
        .find(|scope| Some(&scope.key) == picked)
        .or_else(|| scopes.iter().find(|scope| projects.iter().any(|it| feeds(it, scope))))
        .or_else(|| scopes.first())?;
    let linked: Vec<_> = projects.iter().filter(|it| feeds(it, scope)).copied().collect();
    let free = |project: &&&Project| {
        list.binding(&project.id).is_none_or(|binding| binding.tracker != PLANE)
    };
    let reader = linked.first().or_else(|| projects.iter().find(free)).copied();
    Some(Chosen { environment, account, scope, linked, projects, reader })
}

/// Reads what the page needs and does not have, while it is on screen.
pub fn follow(app: &mut App, tx: &mut Tx) {
    if !state(app).visit.is_on() {
        return;
    }
    let ids: Vec<_> = capable(app).into_iter().map(|(id, _)| id.clone()).collect();
    for id in ids {
        let server = state(app).servers.get(&id);
        let has = |it: &Server| it.reading || it.list.is_some() || it.error.is_some();
        if !server.is_some_and(has) {
            read_server(app, &id, |_, _| {});
        }
    }
    show(app, tx);
}

/// Reads the accounts and bindings a server holds, then does `then`.
pub fn read_server(
    app: &mut App,
    id: &EnvironmentId,
    then: impl FnOnce(&mut App, &mut Tx) + Send + 'static,
) {
    change(app).servers.entry(id.clone()).or_default().reading = true;
    let from = id.clone();
    app.call(id, "issueTrackers.list", json!({}), move |app, tx, result| {
        let server = change(app).servers.entry(from).or_default();
        server.reading = false;
        match result.map(serde_json::from_value::<Connections>) {
            Ok(Ok(list)) => (server.list, server.error) = (Some(list), None),
            Ok(Err(error)) => server.error = Some(error.to_string()),
            Err(error) => server.error = Some(error.to_string()),
        }
        show(app, tx);
        then(app, tx);
        tx.animated();
    });
}

/// Reads the board when another one is picked than the one there is.
fn show(app: &mut App, tx: &mut Tx) {
    let wanted = chosen(app).and_then(|chosen| Some((chosen.environment.clone(), chosen.from()?)));
    let mine = state(app).picked.mine;
    let there = state(app).board.as_ref();
    match wanted {
        None => change(app).board = None,
        Some((environment, from)) => {
            let same = there.is_some_and(|board| {
                board.environment == environment && board.from == from && board.mine == mine
            });
            if !same {
                change(app).moves.clear();
                load(app, tx, false);
            }
        }
    }
}

pub fn refresh(app: &mut App, tx: &mut Tx) {
    load(app, tx, true);
}

/// Reads the lists and the columns. What is there stays on screen until the answers come, unless
/// it is another project's. `again` has the server ask the tracker instead of its own copy.
fn load(app: &mut App, tx: &mut Tx, again: bool) {
    let Some(chosen) = chosen(app) else { return };
    let Some(from) = chosen.from() else { return };
    let environment = chosen.environment.clone();
    let list = change(app);
    let mine = list.picked.mine;
    list.reads += 1;
    let read = list.reads;
    let kept = list.board.take();
    let kept = kept.filter(|board| board.environment == environment && board.from == from);
    let (open, closed, states) = match kept {
        Some(board) if board.mine == mine => (board.open, board.closed, board.states),
        Some(board) => (None, None, board.states),
        None => (None, None, Vec::new()),
    };
    list.board = Some(Board {
        environment: environment.clone(),
        from: from.clone(),
        mine,
        read,
        waits: 3,
        open,
        closed,
        states,
        error: None,
    });
    tx.animated();
    for (category, limit) in [("open", OPEN), ("closed", CLOSED)] {
        let mut input = json!({ "state": category, "from": from, "host": HOST, "limit": limit });
        if mine {
            input["involvement"] = json!("assigned");
        }
        if again {
            input["refresh"] = json!(true);
        }
        app.call(&environment, "issues.list", input, move |app, tx, result| {
            answered(app, tx, read, |board| {
                let page = match result.map(serde_json::from_value::<Page>) {
                    Ok(Ok(page)) => page,
                    Ok(Err(error)) => return board.error = Some(error.to_string()),
                    Err(error) => return board.error = Some(error.to_string()),
                };
                if category == "open" {
                    board.open = Some(page);
                } else {
                    board.closed = Some(page);
                }
            });
        });
    }
    app.call(&environment, "issues.candidates", from, move |app, tx, result| {
        answered(app, tx, read, |board| {
            // Without them the columns are the states the tasks are in.
            let states = result.ok().and_then(|value| value.get("states").cloned());
            let states = states.and_then(|states| serde_json::from_value(states).ok());
            board.states = states.unwrap_or_default();
        });
    });
}

fn answered(app: &mut App, tx: &mut Tx, read: u64, take: impl FnOnce(&mut Board)) {
    let list = change(app);
    let Some(board) = list.board.as_mut().filter(|board| board.read == read) else { return };
    take(board);
    board.waits -= 1;
    if board.waits == 0 {
        list.moves.retain(|_, moved| moved.known_by.is_none_or(|known| known > read));
    }
    tx.animated();
}

/// Picks another server, account, project or filter.
pub fn pick(app: &mut App, tx: &mut Tx, edit: impl FnOnce(&mut Picked)) {
    let list = change(app);
    edit(&mut list.picked);
    list.open = None;
    let picked = list.picked.clone();
    ui_state::set(app, SAVED, &picked);
    follow(app, tx);
    tx.animated();
}

/// The column a task is shown in.
pub fn state_of<'a>(list: &'a Tasks, task: &'a Task) -> &'a State {
    list.moves.get(&task.key).map_or(&task.state, |moved| &moved.to)
}

/// Shows the task in its new column at once, and back in the old one if the tracker refuses.
pub fn move_to(app: &mut App, tx: &mut Tx, task: &Task, to: &State) {
    let list = change(app);
    if state_of(list, task).name == to.name {
        return;
    }
    let Some(board) = &list.board else { return };
    let environment = board.environment.clone();
    let mut input = board.from.clone();
    input["key"] = json!(task.key);
    input["state"] = json!(to.name);
    list.moves.insert(task.key.clone(), Move { to: to.clone(), known_by: None });
    tx.animated();
    let (key, name, from) = (task.key.clone(), to.name.clone(), environment.clone());
    app.call(&environment, "issues.setState", input, move |app, tx, result| {
        let list = change(app);
        let next = list.reads + 1;
        // A later move of the same task has the say.
        let moved = list.moves.get_mut(&key).filter(|moved| moved.to.name == name);
        let is_last = moved.is_some();
        match result {
            Ok(_) => {
                if let Some(moved) = moved {
                    moved.known_by = Some(next);
                }
                let open = list.open.as_ref().filter(|open| open.key == key);
                if let Some(url) = open.map(|open| open.url.clone()) {
                    t3_issues::refresh(app, tx, &from, &url);
                }
                load(app, tx, true);
            }
            Err(error) => {
                if is_last {
                    list.moves.remove(&key);
                }
                tx.animated();
                failed(app, tx, t(app, "The task could not be moved", &[]), &error);
            }
        }
    });
}

/// The first thread here that works on each task, by the task's key.
pub fn threads(app: &App, chosen: &Chosen) -> HashMap<Id, (ThreadRef, String)> {
    let mut found = HashMap::new();
    for (environment, thread) in app.get::<Store>().threads() {
        if environment != chosen.environment || thread.is_archived() {
            continue;
        }
        for link in &thread.issues {
            if &*link.tracker == PLANE && *link.scope == *chosen.scope.key {
                let at = ThreadRef { environment: environment.clone(), thread: thread.id.clone() };
                found.entry(link.key.as_str().into()).or_insert((at, thread.title.clone()));
            }
        }
    }
    found
}

/// The project's model, else the server's, else what the latest thread ran on.
fn model(app: &App, environment: &EnvironmentId, project: &str) -> Option<ModelSelection> {
    let store = app.get::<Store>();
    let own = store.project(environment, project)?.default_model_selection.clone();
    let server = || {
        let chosen = &server::settings(app, environment).default_model_selection;
        serde_json::from_value(json!(chosen.as_ref()?)).ok()
    };
    let latest = || {
        let all = store.threads().filter(|(at, _)| *at == environment);
        let latest = all.map(|(_, thread)| thread).max_by_key(|thread| thread.updated_at);
        latest.map(|thread| thread.model_selection.clone())
    };
    own.or_else(server).or_else(latest)
}

/// Opens a new thread with the task in its composer. Nothing runs until the person sends it.
pub fn run(app: &mut App, tx: &mut Tx, task: &Task, project: &Id) {
    let Some(chosen) = chosen(app) else { return };
    let environment = chosen.environment.clone();
    let Some(reader) = chosen.reader.map(|reader| reader.id.clone()) else { return };
    let title = "Could not create the thread";
    let Some(model_selection) = model(app, &environment, project) else {
        let why = t(app, "Choose a default model first.", &[]);
        let failure = Toast::error(t(app, title, &[])).description(why);
        return toast(app, tx, failure);
    };
    let link = IssueLink {
        tracker: PLANE.into(),
        host: HOST.into(),
        scope: task.scope.as_str().into(),
        key: task.key.as_str().into(),
        project_id: reader,
        url: task.url.as_str().into(),
        source: "manual".into(),
        linked_at: Timestamp::now(),
        display_key: task.display_key.as_str().into(),
        title: task.title.clone(),
    };
    let name = format!("{}: {}", task.display_key, task.title);
    let read = "Read the full issue with read_issue first, including its images and attachments.";
    let text = format!("Work on {name}\n{}\n\n{read}", task.url);
    let thread = ThreadRef { environment: environment.clone(), thread: new_id() };
    let new = NewThread {
        project: project.clone(),
        title: name,
        model_selection,
        id: Some(thread.thread.clone()),
        ..NewThread::default()
    };
    create_thread(app, tx, &environment, new, move |app, tx, answer| {
        if let Err(error) = answer {
            return failed(app, tx, t(app, title, &[]), &error);
        }
        link_issue(app, tx, &thread, &link, |app, tx, answer: Result<(), RpcError>| {
            if let Err(error) = answer {
                let title = "Could not link the issue to its new thread";
                failed(app, tx, t(app, title, &[]), &error);
            }
        });
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
        app.emit(tx, InsertText { thread, text });
    });
}
