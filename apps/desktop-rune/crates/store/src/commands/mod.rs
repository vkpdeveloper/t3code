//! Everything the app can ask of a server about projects and threads.

mod launch;
mod messages;
mod organise;
mod projects;
mod requests;
mod settings;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};

pub use launch::*;
pub use messages::*;
pub use organise::*;
pub use projects::*;
pub use requests::*;
pub use settings::*;

use crate::lanes::{self, Job};
use crate::model::Thread;
use crate::wire::{Timestamp, new_id};
use crate::{Done, Store, load_archived};

const DISPATCH: &str = "orchestration.dispatchCommand";

fn finished(done: impl Done) -> impl FnOnce(&mut App, &mut Tx, Result<Value, RpcError>) {
    move |app, tx, result| done(app, tx, result.map(drop))
}

/// Adds what every command carries.
fn command(thread: &ThreadRef, kind: &str, fields: Value) -> Value {
    let mut payload = json!({ "type": kind, "commandId": new_id(), "threadId": thread.thread });
    if let (Value::Object(payload), Value::Object(fields)) = (&mut payload, fields) {
        payload.extend(fields);
    }
    payload
}

/// Leaves out the fields that are null, for those the server takes as optional but not null.
fn some(mut fields: Value) -> Value {
    if let Value::Object(fields) = &mut fields {
        fields.retain(|_, value| !value.is_null());
    }
    fields
}

fn dispatch(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    kind: &str,
    fields: Value,
    done: impl Done,
) {
    let job = Job::new(DISPATCH, command(thread, kind, fields), finished(done));
    lanes::send(app, tx, thread, job, None::<fn(&mut Thread, Timestamp, bool)>);
}

/// Dispatches and shows the outcome on the thread's row at once. `change` is told the time and
/// whether the server has accepted the command.
fn dispatch_shown(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    kind: &str,
    fields: Value,
    change: impl Fn(&mut Thread, Timestamp, bool) + 'static,
    done: impl Done,
) {
    let job = Job::new(DISPATCH, command(thread, kind, fields), finished(done));
    lanes::send(app, tx, thread, job, Some(change));
}

/// Reloads the archive after a command that changes it, if anyone has looked at it.
fn then_archive(thread: &ThreadRef, done: impl Done) -> impl Done {
    let environment = thread.environment.clone();
    move |app: &mut App, tx: &mut Tx, result: Result<(), RpcError>| {
        let shell = app.get::<Store>().shell(&environment);
        if result.is_ok() && shell.is_some_and(|shell| shell.has_archived()) {
            load_archived(app, &environment);
        }
        done(app, tx, result);
    }
}
