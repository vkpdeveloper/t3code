//! Sends commands. Those about the same thread or project go one at a time, so quick clicks reach
//! the server in the order they were made.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use rune::Tx;
use serde_json::Value;
use t3_core::{App, EnvironmentId, RpcError, ThreadRef};

use crate::model::Thread;
use crate::wire::{Id, Timestamp};
use crate::{ShellChanged, Store, live, next_revision};

type Reply = Box<dyn FnOnce(&mut App, &mut Tx, Result<Value, RpcError>)>;
type Lane = (EnvironmentId, Id);

/// How long a command that lost its socket waits for the next one.
const RECONNECT: Duration = Duration::from_secs(60);

pub(crate) struct Job {
    id: u64,
    method: &'static str,
    payload: Value,
    /// How often it may be sent again when the socket closes before the answer. Its command id
    /// stays the same, so the server carries it out once.
    retries: u8,
    /// On its way. False while it waits its turn or for the environment to come back.
    started: bool,
    done: Reply,
}

#[derive(Default)]
pub(crate) struct Lanes(HashMap<Lane, VecDeque<Job>>);

impl Job {
    pub fn new(
        method: &'static str,
        payload: Value,
        done: impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) + 'static,
    ) -> Self {
        let done = Box::new(done);
        Self { id: next_revision(), method, payload, retries: 0, started: false, done }
    }

    /// Survives a dropped connection. For what the user would hate to do twice.
    pub fn lasting(mut self) -> Self {
        self.retries = 2;
        self
    }
}

pub(crate) fn is_connected(app: &App, environment: &str) -> bool {
    app.handle.is_some()
        && app.environments.contains_key(environment)
        && app.get::<Store>().streams.contains_key(environment)
}

fn not_connected() -> RpcError {
    RpcError::Disconnected("not connected to the server".into())
}

/// Sends a command in its turn, showing `change` on the thread's row until the server's own update
/// arrives. Answers at once with an error when there is no connection.
pub(crate) fn send(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    job: Job,
    change: Option<impl Fn(&mut Thread, Timestamp, bool) + 'static>,
) {
    if !is_connected(app, &thread.environment) {
        return (job.done)(app, tx, Err(not_connected()));
    }
    if let Some(change) = change
        && let Some(shell) = app.get_mut::<Store>().environments.get_mut(&thread.environment)
    {
        shell.show(job.id, thread.thread.clone(), change);
        app.emit(tx, ShellChanged(thread.environment.clone()));
    }
    push(app, tx, (thread.environment.clone(), thread.thread.clone()), job);
}

pub(crate) fn push(app: &mut App, tx: &mut Tx, lane: Lane, job: Job) {
    if !is_connected(app, &lane.0) {
        return (job.done)(app, tx, Err(not_connected()));
    }
    app.get_mut::<Store>().lanes.0.entry(lane.clone()).or_default().push_back(job);
    start(app, tx, lane);
}

/// Sends the lane's first command unless it is on its way already.
fn start(app: &mut App, tx: &mut Tx, lane: Lane) {
    let front = app.get_mut::<Store>().lanes.0.get_mut(&lane).and_then(VecDeque::front_mut);
    let Some(job) = front.filter(|job| !job.started) else { return };
    job.started = true;
    let (id, method, payload) = (job.id, job.method, job.payload.clone());
    if app.handle.is_none() || !app.environments.contains_key(&lane.0) {
        return finish(app, tx, lane, id, Err(not_connected()));
    }
    let environment = lane.0.clone();
    app.call(&environment, method, payload, move |app, tx, result| {
        finish(app, tx, lane, id, result);
    });
}

fn finish(app: &mut App, tx: &mut Tx, lane: Lane, id: u64, result: Result<Value, RpcError>) {
    let store = app.get_mut::<Store>();
    let Some(queue) = store.lanes.0.get_mut(&lane) else { return };
    let Some(job) = queue.front_mut().filter(|job| job.id == id) else { return };
    if matches!(result, Err(RpcError::Disconnected(_))) && job.retries > 0 {
        job.retries -= 1;
        job.started = false;
        let retries = job.retries;
        return live::later(app, RECONNECT, move |app, tx| {
            let queue = app.get_mut::<Store>().lanes.0.get_mut(&lane);
            let front = queue.and_then(|queue| queue.front_mut());
            if let Some(job) =
                front.filter(|it| it.id == id && !it.started && it.retries == retries)
            {
                job.retries = 0;
                finish(app, tx, lane, id, Err(not_connected()));
            }
        });
    }
    let Some(job) = queue.pop_front() else { return };
    if queue.is_empty() {
        store.lanes.0.remove(&lane);
    }
    if let Some(shell) = store.environments.get_mut(&lane.0) {
        shell.command_result(&lane.1, &job.payload, &result);
        let sequence = |reply: &Value| reply.get("sequence").and_then(Value::as_u64);
        shell.settled(id, result.as_ref().ok().map(|reply| sequence(reply).unwrap_or(0)));
    }
    app.emit(tx, ShellChanged(lane.0.clone()));
    (job.done)(app, tx, result);
    start(app, tx, lane);
}

/// Sends what was cut off when the socket closed.
pub(crate) fn connected(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let lanes = app.get::<Store>().lanes.0.keys();
    let mine: Vec<_> = lanes.filter(|lane| lane.0 == *environment).cloned().collect();
    for lane in mine {
        start(app, tx, lane);
    }
}
