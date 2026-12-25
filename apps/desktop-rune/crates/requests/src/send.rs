//! Everything that answers a request. Each goes through the outbox first.

use std::cell::Cell;
use std::rc::Rc;

use rune::{TextEdit, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::t;
use t3_store::{
    Answers, Decision, Id, Item, NewMessage, SendMode, Store, answer_questions, dismiss_questions,
    respond, send_message,
};
use t3_ui::{Toast, toast};

use crate::state::{Key, Requests};

fn begin(app: &mut App, key: &Key) -> bool {
    let state = app.get_mut::<Requests>();
    let first = state.outbox.begin(key);
    if first {
        state.errors.remove(key);
    }
    first
}

/// Records the reply. Returns whether the server took the answer.
fn finish(app: &mut App, key: &Key, result: Result<(), String>) -> bool {
    let state = app.get_mut::<Requests>();
    state.outbox.finish(key, result.is_ok());
    match result {
        Ok(()) => true,
        Err(problem) => {
            state.errors.insert(key.clone(), problem);
            false
        }
    }
}

/// What the server said, when it is meant for people.
fn message(error: &RpcError) -> Option<String> {
    let RpcError::Failed(value) = error else { return None };
    let words = value.get("message")?.as_str()?.trim();
    (!words.is_empty()).then(|| words.to_owned())
}

pub fn decide(app: &mut App, tx: &mut Tx, thread: &ThreadRef, request: &Id, decision: Decision) {
    decide_then(app, tx, thread, request, decision, None, |_, _, _| {});
}

fn decide_then(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    request: &Id,
    decision: Decision,
    feedback: Option<&str>,
    then: impl FnOnce(&mut App, &mut Tx, bool) + 'static,
) {
    let key = (thread.clone(), request.clone());
    if !begin(app, &key) {
        return;
    }
    respond(app, tx, thread, request, decision, feedback, move |app, tx, result| {
        let result = result.map_err(|error| {
            message(&error).unwrap_or_else(|| t(app, "Failed to submit approval decision.", &[]))
        });
        let taken = finish(app, &key, result);
        then(app, tx, taken);
    });
}

/// Declines with what the person typed instead: as the reason where the agent takes one, and
/// otherwise as a message once everything that still blocks the agent is declined.
pub fn decline_with_feedback(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let state = app.get_mut::<Requests>();
    let typed = state.feedback.get(thread).map(|edit| edit.text.trim().to_owned());
    let Some(typed) = typed.filter(|text| !text.is_empty()) else { return };
    let Some(detail) = app.get::<Store>().detail(thread) else { return };
    let outbox = &app.get::<Requests>().outbox;
    let live = detail.pending_requests().into_iter().filter(|pending| {
        &*pending.request.response_capability.kind == "live"
            && !outbox.contains(&(thread.clone(), pending.id.clone()))
    });
    let live: Vec<_> = live.collect();
    let Some(first) = live.first() else { return };
    app.get_mut::<Requests>().feedback.remove(thread);

    let put_back = {
        let (thread, typed) = (thread.clone(), typed.clone());
        move |app: &mut App| {
            let feedback = &mut app.get_mut::<Requests>().feedback;
            let edit = feedback.entry(thread.clone()).or_default();
            if edit.text.is_empty() {
                *edit = TextEdit::new(typed.clone());
            }
        }
    };
    if first.request.response_capability.supports_feedback == Some(true) {
        let done = move |app: &mut App, _: &mut Tx, taken: bool| {
            if !taken {
                put_back(app);
            }
        };
        decide_then(app, tx, thread, &first.id, Decision::Decline, Some(&typed), done);
        return;
    }
    let left = Rc::new(Cell::new(live.len()));
    let refused = Rc::new(Cell::new(false));
    for pending in &live {
        let (left, refused, to) = (left.clone(), refused.clone(), thread.clone());
        let (typed, put_back) = (typed.clone(), put_back.clone());
        let done = move |app: &mut App, tx: &mut Tx, taken: bool| {
            left.set(left.get() - 1);
            refused.set(refused.get() || !taken);
            if left.get() > 0 {
                return;
            }
            if refused.get() {
                put_back(app);
                return;
            }
            let message = NewMessage { mode: SendMode::Steer, ..NewMessage::text(typed) };
            send_message(app, tx, &to, message, move |app, tx, result| {
                if result.is_err() {
                    let words = t(app, "Failed to send message.", &[]);
                    toast(app, tx, Toast::error(words));
                    put_back(app);
                }
            });
        };
        decide_then(app, tx, thread, &pending.id, Decision::Decline, None, done);
    }
}

pub fn submit(app: &mut App, tx: &mut Tx, key: Key, answers: Map<String, Value>) {
    if !begin(app, &key) {
        return;
    }
    let texts = answers.values().filter_map(Value::as_str).map(str::to_owned).collect();
    if let Some(answered) = app.get_mut::<Requests>().answered.get_mut(&key) {
        answered.set_sent(Some(texts));
    }
    let answers = Answers { answers, ..Answers::default() };
    let (thread, request) = key.clone();
    answer_questions(app, tx, &thread, &request, answers, move |app, _, result| {
        let failed = |_| t(app, "Failed to submit user input.", &[]);
        let result = result.map_err(failed);
        if !finish(app, &key, result)
            && let Some(answered) = app.get_mut::<Requests>().answered.get_mut(&key)
        {
            answered.set_sent(None);
        }
    });
}

pub fn dismiss(app: &mut App, tx: &mut Tx, key: Key) {
    if !begin(app, &key) {
        return;
    }
    let (thread, request) = key.clone();
    dismiss_questions(app, tx, &thread, &request, move |app, _, result| {
        let result = result.map_err(|_| t(app, "Failed to dismiss the question.", &[]));
        finish(app, &key, result);
    });
}

/// Answers a secret or link request. `then` hears whether the server took it.
pub fn answer_item(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    item: &Item,
    method: &str,
    answer: Value,
    then: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    let key = (thread.clone(), item.id.clone());
    if !begin(app, &key) {
        return;
    }
    let connected = app.handle.is_some() && app.environments.contains_key(&thread.environment);
    if !connected {
        let problem = t(app, "Could not answer the request. Try again.", &[]);
        finish(app, &key, Err(problem));
        then(app, tx, false);
        return;
    }
    let payload = json!({ "threadId": item.thread_id, "turnItemId": item.id, "answer": answer });
    app.call(&thread.environment, method, payload, move |app, tx, result| {
        let result = result.map(drop).map_err(|error| {
            let known = [
                "SecretRequestError",
                "PeerLinkRequestError",
                "PeerPairingCodeError",
                "EnvironmentAuthorizationError",
            ];
            let tag = match &error {
                RpcError::Failed(value) => value.get("_tag").and_then(Value::as_str),
                _ => None,
            };
            let said = tag.filter(|tag| known.contains(tag)).and_then(|_| message(&error));
            said.unwrap_or_else(|| t(app, "Could not answer the request. Try again.", &[]))
        });
        let taken = finish(app, &key, result);
        then(app, tx, taken);
    });
}
