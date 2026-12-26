//! What the workflows page knows and what it does: which server it shows, that server's runs, the
//! run it reads, and the answers given here.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route, RpcError, StreamEvent, Subscription, ThreadRef};
use t3_prefs::server::{self, ServerConfigChanged, ServerSettingsChanged};
use t3_prefs::t;
use t3_store::Id;
use t3_ui::{Confirm, confirm};

use crate::common::{Clock, Visit, environments, failed, is_connected};
use crate::definitions::Definitions;
use crate::queue::{self, Filter, Links, Row};
use crate::run::{Detail, Lists, Node, Reference, ReferenceKind, Runs, Status};

pub const LIST: &str = "workflow-rows";
pub const REASON: &str = "workflow-reason";
pub const FILTER: &str = "workflow-filter";

#[derive(Default)]
pub struct Workflows {
    pub visit: Visit,
    pub panel_run: Option<Id>,
    pub clock: Clock,
    /// The server someone picked. Without one, the page shows the first that has workflows.
    pub asked: Option<EnvironmentId>,
    pub server: Option<Server>,
    /// The questions one by one, instead of every run.
    pub queue: bool,
    pub filter: TextEdit,
    pub kind: Option<String>,
    pub workflow: Option<String>,
    pub newest_first: bool,
    pub show_skipped: bool,
    pub rows: Vec<Row>,
    pub skipped: usize,
    at: Option<String>,
    pub asks: HashMap<String, Deciding>,
    /// The choice waiting for Enter.
    pub armed: Option<String>,
    /// The picked question's run stands in place of the question.
    pub run_open: bool,
    /// A run invoked by, or that invoked, the picked one, shown in its place.
    pub other_run: Option<Id>,
    pub linked: Option<Reference>,
    pub read: Option<Read>,
    /// The step picked in the run's timeline.
    pub step: Option<String>,
    /// Replies shown whole.
    pub whole: HashSet<String>,
    pub resuming: bool,
    /// On a narrow page, the detail is shown instead of the list.
    pub reading: bool,
    pub definitions: Option<Definitions>,
}

pub struct Server {
    pub id: EnvironmentId,
    subscription: Option<Subscription>,
    pub runs: Option<Runs>,
    pub tree: Vec<Node>,
    pub error: Option<String>,
    /// Counts the updates, so a run under way is read again with each.
    updates: u64,
}

impl Server {
    pub fn node(&self, run: &str) -> Option<&Node> {
        self.tree.iter().find_map(|node| node.find(run))
    }
}

/// What this session knows of one question.
#[derive(Default)]
pub struct Deciding {
    pub reason: TextEdit,
    pub pending: Option<String>,
    pub error: Option<String>,
    pub answered: Option<(String, Row)>,
    /// Someone else closed it while it was picked.
    pub closed: Option<Row>,
}

/// One run read on its own.
pub struct Read {
    pub run: Id,
    stamp: String,
    pub detail: Option<Detail>,
    pub error: Option<String>,
}

impl Workflows {
    pub fn row(&self) -> Option<&Row> {
        let at = self.at.as_deref().and_then(|at| self.rows.iter().find(|row| row.key == at));
        at.or_else(|| self.rows.first())
    }

    pub fn runs(&self) -> Option<&Runs> {
        self.server.as_ref()?.runs.as_ref()
    }

    pub fn answered(&self) -> usize {
        self.asks.values().filter(|ask| ask.answered.is_some()).count()
    }

    /// Whether a question can still be answered here.
    pub fn is_open(&self, key: &str) -> bool {
        self.runs().is_some_and(|runs| runs.questions.iter().any(|asked| asked.key() == key))
            && !self.asks.get(key).is_some_and(|ask| ask.answered.is_some())
    }

    /// The run on screen, or whose steps the question on screen shows.
    pub fn shown_run(&self) -> Option<Id> {
        if let Some(run) = &self.panel_run {
            return Some(run.clone());
        }
        let row = self.row()?;
        let asking = row.ask.as_ref().map(|ask| ask.question.run_id.clone());
        let own = || row.run.as_ref().map(|run| run.run_id.clone());
        self.other_run.clone().or(asking).or_else(own)
    }

    pub fn detail(&self) -> Option<&Detail> {
        let shown = self.shown_run()?;
        self.read.as_ref().filter(|read| read.run == shown)?.detail.as_ref()
    }

    pub fn links(&self) -> Links {
        let references = self.detail().map(|detail| detail.references.as_slice());
        self.row().map(|row| queue::links(row, references.unwrap_or_default())).unwrap_or_default()
    }

    /// Closes what is open over the picked row.
    fn put_away(&mut self) {
        (self.run_open, self.other_run, self.linked) = (false, None, None);
        (self.step, self.armed) = (None, None);
    }
}

// The tab cannot replace the page's selection, filters or unsaved definition.
#[derive(Default)]
struct Views {
    page: Workflows,
    tab: Workflows,
}

pub fn state(app: &App) -> &Workflows {
    let views = app.get::<Views>();
    if views.tab.panel_run.is_some() { &views.tab } else { &views.page }
}

pub fn change(app: &mut App) -> &mut Workflows {
    let views = app.get_mut::<Views>();
    if views.tab.panel_run.is_some() { &mut views.tab } else { &mut views.page }
}

pub fn register(app: &mut App) {
    app.insert(Views::default());
    app.on::<Connected>(|app, tx, _| follow(app, tx));
    app.on::<ServerSettingsChanged>(|app, tx, _| follow(app, tx));
    app.on::<ServerConfigChanged>(|app, tx, _| follow(app, tx));
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        if let Some(server) = change(app).server.as_mut().filter(|s| s.id == *environment) {
            server.subscription = None;
        }
    });
    app.on::<Navigate>(|app, _, Navigate(route)| {
        let views = app.get_mut::<Views>();
        if *route != Route::Page("workflows") {
            views.page.visit.end();
            if let Some(server) = views.page.server.as_mut() {
                server.subscription = None;
            }
        }
    });
}

pub fn run_title(app: &App, environment: &str, run: &str) -> Option<String> {
    let server = app.try_get::<Views>()?.tab.server.as_ref()?;
    if &*server.id != environment {
        return None;
    }
    Some(server.node(run)?.run.title.clone())
}

pub fn mount_panel(app: &mut App, tx: &mut Tx, environment: EnvironmentId, run: Id) {
    let list = &mut app.get_mut::<Views>().tab;
    list.asked = Some(environment.clone());
    list.panel_run = Some(run);
    list.put_away();
    list.queue = false;
    list.at = None;
    follow(app, tx);
    if state(app).server.as_ref().is_some_and(|s| s.id == environment) {
        arrange(app);
    }
    tx.animated();
}

pub fn unmount_panel(app: &mut App, environment: &str, run: &str) {
    let list = &mut app.get_mut::<Views>().tab;
    if list.asked.as_deref() == Some(environment) && list.panel_run.as_deref() == Some(run) {
        list.panel_run = None;
        list.put_away();
        list.rows.clear();
        list.read = None;
        if let Some(server) = &mut list.server {
            server.subscription = None;
        }
    }
}

/// What the page has to show.
#[derive(Debug, PartialEq)]
pub enum Place {
    Runs(EnvironmentId),
    Starting,
    Away(String),
    Off,
    Nowhere,
}

/// The connected servers that have workflows turned on.
pub fn usable(app: &App) -> Vec<(EnvironmentId, String)> {
    let on = |id: &str| is_connected(app, id) && server::settings(app, id).workflows_enabled;
    let all = environments(app).into_iter().filter(|(id, _)| on(id));
    all.map(|(id, environment)| (id.clone(), environment.label.clone())).collect()
}

pub fn place(app: &App) -> Place {
    let usable = usable(app);
    let Some(asked) = &state(app).asked else {
        let connected: Vec<_> =
            app.environments.keys().filter(|id| is_connected(app, id)).collect();
        return match usable.into_iter().next() {
            Some((id, _)) => Place::Runs(id),
            None if connected.is_empty() => Place::Nowhere,
            None if connected.iter().any(|id| !server::is_loaded(app, id)) => Place::Starting,
            None => Place::Off,
        };
    };
    if usable.iter().any(|(id, _)| id == asked) {
        return Place::Runs(asked.clone());
    }
    if !is_connected(app, asked) {
        let known = app.environments.get(asked).map(|found| found.label.clone());
        return Place::Away(known.unwrap_or_else(|| asked.to_string()));
    }
    if server::is_loaded(app, asked) { Place::Off } else { Place::Starting }
}

pub fn visit(app: &mut App, tx: &mut Tx) {
    follow(app, tx);
    tx.focus_when_shown(LIST, false);
}

/// Follows the runs of the server the page shows, while it is on screen.
pub fn follow(app: &mut App, tx: &mut Tx) {
    if !state(app).visit.is_on() && state(app).panel_run.is_none() {
        return;
    }
    let Place::Runs(id) = place(app) else { return };
    crate::definitions::refresh(app, tx);
    let known = state(app).server.as_ref().filter(|server| server.id == id);
    if known.is_some_and(|server| server.subscription.is_some()) {
        return;
    }
    if known.is_none() {
        let list = change(app);
        list.put_away();
        (list.at, list.read, list.rows, list.reading) = (None, None, Vec::new(), false);
        list.asks.clear();
        list.server = Some(Server {
            id: id.clone(),
            subscription: None,
            runs: None,
            tree: Vec::new(),
            error: None,
            updates: 0,
        });
    }
    let payload = json!({ "changes": true });
    let from = id.clone();
    let subscription = app.subscribe(&id, "workflows.subscribe", payload, move |app, tx, event| {
        let Some(server) = change(app).server.as_mut().filter(|server| server.id == from) else {
            return;
        };
        match event {
            StreamEvent::Values(values) => {
                for value in values {
                    if let Some(runs) = Runs::apply(server.runs.as_ref(), value) {
                        server.tree = runs.tree();
                        server.runs = Some(runs);
                        server.error = None;
                        server.updates += 1;
                    }
                }
                arrange(app);
                crate::definitions::refresh(app, tx);
                tx.animated();
            }
            StreamEvent::End(Err(error)) if !matches!(error, RpcError::Disconnected(_)) => {
                server.error = Some(error.to_string());
            }
            StreamEvent::End(_) => {}
        }
    });
    if let Some(server) = &mut change(app).server {
        server.subscription = subscription;
    }
}

/// Rebuilds the list from the runs and the filter, then reads the run on screen when it moved on.
pub fn arrange(app: &mut App) {
    let list = change(app);
    let Some(runs) = list.server.as_ref().and_then(|server| server.runs.as_ref()) else { return };
    let open: HashSet<_> = runs.questions.iter().map(|asked| asked.key()).collect();
    // Coming from the runs, the rows are still runs, which are no question to keep.
    let is_question = |row: &&Row| row.ask.as_ref().is_some_and(|ask| ask.key == row.key);
    let picked = list.row().filter(is_question).cloned();
    let rows = if let Some(run) = &list.panel_run
        && !list.queue
    {
        runs.run(run).map(queue::Row::panel).into_iter().collect()
    } else if list.queue {
        // The picked question someone else closed stays, to say so, until the person moves on.
        if let Some(row) = picked.filter(|row| !open.contains(&row.key)) {
            let ask = list.asks.entry(row.key.clone()).or_default();
            if ask.answered.is_none() {
                ask.closed = Some(row);
            }
        }
        let kept: Vec<_> = list
            .asks
            .values()
            .filter_map(|ask| ask.answered.as_ref().map(|(_, row)| row).or(ask.closed.as_ref()))
            .cloned()
            .collect();
        let filter = Filter {
            text: &list.filter.text,
            kind: list.kind.as_deref(),
            newest_first: list.newest_first,
        };
        if let Some(run) = &list.panel_run {
            let mut rows = queue::questions(runs, &kept, &Filter::default());
            rows.retain(|row| row.ask.as_ref().is_some_and(|ask| ask.question.run_id == *run));
            rows
        } else {
            queue::questions(runs, &kept, &filter)
        }
    } else {
        let lists = Lists::of(runs, list.show_skipped);
        list.skipped = lists.skipped;
        queue::whole_runs(runs, &lists, list.workflow.as_deref(), &list.filter.text)
    };
    list.rows = rows;
    // The row someone reads stays picked when others arrive above it.
    list.at = list.row().map(|row| row.key.clone());
    let own = list.row().filter(|row| row.ask.is_none()).and_then(|row| row.run.as_ref());
    if own.is_some_and(|own| Some(&own.run_id) == list.other_run.as_ref()) {
        list.other_run = None;
        list.run_open = false;
    }
    read(app);
}

/// Reads the run on screen when it is another, or has changed. One that ended changes no more
/// than its own time says; one under way may, with every update of the list.
fn read(app: &mut App) {
    let list = state(app);
    let (Some(run), Some(server)) = (list.shown_run(), &list.server) else { return };
    let ended = server.node(&run).filter(|node| node.run.ended_at.is_some());
    let stamp = match ended {
        Some(node) => node.run.updated_at.to_iso(),
        None => server.updates.to_string(),
    };
    let known = list.read.as_ref().filter(|read| read.run == run);
    if known.is_some_and(|read| read.stamp == stamp) {
        return;
    }
    let environment = server.id.clone();
    let list = change(app);
    let detail = list.read.take().filter(|read| read.run == run).and_then(|read| read.detail);
    list.read = Some(Read { run: run.clone(), stamp: stamp.clone(), detail, error: None });
    let payload = json!({ "runId": run });
    let from = environment.clone();
    app.call(&environment, "workflows.get", payload, move |app, tx, result| {
        let list = change(app);
        if list.server.as_ref().is_none_or(|server| server.id != from) {
            return;
        }
        let asked = |read: &&mut Read| read.run == run && read.stamp == stamp;
        let Some(read) = list.read.as_mut().filter(asked) else { return };
        match result.map(serde_json::from_value::<Detail>) {
            Ok(Ok(detail)) => {
                read.detail = Some(detail.clone());
                if let Some(server) = &mut list.server
                    && let Some(runs) = &mut server.runs
                    && runs.run(&detail.run.run_id).is_none()
                {
                    if list.panel_run.is_some() && !list.queue {
                        list.rows = vec![queue::Row::panel(&detail.run)];
                    }
                    runs.with(&detail);
                    server.tree = runs.tree();
                }
            }
            Ok(Err(error)) => read.error = Some(error.to_string()),
            Err(error) => read.error = Some(error.to_string()),
        }
        tx.animated();
    });
}

/// What a change of the filter, the order or the view does.
pub fn refilter(app: &mut App, tx: &mut Tx, edit: impl FnOnce(&mut Workflows)) {
    edit(change(app));
    arrange(app);
    tx.animated();
}

pub fn show_queue(app: &mut App, tx: &mut Tx, queue: bool) {
    refilter(app, tx, |list| {
        list.queue = queue;
        list.put_away();
        (list.at, list.reading) = (None, false);
        list.asks.values_mut().for_each(|ask| ask.closed = None);
    });
    tx.focus(LIST, false);
}

pub fn show_server(app: &mut App, tx: &mut Tx, environment: EnvironmentId) {
    change(app).asked = Some(environment);
    follow(app, tx);
    tx.animated();
}

pub fn pick(app: &mut App, tx: &mut Tx, key: &str) {
    let list = change(app);
    if list.row().is_none_or(|row| row.key != key) {
        list.put_away();
        list.at = Some(key.to_owned());
        // A question closed elsewhere has been seen once the person leaves it.
        list.asks.values_mut().for_each(|ask| ask.closed = None);
        arrange(app);
    }
    tx.scroll_into_view(key);
    tx.animated();
}

/// Moves to the next row that still needs something, or any row of the whole list.
pub fn step(app: &mut App, tx: &mut Tx, by: isize) {
    let list = state(app);
    let from = list.row().map(|row| row.key.as_str());
    let open = |row: &Row| !list.queue || list.is_open(&row.key);
    if let Some(key) = queue::step(&list.rows, from, by, open).map(|row| row.key.clone()) {
        pick(app, tx, &key);
    }
}

pub fn open_run(app: &mut App, tx: &mut Tx) {
    if state(app).row().is_some_and(|row| row.ask.is_some()) {
        change(app).run_open = true;
    }
    change(app).reading = true;
    tx.animated();
}

/// Shows a run by its id: one the picked run invoked, or was invoked by.
pub fn show_run(app: &mut App, tx: &mut Tx, run: Id) {
    if state(app).panel_run.is_some()
        && let Some(environment) = state(app).asked.clone()
    {
        return open(app, tx, &environment, run);
    }
    let key = format!("run:{run}");
    let list = change(app);
    if !list.queue && list.rows.iter().any(|row| row.key == key) {
        return pick(app, tx, &key);
    }
    let own = list.row().and_then(|row| row.run.as_ref()).is_some_and(|own| own.run_id == run);
    list.other_run = (!own).then_some(run);
    list.run_open = true;
    list.step = None;
    read(app);
    tx.animated();
}

/// Keep the conversation visible when opening a run from chat.
pub fn open(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, run: Id) {
    if let Route::Thread(thread) = &app.route {
        let panel = t3_core::intent::Panel::WorkflowRun { environment: environment.clone(), run };
        return app.emit(tx, t3_core::intent::OpenPanel { thread: thread.clone(), panel });
    }
    app.emit(tx, Navigate(Route::Page("workflows")));
    let list = change(app);
    (list.asked, list.queue, list.definitions) = (Some(environment.clone()), false, None);
    list.put_away();
    list.reading = true;
    follow(app, tx);
    let list = change(app);
    list.at = Some(format!("run:{run}"));
    list.other_run = Some(run);
    list.run_open = true;
    arrange(app);
    tx.animated();
}

/// Closes the topmost thing that is open: the armed choice, a linked item, a run, the detail.
pub fn back(app: &mut App, tx: &mut Tx) -> bool {
    let list = change(app);
    if list.armed.take().is_none() && list.linked.take().is_none() {
        if list.other_run.take().is_some() {
            list.step = None;
            list.run_open = list.run_open && list.row().is_some_and(|row| row.ask.is_some());
        } else if list.run_open {
            (list.run_open, list.step) = (false, None);
        } else if list.panel_run.is_some() && list.queue {
            show_queue(app, tx, false);
            return true;
        } else if list.reading {
            list.reading = false;
        } else {
            return false;
        }
    }
    read(app);
    tx.animated();
    tx.focus(LIST, false);
    true
}

/// Opens an issue or pull request over the run, or an agent's thread on its own page.
pub fn open_reference(app: &mut App, tx: &mut Tx, reference: &Reference) {
    if reference.what() == ReferenceKind::Thread {
        let environment = reference.address["environmentId"].as_str().map(Id::from);
        let thread = reference.address["threadId"].as_str().map(Id::from);
        if let Some(thread) = thread {
            open_thread(app, tx, environment, thread);
        }
        return;
    }
    let list = change(app);
    let same = list.linked.as_ref().is_some_and(|open| open.same(reference));
    list.linked = (!same).then(|| reference.clone());
    tx.animated();
}

pub fn open_thread(app: &mut App, tx: &mut Tx, environment: Option<Id>, thread: Id) {
    let here = state(app).server.as_ref().map(|server| server.id.clone());
    if let Some(environment) = environment.map(|id| EnvironmentId::from(&*id)).or(here) {
        app.emit(tx, Navigate(Route::Thread(ThreadRef { environment, thread })));
    }
}

/// Picks a choice for the confirming Enter.
pub fn arm(app: &mut App, tx: &mut Tx, choice: usize) -> bool {
    let list = change(app);
    let Some(ask) = list.row().and_then(|row| row.ask.as_ref()) else { return false };
    let Some(choice) = ask.view.choices.get(choice).map(|choice| choice.value.clone()) else {
        return false;
    };
    if !list.is_open(&ask.key) {
        return false;
    }
    list.armed = Some(choice);
    tx.animated();
    true
}

/// Answers the question on screen. A choice that needs a reason asks for it first.
pub fn answer(app: &mut App, tx: &mut Tx, choice: &str) {
    let list = change(app);
    let Some(row) = list.row().cloned() else { return };
    let (Some(ask), Some(server)) = (row.ask.clone(), &list.server) else { return };
    let environment = server.id.clone();
    let Some(picked) = ask.view.choices.iter().find(|found| found.value == choice) else { return };
    if !list.is_open(&ask.key) {
        return;
    }
    let deciding = list.asks.entry(ask.key.clone()).or_default();
    if deciding.pending.is_some() {
        return;
    }
    let reason = deciding.reason.text.trim().to_owned();
    if picked.needs_reason && reason.is_empty() {
        list.armed = Some(choice.to_owned());
        tx.focus(REASON, false);
        tx.animated();
        return;
    }
    (deciding.pending, deciding.error) = (Some(choice.to_owned()), None);
    list.armed = None;
    let question = &ask.question;
    let mut payload = json!({ "runId": question.run_id, "name": question.name, "choice": choice });
    if !reason.is_empty() {
        payload["reason"] = reason.into();
    }
    tx.animated();
    tx.focus(LIST, false);
    let choice = choice.to_owned();
    app.call(&environment, "workflows.answer", payload, move |app, tx, result| {
        settled(app, tx, &row, &ask.key, choice, result);
    });
}

fn settled(
    app: &mut App,
    tx: &mut Tx,
    row: &Row,
    key: &str,
    choice: String,
    result: Result<Value, RpcError>,
) {
    let list = change(app);
    let deciding = list.asks.entry(key.to_owned()).or_default();
    deciding.pending = None;
    tx.animated();
    if let Err(error) = result {
        deciding.error = Some(why(&error));
        return;
    }
    deciding.reason = TextEdit::default();
    // In the list of whole runs the row is the run, which goes on.
    let kept = Row { key: key.to_owned(), ..row.clone() };
    deciding.answered = Some((choice, kept));
    let still = list.queue && list.row().is_some_and(|now| now.key == key);
    if !still {
        return arrange(app);
    }
    let next = queue::next(&list.rows, key, |row| list.is_open(&row.key));
    let next = next.map(|row| row.key.clone());
    if let Some(next) = next {
        pick(app, tx, &next);
    }
}

/// The server's own words for why it refused, when it sent some.
fn why(error: &RpcError) -> String {
    let said = match error {
        RpcError::Failed(value) => {
            let text = |name: &str| value[name].as_str().map(str::to_owned);
            text("problem").or_else(|| text("message"))
        }
        _ => None,
    };
    said.unwrap_or_else(|| error.to_string()).trim_end_matches('.').to_owned()
}

/// Asks first.
pub fn cancel(app: &mut App, tx: &mut Tx, run: Id, title: &str) {
    let Some(environment) = state(app).server.as_ref().map(|server| server.id.clone()) else {
        return;
    };
    let asked = t(
        app,
        "Cancel {title}? Its agents stop and the run cannot be resumed.",
        &[("title", title.into())],
    );
    let question =
        Confirm::new(asked).action(t(app, "Cancel run", &[])).danger().on_confirm(move |app, _| {
            let payload = json!({ "runId": run });
            app.call(&environment, "workflows.cancel", payload, |app, tx, result| {
                if let Err(error) = result {
                    failed(app, tx, t(app, "Could not cancel the run", &[]), &error);
                }
            });
        });
    confirm(app, tx, question);
}

pub fn resume(app: &mut App, tx: &mut Tx, run: Id) {
    let list = change(app);
    let Some(environment) = list.server.as_ref().map(|server| server.id.clone()) else { return };
    if std::mem::replace(&mut list.resuming, true) {
        return;
    }
    tx.animated();
    app.call(&environment, "workflows.resume", json!({ "runId": run }), |app, tx, result| {
        change(app).resuming = false;
        tx.animated();
        if let Err(error) = result {
            failed(app, tx, t(app, "Could not resume the run", &[]), &error);
        }
    });
}

/// Whether anything on screen counts seconds.
pub fn is_live(list: &Workflows) -> bool {
    let shown = list.shown_run();
    let node = list.server.as_ref().zip(shown).and_then(|(server, run)| server.node(&run));
    let run = node.filter(|node| node.run.ended_at.is_none() && node.run.status != Status::Paused);
    run.is_some() && (list.run_open || list.row().is_some_and(|row| row.ask.is_none()))
}

pub fn run_of(list: &Workflows) -> Option<(&Node, Option<&Read>)> {
    let run = list.shown_run()?;
    let node = list.server.as_ref()?.node(&run)?;
    Some((node, list.read.as_ref().filter(|read| read.run == run)))
}

/// The run that invoked `node`, when the list has it.
pub fn parent_of<'a>(list: &'a Workflows, node: &Node) -> Option<&'a Arc<crate::run::Run>> {
    let parent = node.run.parent_run_id.as_ref()?;
    list.server.as_ref()?.node(parent).map(|parent| &parent.run)
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_core::intent::{OpenPanel, Panel};

    #[test]
    fn a_run_from_chat_keeps_the_thread_and_targets_the_originating_server() {
        let mut app = App::default();
        let thread = ThreadRef { environment: "laptop".into(), thread: "thread".into() };
        app.route = Route::Thread(thread.clone());
        app.on::<OpenPanel>(|app, _, event| {
            app.insert((event.thread.clone(), event.panel.clone()))
        });
        open(&mut app, &mut Tx::default(), &"studio".into(), "run".into());
        assert_eq!(app.route, Route::Thread(thread.clone()));
        let panel = Panel::WorkflowRun { environment: "studio".into(), run: "run".into() };
        assert_eq!(app.get::<(ThreadRef, Panel)>(), &(thread, panel));
    }
}
