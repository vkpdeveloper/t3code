//! Follows who has access on every connected environment, and answers questions about it.

use std::collections::HashMap;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, StreamEvent, Subscription};
use t3_prefs::server::{self, EnvironmentIcon};
use t3_prefs::t;

use super::model::Snapshot;
use super::{approvals, scopes};
use crate::{http, machine};

/// By connected environment; one that goes away is forgotten.
#[derive(Default)]
pub struct Live {
    by_id: HashMap<EnvironmentId, Followed>,
}

/// None until the connected environment has answered the session request.
pub fn permission(app: &App, environment: &str, scope: &str) -> Option<bool> {
    let followed = app.try_get::<Live>()?.by_id.get(environment)?;
    match &followed.scopes {
        Some(held) => Some(scopes::has(held, scope)),
        None => followed.failure.as_ref().map(|_| false),
    }
}

#[doc(hidden)]
pub fn set_demo_permissions(app: &mut App, environment: &str, scopes: &[&str]) {
    if app.try_get::<Live>().is_none() {
        app.insert(Live::default());
    }
    let entry = app.get_mut::<Live>().by_id.entry(environment.into()).or_default();
    entry.scopes = Some(scopes.iter().map(|scope| scope.to_string()).collect());
}

#[derive(Default)]
struct Followed {
    lists: Option<Snapshot>,
    /// What this app's own session may do there, `None` until the server has said.
    scopes: Option<Vec<String>>,
    failure: Option<String>,
    retrying: bool,
    changes: Option<Subscription>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    Ready,
    /// Also while the environment is offline.
    Pending,
    Failed,
    /// This app may not see who has access.
    Denied,
}

/// One environment as the access page sees it.
#[derive(Clone, Debug)]
pub struct Env<'a> {
    pub id: EnvironmentId,
    pub label: &'a str,
    pub machine: EnvironmentIcon,
    pub online: bool,
    pub read: Read,
    pub failure: Option<&'a str>,
    pub retrying: bool,
    pub lists: Option<&'a Snapshot>,
    pub scopes: Option<&'a [String]>,
    pub can_write: bool,
    pub can_create_link: bool,
    pub approval_required: bool,
}

/// Starts over with what `environment` says about its clients.
pub fn follow(app: &mut App, environment: &EnvironmentId) {
    let followed = app.get_mut::<Live>().by_id.entry(environment.clone()).or_default();
    followed.retrying = followed.failure.is_some();
    followed.changes = None;
    let env = environment.clone();
    http::get(app, environment, "/api/auth/session", move |app, tx, result| {
        let Some(followed) = app.get_mut::<Live>().by_id.get_mut(&env) else { return };
        followed.retrying = false;
        tx.animated();
        match result {
            Ok(session) => {
                let granted = scopes::from_session(&session);
                let may_read = scopes::has(&granted, "access:read");
                followed.scopes = Some(granted);
                followed.failure = None;
                if may_read {
                    listen(app, env);
                }
            }
            Err(reason) => followed.failure = Some(reason),
        }
    });
}

pub fn forget(app: &mut App, environment: &str) {
    app.get_mut::<Live>().by_id.remove(environment);
}

fn listen(app: &mut App, environment: EnvironmentId) {
    let env = environment.clone();
    let changes =
        app.subscribe(&environment, "subscribeAuthAccess", json!({}), move |app, tx, event| {
            match event {
                StreamEvent::Values(events) => apply(app, tx, &env, events),
                StreamEvent::End(result) => {
                    let reason = result.err().map(|error| error.to_string());
                    let reason =
                        reason.unwrap_or_else(|| t(app, "The environment request failed.", &[]));
                    fail(app, tx, &env, reason);
                }
            }
        });
    if let Some(followed) = app.get_mut::<Live>().by_id.get_mut(&environment) {
        followed.changes = changes;
    }
}

fn apply(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, events: Vec<Value>) {
    let Some(followed) = app.get_mut::<Live>().by_id.get_mut(environment) else { return };
    let read = events.into_iter().try_for_each(|event| Snapshot::apply(&mut followed.lists, event));
    if let Err(error) = read {
        return fail(app, tx, environment, error.to_string());
    }
    followed.failure = None;
    tx.animated();
    approvals::announce(app, tx, environment);
}

/// The lists go too: with the stream over, they would only grow older.
fn fail(app: &mut App, tx: &mut Tx, environment: &str, reason: String) {
    if let Some(followed) = app.get_mut::<Live>().by_id.get_mut(environment) {
        followed.lists = None;
        followed.failure = Some(reason);
        tx.animated();
    }
}

/// Every environment this app knows, the primary one first and the rest by name.
pub fn environments(app: &App) -> Vec<Env<'_>> {
    let ids = machine::ordered(app);
    ids.into_iter().filter_map(|id| environment(app, &id)).collect()
}

pub fn environment<'a>(app: &'a App, id: &str) -> Option<Env<'a>> {
    let (id, _) = app.environments.get_key_value(id)?;
    let followed = app.get::<Live>().by_id.get(id);
    let scopes = followed.and_then(|followed| followed.scopes.as_deref());
    let lists = followed.and_then(|followed| followed.lists.as_ref());
    let failure = followed.and_then(|followed| followed.failure.as_deref());
    let may = |scope: &str| scopes.is_some_and(|granted| scopes::has(granted, scope));
    let read = match (lists, failure, scopes) {
        (Some(_), ..) => Read::Ready,
        (None, Some(_), _) => Read::Failed,
        (None, None, Some(_)) if !may("access:read") => Read::Denied,
        _ => Read::Pending,
    };
    let can_write = may("access:write");
    Some(Env {
        id: id.clone(),
        label: machine::label(app, id),
        machine: machine::kind(app, id),
        online: followed.is_some(),
        read,
        failure,
        retrying: followed.is_some_and(|followed| followed.retrying),
        lists,
        scopes,
        can_write,
        can_create_link: can_write && machine::policy_denies(app, id, "remoteClients").is_none(),
        approval_required: server::settings(app, id).require_connect_device_approval,
    })
}
