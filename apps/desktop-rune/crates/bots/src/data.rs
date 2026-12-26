//! Every machine's bots and the chat that is open, followed live from their servers.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use rune::{TextEdit, Tx};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, RpcError, StreamEvent, Subscription, ThreadRef, intent};
use t3_prefs::{server, ui_state};
use t3_store::{Id, Store, Timestamp};

use crate::details::Details;
use crate::dialogs::Dialogs;
use crate::model::*;
use crate::reply::Reply;
use crate::rows::ChatRows;

const SELECTED: &str = "bots.selected";
/// The bots whose threads the sidebar shows, and whether it shows only pets.
const EXPANDED: &str = "bots.expanded";
const CLOSED: &str = "bots.listClosed";
const RETRY: Duration = Duration::from_secs(3);

/// A bot and the server it lives on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BotRef {
    pub environment: EnvironmentId,
    pub bot: Id,
}

impl BotRef {
    /// For keys of rows and popups.
    pub fn key(&self) -> String {
        format!("{}:{}", self.environment, self.bot)
    }
}

/// What one server says about its bots.
#[derive(Default)]
pub struct Machine {
    /// None until the server has answered.
    pub bots: Option<Vec<Bot>>,
    pub error: Option<String>,
    replies: HashMap<Id, LastReply>,
    /// What each working session does now.
    pub activities: HashMap<Id, Id>,
    /// The motion a pet plays now on its bot's own account.
    pub playing: HashMap<Id, Id>,
    /// None until the server has listed them.
    pub tasks: Option<Vec<Task>>,
    /// The time zone routines run in.
    pub zone: Option<String>,
    pub pets: PetLibrary,
    pub jobs: Vec<PetJob>,
    /// How each bot last looked, to tell its news.
    pub heard: HashMap<Id, crate::notices::Heard>,
    streams: HashMap<&'static str, Subscription>,
    /// Goes up when the connection is replaced, so an old stream's end is not retried.
    connection: u64,
}

/// The chat on screen. Closing it drops its subscriptions.
pub struct Chat {
    pub at: BotRef,
    pub thread: ThreadRef,
    pub hidden: Option<HiddenRuns>,
    pub reactions: HashMap<Id, Vec<Reaction>>,
    pub cards: Vec<OkCard>,
    pub opened_at: i64,
    /// When it was last read before this, which is where "New" goes.
    pub read_until: Option<i64>,
    pub draft: TextEdit,
    pub reply: Option<Reply>,
    pub selected_message: Option<Id>,
    /// Failures whose message is shown.
    pub explained: HashSet<Id>,
    /// Runs asked to go again and cards being answered, until the server says.
    pub asked: HashSet<Id>,
    /// The message the reaction bar is open for.
    pub reacting: Option<crate::reactions::Reacting>,
    /// Offered answers of this run went out.
    pub chosen: Option<Id>,
    pub streams: HashMap<&'static str, Subscription>,
    pub rows: RefCell<Option<Rc<ChatRows>>>,
    /// Goes up when anything above that the rows are built from changes.
    pub revision: u64,
}

#[derive(Default)]
pub struct Bots {
    pub machines: BTreeMap<EnvironmentId, Machine>,
    pub selected: Option<BotRef>,
    pub chat: Option<Chat>,
    pub drafts: HashMap<ThreadRef, String>,
    pub details: Details,
    pub dialogs: Dialogs,
    pub expanded: HashSet<BotRef>,
    /// The sidebar shows only the bots' pets, beside the heading.
    pub closed: bool,
    /// The order of the list while the pointer is in it.
    pub held: Option<Vec<BotRef>>,
    pub hovered: Option<BotRef>,
    pub motion: crate::pets::Motion,
    /// Finished pet drawings the user has put away.
    pub dismissed: HashSet<Id>,
    /// The next bot thread opened shows as a plain thread, with its work.
    pub show_work: bool,
    /// Threads whose bot is being told to stop watching.
    pub unwatching: HashSet<ThreadRef>,
    pub on_page: bool,
    /// The bots' notices in the window, oldest first.
    pub shown: Vec<crate::notices::Shown>,
    pub shown_count: u64,
    /// Takes what a field still sends after its notice closed.
    pub no_draft: TextEdit,
}

pub fn state(app: &mut App) -> &mut Bots {
    app.get_mut::<Bots>()
}

pub fn bots(app: &App) -> &Bots {
    app.get::<Bots>()
}

pub fn bot<'a>(app: &'a App, at: &BotRef) -> Option<&'a Bot> {
    let bots = bots(app).machines.get(&at.environment)?.bots.as_ref()?;
    bots.iter().find(|bot| bot.id == at.bot)
}

pub fn all(app: &App) -> impl Iterator<Item = (BotRef, &Bot)> {
    bots(app).machines.iter().flat_map(|(environment, machine)| {
        machine
            .bots
            .iter()
            .flatten()
            .map(move |bot| (BotRef { environment: environment.clone(), bot: bot.id.clone() }, bot))
    })
}

/// The bot whose chat `thread` is.
pub fn bot_of_thread(app: &App, thread: &ThreadRef) -> Option<BotRef> {
    app.try_get::<Bots>()?;
    all(app)
        .find(|(at, bot)| at.environment == thread.environment && bot.thread_id == thread.thread)
        .map(|(at, _)| at)
}

pub fn thread_of(at: &BotRef, bot: &Bot) -> ThreadRef {
    ThreadRef { environment: at.environment.clone(), thread: bot.thread_id.clone() }
}

impl Bots {
    pub fn last_reply<'a>(&'a self, at: &BotRef, bot: &'a Bot) -> Option<&'a LastReply> {
        let live = self.machines.get(&at.environment).and_then(|it| it.replies.get(&bot.id));
        live.or(bot.last_reply.as_ref())
    }

    pub fn chat_changed(&mut self) {
        if let Some(chat) = &mut self.chat {
            chat.revision += 1;
        }
    }
}

pub fn register(app: &mut App) {
    let expanded: Vec<(EnvironmentId, Id)> = ui_state::get(app, EXPANDED).unwrap_or_default();
    let expanded = expanded.into_iter().map(|(environment, bot)| BotRef { environment, bot });
    app.insert(Bots {
        selected: selected(app),
        expanded: expanded.collect(),
        closed: ui_state::get(app, CLOSED).unwrap_or(false),
        ..Bots::default()
    });
    crate::details::restore(app);
    app.on::<intent::Connected>(|app, tx, connected| connect(app, tx, &connected.0));
    app.on::<intent::Disconnected>(|app, _, gone| {
        if let Some(machine) = state(app).machines.get_mut(&gone.0) {
            machine.connection += 1;
            machine.streams.clear();
        }
        let chat = state(app).chat.as_mut();
        if let Some(chat) = chat.filter(|chat| chat.at.environment == gone.0) {
            chat.streams.clear();
        }
    });
    app.on::<server::ServerSettingsChanged>(|app, tx, changed| {
        connect(app, tx, &changed.environment);
    });
    app.on::<t3_store::DetailChanged>(|app, tx, changed| {
        crate::notices::chat_changed(app, tx, &changed.0);
        read_what_ended(app, tx, &changed.0);
        crate::details::run_changed(app, &changed.0);
    });
}

fn selected(app: &App) -> Option<BotRef> {
    let (environment, bot): (String, String) = ui_state::get(app, SELECTED)?;
    Some(BotRef { environment: environment.into(), bot: bot.into() })
}

/// Follows a machine's bots once it is connected and has them turned on.
fn connect(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    if !app.environments.contains_key(environment) {
        return;
    }
    if !server::settings(app, environment).bots_enabled {
        state(app).machines.remove(environment);
        sync_chat(app, tx);
        crate::notices::review(app, tx);
        return;
    }
    let machine = state(app).machines.entry(environment.clone()).or_default();
    if !machine.streams.is_empty() {
        return;
    }
    machine.connection += 1;
    for method in [
        "bots.subscribe",
        "bots.subscribeLive",
        "bots.subscribeReactions",
        "botPets.subscribeJobs",
        "scheduledTasks.subscribe",
    ] {
        follow(app, environment, method);
    }
    load_pets(app, environment);
    let open = bots(app).chat.as_ref().is_some_and(|chat| chat.at.environment == *environment);
    if open {
        follow_chat(app);
    }
}

fn follow(app: &mut App, environment: &EnvironmentId, method: &'static str) {
    let Some(machine) = bots(app).machines.get(environment) else { return };
    let connection = machine.connection;
    let at = environment.clone();
    let stream = app.subscribe(environment, method, json!({}), move |app, tx, event| {
        if bots(app).machines.get(&at).is_none_or(|it| it.connection != connection) {
            return;
        }
        match event {
            StreamEvent::Values(values) => {
                // Each one replaces the last.
                if let Some(value) = values.into_iter().next_back() {
                    take(app, tx, &at, method, value);
                }
            }
            StreamEvent::End(result) => {
                if let Some(machine) = state(app).machines.get_mut(&at) {
                    machine.streams.remove(method);
                    if method == "bots.subscribe" && machine.bots.is_none() {
                        machine.error = result.err().map(|error| error.to_string());
                    }
                }
                let at = at.clone();
                t3_ui::after(app, RETRY, move |app, _| {
                    let machine = bots(app).machines.get(&at);
                    if machine.is_some_and(|it| it.connection == connection) {
                        follow(app, &at, method);
                    }
                });
            }
        }
    });
    if let Some(stream) = stream
        && let Some(machine) = state(app).machines.get_mut(environment)
    {
        machine.streams.insert(method, stream);
    }
}

fn take(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    method: &'static str,
    mut value: Value,
) {
    let Some(machine) = state(app).machines.get_mut(environment) else { return };
    match method {
        "bots.subscribe" => {
            machine.bots = Some(read_list(&mut value, "bots"));
            machine.error = None;
            state(app).chat_changed();
            sync_chat(app, tx);
            crate::details::bots_changed(app);
            crate::notices::look(app, tx, environment);
        }
        "bots.subscribeLive" => {
            let rows = |value: &mut Value, key: &str| match value.get_mut(key).map(Value::take) {
                Some(Value::Array(rows)) => rows,
                _ => Vec::new(),
            };
            machine.replies = rows(&mut value, "bots")
                .into_iter()
                .filter_map(|mut row| {
                    let bot = row["botId"].as_str()?.into();
                    Some((bot, read(row["lastReply"].take())?))
                })
                .collect();
            machine.activities = pairs(&rows(&mut value, "sessions"), "threadId", "activity");
            state(app).chat_changed();
        }
        "bots.subscribeReactions" => {
            let rows = value.as_array().cloned().unwrap_or_default();
            machine.playing = pairs(&rows, "botId", "stateId");
        }
        "botPets.subscribeJobs" => {
            let jobs: Vec<PetJob> = match value {
                Value::Array(jobs) => jobs.into_iter().filter_map(read).collect(),
                mut value => read_list(&mut value, "jobs"),
            };
            let ready = |jobs: &[PetJob]| jobs.iter().filter(|it| &*it.status == "ready").count();
            let drawn = ready(&jobs) > ready(&machine.jobs);
            machine.jobs = jobs;
            if drawn {
                load_pets(app, environment);
            }
        }
        _ => {
            machine.zone = value["timeZone"].as_str().map(str::to_owned);
            machine.tasks = Some(read_list(&mut value, "tasks"));
        }
    }
    tx.animated();
}

fn pairs(rows: &[Value], key: &str, value: &str) -> HashMap<Id, Id> {
    let pair = |row: &Value| Some((row[key].as_str()?.into(), row[value].as_str()?.into()));
    rows.iter().filter_map(pair).collect()
}

pub fn load_pets(app: &App, environment: &EnvironmentId) {
    let at = environment.clone();
    app.call(environment, "botPets.list", json!({}), move |app, tx, answer| {
        if let Some(pets) = answer.ok().and_then(read)
            && let Some(machine) = state(app).machines.get_mut(&at)
        {
            machine.pets = pets;
            tx.animated();
        }
    });
}

/// Shows a bot in the page.
pub fn select(app: &mut App, tx: &mut Tx, at: BotRef) {
    ui_state::set(app, SELECTED, &(&*at.environment, &*at.bot));
    state(app).selected = Some(at);
    sync_chat(app, tx);
    tx.animated();
}

/// Shows or hides a bot's threads in the sidebar.
pub fn toggle_threads(app: &mut App, tx: &mut Tx, at: &BotRef) {
    let expanded = &mut state(app).expanded;
    if !expanded.remove(at) {
        expanded.insert(at.clone());
    }
    let expanded: Vec<_> =
        expanded.iter().map(|at| (at.environment.clone(), at.bot.clone())).collect();
    ui_state::set(app, EXPANDED, &expanded);
    tx.animated();
}

pub fn toggle_section(app: &mut App, tx: &mut Tx) {
    let closed = !bots(app).closed;
    state(app).closed = closed;
    ui_state::set(app, CLOSED, &closed);
    tx.animated();
}

/// The bot the page shows: the chosen one, or the first while that is gone.
pub fn shown(app: &App) -> Option<BotRef> {
    let chosen = bots(app).selected.as_ref().filter(|at| bot(app, at).is_some());
    chosen.cloned().or_else(|| all(app).next().map(|(at, _)| at))
}

/// Opens, moves or closes the chat so it is the thread of the bot on screen. Clearing a chat gives
/// its bot a new thread, which lands here too.
pub fn sync_chat(app: &mut App, tx: &mut Tx) {
    let wanted = if bots(app).on_page { shown(app) } else { None };
    let wanted = wanted.and_then(|at| {
        let thread = thread_of(&at, bot(app, &at)?);
        Some((at, thread))
    });
    let open = bots(app).chat.as_ref().map(|chat| chat.thread.clone());
    if open == wanted.as_ref().map(|(_, thread)| thread.clone()) {
        return;
    }
    if let Some(chat) = state(app).chat.take() {
        let draft = chat.draft.text.clone();
        if draft.trim().is_empty() {
            state(app).drafts.remove(&chat.thread);
        } else {
            state(app).drafts.insert(chat.thread.clone(), draft);
        }
        t3_store::close_thread(app, &chat.thread);
    }
    let Some((at, thread)) = wanted else { return };
    let read_until = app.get::<Store>().thread(&thread).and_then(|it| it.last_visited_at);
    let draft = bots(app).drafts.get(&thread).cloned().unwrap_or_default();
    state(app).chat = Some(Chat {
        at,
        thread: thread.clone(),
        hidden: None,
        reactions: HashMap::new(),
        cards: Vec::new(),
        opened_at: Timestamp::now().0,
        read_until: read_until.map(|at| at.0),
        draft: TextEdit::new(draft),
        reply: None,
        selected_message: None,
        explained: HashSet::new(),
        asked: HashSet::new(),
        reacting: None,
        chosen: None,
        streams: HashMap::new(),
        rows: RefCell::default(),
        revision: 0,
    });
    t3_store::open_thread(app, &thread);
    if app.environments.contains_key(&thread.environment) {
        t3_store::visit(app, tx, &thread, true, None, t3_store::quiet);
    }
    follow_chat(app);
    crate::details::load(app, tx);
    tx.scroll_to_bottom("bot-chat");
    crate::notices::opened(app, tx, &thread);
    app.emit(tx, crate::notices::ChatOpened(thread));
}

fn follow_chat(app: &mut App) {
    for method in
        ["bots.subscribeHiddenRuns", "bots.subscribeMessageReactions", "bots.subscribeOkCards"]
    {
        follow_in_chat(app, method);
    }
}

fn follow_in_chat(app: &mut App, method: &'static str) {
    let Some(chat) = &bots(app).chat else { return };
    let thread = chat.thread.clone();
    let payload = json!({ "threadId": thread.thread });
    let environment = thread.environment.clone();
    let stream = app.subscribe(&environment, method, payload, move |app, tx, event| {
        let Some(chat) = state(app).chat.as_mut().filter(|chat| chat.thread == thread) else {
            return;
        };
        match event {
            StreamEvent::Values(values) => {
                let Some(mut value) = values.into_iter().next_back() else { return };
                match method {
                    "bots.subscribeHiddenRuns" => chat.hidden = read(value),
                    "bots.subscribeOkCards" => chat.cards = read_list(&mut value, "cards"),
                    _ => {
                        chat.reactions.clear();
                        for reaction in read_list::<Reaction>(&mut value, "reactions") {
                            let id = reaction.message_id.clone();
                            chat.reactions.entry(id).or_default().push(reaction);
                        }
                    }
                }
                chat.revision += 1;
                tx.animated();
            }
            StreamEvent::End(_) => {
                chat.streams.remove(method);
                let thread = thread.clone();
                t3_ui::after(app, RETRY, move |app, _| {
                    let open = bots(app).chat.as_ref();
                    let waits = open.is_some_and(|chat| {
                        chat.thread == thread && !chat.streams.contains_key(method)
                    });
                    if waits && app.environments.contains_key(&thread.environment) {
                        follow_in_chat(app, method);
                    }
                });
            }
        }
    });
    if let Some(stream) = stream
        && let Some(chat) = &mut state(app).chat
    {
        chat.streams.insert(method, stream);
    }
}

/// A run that ended in front of the user has been read.
fn read_what_ended(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let open = bots(app).chat.as_ref().is_some_and(|chat| chat.thread == *thread);
    let unread = app.get::<Store>().thread(thread).is_some_and(|it| it.is_unread());
    if open && unread && app.environments.contains_key(&thread.environment) {
        t3_store::visit(app, tx, thread, false, None, t3_store::quiet);
    }
}

pub fn navigated(app: &mut App, tx: &mut Tx, route: &Route) {
    let mut on_page = matches!(route, Route::Page("bots"));
    if let Route::Thread(thread) = route {
        let work = std::mem::take(&mut state(app).show_work);
        if !work && let Some(at) = bot_of_thread(app, thread) {
            select(app, tx, at);
            on_page = true;
            app.emit(tx, intent::Navigate(Route::Page("bots")));
        }
    }
    state(app).on_page = on_page;
    sync_chat(app, tx);
}

/// Calls the server about a bot and says so when it fails. The answer may bring the bot itself.
pub fn change(
    app: &App,
    at: &BotRef,
    method: &str,
    mut payload: Value,
    failed: &'static str,
    then: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    if let Some(fields) = payload.as_object_mut() {
        fields.insert("botId".into(), json!(at.bot));
    }
    let environment = at.environment.clone();
    app.call(&at.environment, method, payload, move |app, tx, answer| {
        let done = settle(app, tx, &environment, answer, failed);
        then(app, tx, done);
    });
}

/// Calls a server and says so when it fails, which comes back as None.
pub fn ask(
    app: &App,
    environment: &EnvironmentId,
    method: &str,
    payload: Value,
    failed: &'static str,
    then: impl FnOnce(&mut App, &mut Tx, Option<Value>) + Send + 'static,
) {
    app.call(environment, method, payload, move |app, tx, answer| {
        if let Err(error) = &answer {
            crate::copy::say_failed(app, tx, failed, error);
        }
        then(app, tx, answer.ok());
        tx.animated();
    });
}

/// Takes the bot out of an answer, or says what failed. Returns whether it worked.
pub fn settle(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    answer: Result<Value, RpcError>,
    failed: &'static str,
) -> bool {
    match answer {
        Ok(mut value) => {
            if let Some(changed) = value.get_mut("bot").and_then(|bot| read::<Bot>(bot.take())) {
                put(app, tx, environment, changed);
            }
            true
        }
        Err(error) => {
            crate::copy::say_failed(app, tx, failed, &error);
            false
        }
    }
}

/// Takes a deleted bot off the list before the server's next one.
pub fn forget(app: &mut App, tx: &mut Tx, at: &BotRef) {
    let machine = state(app).machines.get_mut(&at.environment);
    if let Some(bots) = machine.and_then(|it| it.bots.as_mut()) {
        bots.retain(|bot| bot.id != at.bot);
    }
    sync_chat(app, tx);
}

pub fn put(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, changed: Bot) {
    let machine = state(app).machines.entry(environment.clone()).or_default();
    let list = machine.bots.get_or_insert_default();
    match list.iter_mut().find(|bot| bot.id == changed.id) {
        Some(bot) => *bot = changed,
        None => list.push(changed),
    }
    state(app).chat_changed();
    sync_chat(app, tx);
    crate::details::bots_changed(app);
    crate::notices::look(app, tx, environment);
    tx.animated();
}
