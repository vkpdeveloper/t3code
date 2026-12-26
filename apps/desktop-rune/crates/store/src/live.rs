//! Follows the servers' streams and fetches what they leave out. Decoding happens on the socket's
//! thread; only finished records reach the UI thread.

use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError, StreamEvent, Subscription, ThreadRef};

use crate::detail::{
    DetailEvent, DetailState, HistoryPage, ThreadDetail, read_messages, read_rows,
};
use crate::model::Item;
use crate::shell::{Applied, ShellEvent, read_archived};
use crate::wire::{Id, take_list};
use crate::{DetailChanged, ShellChanged, Store, detail, next_revision, shell};

type Update<T> = Result<Vec<T>, Result<(), RpcError>>;

/// Closed threads kept in memory, so going back to one is instant.
const KEEP_CLOSED: usize = 32;
/// How long a conversation fetched ahead of time is followed, so its snapshot can arrive.
const PREFETCH_HOLD: Duration = Duration::from_secs(5);
const RETRY: Duration = Duration::from_secs(2);

pub(crate) struct Stream {
    /// Tells its own events from those a replaced stream still had on the way.
    generation: u64,
    _subscription: Subscription,
}

#[derive(Default)]
pub(crate) struct Open {
    pub detail: ThreadDetail,
    /// How many views have it open.
    views: usize,
    closed_at: u64,
    /// Already asked again after a refusal.
    retried: bool,
    stream: Option<Stream>,
}

impl Open {
    pub fn is_viewed(&self) -> bool {
        self.views > 0
    }

    /// Counts a view that never closes, for a thread no server stands behind.
    pub fn keep_open(&mut self) {
        self.views = self.views.max(1);
    }
}

fn follow<T: Send + 'static>(
    app: &App,
    environment: &str,
    method: &str,
    payload: Value,
    read: fn(Value) -> Option<T>,
    on: impl Fn(&mut App, &mut Tx, u64, Update<T>) + Clone + Send + 'static,
) -> Option<Stream> {
    let client = &app.environments.get(environment)?.client;
    let handle = app.handle.clone()?;
    let generation = next_revision();
    let subscription = client.subscribe(method, payload, move |event| {
        let update = match event {
            StreamEvent::Values(values) => Ok(values.into_iter().filter_map(read).collect()),
            StreamEvent::End(end) => Err(end),
        };
        let on = on.clone();
        handle.update(move |app: &mut App, tx: &mut Tx| on(app, tx, generation, update));
    });
    Some(Stream { generation, _subscription: subscription })
}

/// Calls a method and reads its reply on the socket's thread. False when there is no connection,
/// and then `then` never runs.
fn fetch<T: Send + 'static>(
    app: &App,
    environment: &str,
    method: &str,
    payload: Value,
    read: fn(Value) -> T,
    then: impl FnOnce(&mut App, &mut Tx, Result<T, RpcError>) + Send + 'static,
) -> bool {
    let (Some(environment), Some(handle)) = (app.environments.get(environment), app.handle.clone())
    else {
        return false;
    };
    environment.client.call(method, payload, move |result| {
        let result = result.map(read);
        handle.update(move |app: &mut App, tx: &mut Tx| then(app, tx, result));
    });
    true
}

pub(crate) fn later(
    app: &App,
    wait: Duration,
    then: impl FnOnce(&mut App, &mut Tx) + Send + 'static,
) {
    if let Some(handle) = app.handle.clone() {
        std::thread::spawn(move || {
            std::thread::sleep(wait);
            handle.update(then);
        });
    }
}

pub(crate) fn connected(app: &mut App, environment: &EnvironmentId) {
    app.get_mut::<Store>().environments.entry(environment.clone()).or_default();
    follow_shell(app, environment);
    let open = app.get::<Store>().details.iter();
    let viewed =
        open.filter(|(thread, open)| thread.environment == *environment && open.is_viewed());
    for thread in viewed.map(|(thread, _)| thread.clone()).collect::<Vec<_>>() {
        follow_detail(app, &thread);
    }
}

pub(crate) fn disconnected(app: &mut App, environment: &EnvironmentId) {
    let store = app.get_mut::<Store>();
    store.streams.remove(environment);
    if let Some(shell) = store.environments.get_mut(environment) {
        shell.set_stale();
    }
    for (_, open) in store.details.iter_mut().filter(|(it, _)| it.environment == *environment) {
        open.stream = None;
        open.detail.state = DetailState::Stale;
        open.detail.revision = next_revision();
    }
}

/// Drops everything known about an environment the user removed, unless another connection to it
/// is still open.
pub fn forget_environment(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    if app.environments.contains_key(environment) {
        return;
    }
    let store = app.get_mut::<Store>();
    store.streams.remove(environment);
    store.environments.remove(environment);
    store.details.retain(|thread, _| thread.environment != *environment);
    store.sending.retain(|thread, _| thread.environment != *environment);
    app.emit(tx, ShellChanged(environment.clone()));
}

fn follow_shell(app: &mut App, environment: &EnvironmentId) {
    let id = environment.clone();
    let on = move |app: &mut App, tx: &mut Tx, generation: u64, update: Update<ShellEvent>| {
        on_shell(app, tx, &id, generation, update);
    };
    let payload = shell::subscribe_payload();
    let method = "orchestration.subscribeShell";
    let stream = follow(app, environment, method, payload, ShellEvent::read, on);
    let streams = &mut app.get_mut::<Store>().streams;
    match stream {
        Some(stream) => drop(streams.insert(environment.clone(), stream)),
        None => drop(streams.remove(environment)),
    }
}

fn on_shell(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    generation: u64,
    update: Update<ShellEvent>,
) {
    let store = app.get_mut::<Store>();
    if store.streams.get(environment).is_none_or(|stream| stream.generation != generation) {
        return;
    }
    let Some(shell) = store.environments.get_mut(environment) else { return };
    match update {
        Ok(events) => {
            // A thread launched from here may be open before the server has it, and then the
            // server refuses to send it.
            let awaited = store.details.iter().filter(|(thread, open)| {
                thread.environment == *environment
                    && open.is_viewed()
                    && matches!(open.detail.state, DetailState::Failed(_))
                    && shell.thread(&thread.thread).is_none()
            });
            let mut awaited: Vec<_> = awaited.map(|(thread, _)| thread.clone()).collect();
            let before = shell.revision();
            let resync = shell.apply(events) == Applied::Resync;
            let changed = shell.revision() != before;
            awaited.retain(|thread| shell.thread(&thread.thread).is_some());
            if resync {
                follow_shell(app, environment);
            }
            for thread in awaited {
                follow_detail(app, &thread);
            }
            if !changed {
                return;
            }
        }
        // `Disconnected` follows and says so itself.
        Err(Err(RpcError::Disconnected(_))) => return,
        Err(end) => {
            if let Err(error) = end {
                shell.fail(error.to_string());
            }
            let id = environment.clone();
            later(app, RETRY, move |app, _| {
                let streams = &app.get::<Store>().streams;
                if streams.get(&id).is_some_and(|stream| stream.generation == generation) {
                    follow_shell(app, &id);
                }
            });
        }
    }
    app.emit(tx, ShellChanged(environment.clone()));
}

/// Starts following a conversation, or adds a view to one already followed. Pair each call with
/// [`close_thread`]. [`Store::detail`] has it from now on, still loading at first.
pub fn open_thread(app: &mut App, thread: &ThreadRef) {
    let open = app.get_mut::<Store>().details.entry(thread.clone()).or_default();
    open.views += 1;
    if open.views == 1 {
        follow_detail(app, thread);
    }
}

/// Fetches a conversation the user is likely to open next, such as the one under the pointer.
/// Does nothing for one already in memory.
pub fn prefetch_thread(app: &mut App, thread: &ThreadRef) {
    let connected = app.environments.contains_key(&thread.environment);
    if !connected || app.get::<Store>().details.contains_key(thread) {
        return;
    }
    open_thread(app, thread);
    let thread = thread.clone();
    later(app, PREFETCH_HOLD, move |app, _| close_thread(app, &thread));
}

/// Takes back one [`open_thread`]. The last one ends the stream; the content stays in memory for a
/// while in case the user returns.
pub fn close_thread(app: &mut App, thread: &ThreadRef) {
    let store = app.get_mut::<Store>();
    let Some(open) = store.details.get_mut(thread).filter(|open| open.views > 0) else { return };
    open.views -= 1;
    if open.views > 0 {
        return;
    }
    open.stream = None;
    open.closed_at = next_revision();
    let closed = store.details.iter().filter(|(_, open)| !open.is_viewed());
    let mut closed: Vec<_> = closed.map(|(id, open)| (open.closed_at, id.clone())).collect();
    closed.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (_, id) in closed.iter().skip(KEEP_CLOSED) {
        store.details.remove(id);
    }
}

fn follow_detail(app: &mut App, thread: &ThreadRef) {
    let Some(open) = app.get::<Store>().details.get(thread) else { return };
    let payload = detail::subscribe_payload(&thread.thread, !open.detail.unbounded);
    let id = thread.clone();
    let on = move |app: &mut App, tx: &mut Tx, generation: u64, update: Update<DetailEvent>| {
        on_detail(app, tx, &id, generation, update);
    };
    let method = "orchestration.subscribeThread";
    let stream = follow(app, &thread.environment, method, payload, DetailEvent::read, on);
    if let Some(open) = app.get_mut::<Store>().details.get_mut(thread) {
        let state = if stream.is_some() { DetailState::Loading } else { DetailState::Stale };
        (open.detail.state, open.detail.revision) = (state, next_revision());
        open.stream = stream;
    }
}

fn on_detail(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    generation: u64,
    update: Update<DetailEvent>,
) {
    let store = app.get_mut::<Store>();
    let shell = store.environments.get(&thread.environment);
    let exists = shell.is_some_and(|shell| shell.thread(&thread.thread).is_some());
    let Some(open) = store.details.get_mut(thread) else { return };
    if open.stream.as_ref().is_none_or(|stream| stream.generation != generation) {
        return;
    }
    match update {
        Ok(events) => {
            open.retried = false;
            if events.into_iter().any(|event| open.detail.apply(event) == Applied::Resync) {
                follow_detail(app, thread);
            }
        }
        Err(Err(RpcError::Disconnected(_))) => return,
        // The server may have created the thread between refusing it and now.
        Err(Err(_)) if exists && !open.retried => {
            open.retried = true;
            follow_detail(app, thread);
        }
        Err(Err(error)) => {
            open.detail.state = DetailState::Failed(error.to_string());
            open.detail.revision = next_revision();
        }
        Err(Ok(())) => {
            let id = thread.clone();
            later(app, RETRY, move |app, _| {
                let open = app.get::<Store>().details.get(&id);
                let stream = open.and_then(|open| open.stream.as_ref());
                if stream.is_some_and(|stream| stream.generation == generation) {
                    follow_detail(app, &id);
                }
            });
        }
    }
    let store = app.get_mut::<Store>();
    if let (Some(sending), Some(open)) = (store.sending.get_mut(thread), store.details.get(thread))
    {
        sending.retain(|message| open.detail.message(&message.id).is_none());
    }
    app.emit(tx, DetailChanged(thread.clone()));
}

/// Fetches the page of history before the timeline's first row. Does nothing while one is on its
/// way or when [`ThreadDetail::has_older`] is false.
pub fn load_older(app: &mut App, thread: &ThreadRef) {
    let request = app.environments.get(&thread.environment).map(|server| {
        let base = server.http_base.trim_end_matches('/');
        let url = format!("{base}/api/orchestration/threads/{}/history", encode(&thread.thread));
        let headers = match app.sign {
            Some(sign) => sign(app, &thread.environment, "GET", &url),
            None => vec![("authorization", format!("Bearer {}", server.access_token))],
        };
        (url, headers)
    });
    let handle = app.handle.clone();
    let store = app.get_mut::<Store>();
    let Some(Open { detail, .. }) = store.details.get_mut(thread) else { return };
    if detail.loading_older || !detail.has_older() {
        return;
    }
    let (Some((url, headers)), Some(handle)) = (request, handle) else { return };
    detail.loading_older = true;
    detail.older_error = None;
    detail.revision = next_revision();
    let Some(cursor) = detail.cursor().cloned() else {
        detail.unbounded = true;
        return follow_detail(app, thread);
    };
    let thread = thread.clone();
    std::thread::spawn(move || {
        let page = fetch_history(&url, headers, &cursor);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            let Some(open) = app.get_mut::<Store>().details.get_mut(&thread) else { return };
            let detail = &mut open.detail;
            // A new snapshot may have moved the window meanwhile.
            let still_wanted = detail.cursor() == Some(&cursor);
            match page {
                Ok(page) if still_wanted => detail.add_older(page),
                Ok(_) => detail.loading_older = false,
                Err(error) => {
                    detail.loading_older = false;
                    detail.older_error = Some(error.to_string());
                }
            }
            detail.revision = next_revision();
            app.emit(tx, DetailChanged(thread));
        });
    });
}

fn fetch_history(
    url: &str,
    headers: Vec<(&'static str, String)>,
    cursor: &str,
) -> Result<HistoryPage, ureq::Error> {
    let request = ureq::get(url)
        .query("cursor", cursor)
        .query("compactItemBodies", "1")
        .header("x-t3-orchestration-protocol", "2");
    let request = headers.into_iter().fold(request, |it, (name, value)| it.header(name, value));
    let mut page: Value = request.call()?.body_mut().with_config().limit(256 << 20).read_json()?;
    let rows = match page.get_mut("items").map(Value::take) {
        Some(Value::Array(rows)) => rows,
        _ => Vec::new(),
    };
    let (rows, items) = read_rows(rows);
    Ok(HistoryPage {
        rows,
        items,
        messages: read_messages(&mut page),
        subagents: take_list(&mut page, "subagents"),
        cursor: page.get("nextCursor").and_then(Value::as_str).map(Id::from),
        has_more: page.get("hasMoreHistory") == Some(&true.into()),
    })
}

fn encode(segment: &str) -> String {
    let keep = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
    let escape =
        |byte| if keep(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    segment.bytes().map(escape).collect()
}

/// Fetches the rest of an item the server sent in part ([`Item::is_partial`]), such as a long
/// command's output. Does nothing while it is on its way.
pub fn load_item(app: &mut App, thread: &ThreadRef, item: &str) {
    let Some(open) = app.get_mut::<Store>().details.get_mut(thread) else { return };
    let id = Id::from(item);
    if !open.detail.loading_items.insert(id.clone()) {
        return;
    }
    open.detail.revision = next_revision();
    let payload = json!({ "threadId": thread.thread, "itemId": id });
    let read = |mut reply: Value| Item::from_wire(reply.get_mut("item")?.take());
    let (target, requested) = (thread.clone(), id.clone());
    let sent = fetch(
        app,
        &thread.environment,
        "orchestration.getTurnItem",
        payload,
        read,
        move |app, tx, reply| {
            let Some(open) = app.get_mut::<Store>().details.get_mut(&target) else { return };
            open.detail.loading_items.remove(&requested);
            if let Ok(Some(item)) = reply {
                open.detail.fill_item(item);
            }
            open.detail.revision = next_revision();
            app.emit(tx, DetailChanged(target));
        },
    );
    if !sent && let Some(open) = app.get_mut::<Store>().details.get_mut(thread) {
        open.detail.loading_items.remove(&id);
    }
}

/// Fetches the archived threads of an environment into [`crate::Shell::archived`]. The store
/// refreshes them after its own archive commands once they have been asked for.
pub fn load_archived(app: &mut App, environment: &EnvironmentId) {
    let id = environment.clone();
    fetch(
        app,
        environment,
        "orchestration.getArchivedShellSnapshot",
        json!({ "compactShell": true }),
        read_archived,
        move |app, tx, reply| {
            let Some(shell) = app.get_mut::<Store>().environments.get_mut(&id) else { return };
            match reply {
                Ok(threads) => shell.set_archived(threads),
                Err(RpcError::Disconnected(_)) => {}
                Err(error) => shell.fail(error.to_string()),
            }
            app.emit(tx, ShellChanged(id));
        },
    );
}
