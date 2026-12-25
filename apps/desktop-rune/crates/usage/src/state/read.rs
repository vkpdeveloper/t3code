//! Reading the figures from the servers, and putting together what the views draw.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, RpcError};
use t3_prefs::now_ms;
use t3_prefs::server;

use super::{Allowances, Fault, LimitsRead, Shown, Status, Usage};
use crate::limits::{self, Machine};
use crate::merge::{self, Merged, Reported};
use crate::pools;
use crate::window::Window;
use crate::wire::{Provider, Summary};

/// How long an answer is shown without asking again.
pub(super) const FRESH: i64 = 2 * 60_000;
const LIMITS_REST: i64 = 5 * 60_000;

/// Asks for what is missing or old, and puts the page's figures together again.
pub(super) fn follow(app: &mut App) {
    let now = now_ms();
    let usage = app.get::<Usage>();
    let window = usage.window.input().to_string();
    let due: Vec<EnvironmentId> = usage
        .connected
        .iter()
        .filter(|&environment| {
            let reading = usage.readings.get(environment).and_then(|r| r.get(&window));
            app.environments.contains_key(environment)
                && server::is_loaded(app, environment)
                && reading.is_none_or(|r| r.pending.is_none() && now - r.read > FRESH)
        })
        .cloned()
        .collect();
    for environment in due {
        read(app, &environment, false);
    }
    if app.get::<Usage>().showing_limits() {
        refresh_limits(app, true);
    }
    derive(app);
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    /// What the server has at hand.
    Provisional,
    Read,
    /// Waits for the sources that take long.
    Settle,
}

fn read(app: &mut App, environment: &EnvironmentId, forced: bool) {
    let usage = app.get_mut::<Usage>();
    let window = usage.window.input();
    let reading = usage.reading(environment, &window.to_string());
    let first = reading.summary.is_none();
    let step = if first && !forced { Step::Provisional } else { Step::Read };
    ask(app, environment, window, step, forced);
}

fn ask(app: &mut App, environment: &EnvironmentId, window: Value, step: Step, forced: bool) {
    let key = window.to_string();
    let mut input = window.clone();
    if let Some(filter) = &server::settings(app, environment).usage_model_filter {
        input["modelFilter"] = filter.clone();
    }
    let usage = app.get_mut::<Usage>();
    usage.requests += 1;
    let request = usage.requests;
    let reading = usage.reading(environment, &key);
    reading.pending = Some(request);
    let revision = reading.summary.as_ref().and_then(|summary| summary.revision.clone());
    match step {
        Step::Provisional => input["provisional"] = true.into(),
        Step::Read => {}
        Step::Settle => input["awaitRefresh"] = true.into(),
    }
    if step != Step::Provisional {
        if !forced {
            input["maxStaleMs"] = 60_000.into();
        }
        if let Some(revision) = revision {
            input["ifRevision"] = revision.into();
        }
    }
    let to = environment.clone();
    app.call(environment, "server.getUsageSummary", input, move |app, tx, result| {
        answered(app, &to, window, request, step, forced, result);
        tx.animated();
    });
}

fn answered(
    app: &mut App,
    environment: &EnvironmentId,
    window: Value,
    request: u64,
    step: Step,
    forced: bool,
    result: Result<Value, RpcError>,
) {
    let usage = app.get_mut::<Usage>();
    let reading = usage.reading(environment, &window.to_string());
    if reading.pending != Some(request) {
        return;
    }
    let summary = result.map(|reply| serde_json::from_value::<Summary>(reply).ok());
    let next = match summary {
        Ok(Some(summary)) => {
            let summary = summary.hydrated(reading.summary.as_deref());
            let settled = summary.settled();
            reading.summary = Some(Arc::new(summary));
            reading.fault = None;
            match step {
                _ if settled => None,
                Step::Provisional => Some(Step::Read),
                Step::Read => Some(Step::Settle),
                Step::Settle => None,
            }
        }
        // Only the full reading decides that there is nothing to show.
        Ok(None) | Err(_) if step == Step::Provisional => Some(Step::Read),
        // The figures so far are good, just not the latest.
        Ok(None) | Err(_) if step == Step::Settle => None,
        Err(RpcError::Disconnected(_)) => None,
        failed => {
            let denied = failed.is_err_and(|why| match &why {
                RpcError::Failed(why) => why["_tag"]
                    .as_str()
                    .is_some_and(|tag| tag.contains("Authorization") || tag.contains("Scope")),
                _ => false,
            });
            reading.fault = Some(if denied { Fault::Denied } else { Fault::Failed });
            None
        }
    };
    match next {
        Some(step) => ask(app, environment, window, step, forced),
        None => {
            reading.pending = None;
            reading.read = now_ms();
            usage.refreshing.remove(environment);
        }
    }
    derive(app);
}

/// Works out everything the views draw from what has been read.
pub(super) fn derive(app: &mut App) {
    let usage = app.get::<Usage>();
    let window = usage.window.input().to_string();
    let mut statuses: Vec<Status> = app
        .environments
        .iter()
        .map(|(environment, known)| {
            let connected = usage.connected.contains(environment);
            let reading = usage.readings.get(environment).and_then(|r| r.get(&window));
            let summary = reading.and_then(|reading| reading.summary.clone());
            let offline = !connected && summary.is_none();
            Status {
                environment: environment.clone(),
                label: known.label.clone(),
                connected,
                pending: connected && reading.is_none_or(|reading| reading.pending.is_some()),
                fault: if offline { Some(Fault::Offline) } else { reading.and_then(|r| r.fault) },
                summary,
            }
        })
        .collect();
    statuses.sort_by_cached_key(|s| (s.label.to_lowercase(), s.environment.clone()));

    let hidden = &usage.choices.hidden_providers;
    let selected: Vec<Status> =
        statuses.iter().filter(|s| usage.is_selected(&s.environment)).cloned().collect();
    let answered = selected.iter().any(|status| status.summary.is_some());
    let waiting = selected.iter().any(|status| status.summary.is_none() && status.fault.is_none());
    let shown = if answered || !waiting {
        Some(Rc::new(Shown {
            periods: Rc::new(usage.window.periods()),
            window: usage.window.clone(),
            merged: merged(&selected, |provider, _| !hidden.contains(&provider)),
            environments: selected,
            selection: usage.selection.clone(),
            hidden: hidden.clone(),
        }))
    } else {
        let same = |shown: &&Rc<Shown>| {
            shown.selection == usage.selection
                && shown.hidden == *hidden
                && shown.environments.iter().any(|status| status.summary.is_some())
        };
        usage.shown.as_ref().filter(same).cloned()
    };
    let allowances = allowances(app, usage, hidden);
    let usage = app.get_mut::<Usage>();
    (usage.statuses, usage.shown, usage.allowances) = (statuses, shown, Rc::new(allowances));
    let usage = app.get::<Usage>();
    let known = !usage.connected.is_empty()
        && usage.connected.iter().all(|environment| server::is_loaded(app, environment));
    if known {
        app.get_mut::<Usage>().settle_metric();
    }
}

/// Adds up the environments that answered, counting only what `keep` says.
pub fn merged(statuses: &[Status], keep: impl Fn(Provider, &str) -> bool) -> Merged {
    let kept: Vec<(&Status, Summary)> = statuses
        .iter()
        .filter_map(|status| {
            let mut summary = Summary::clone(status.summary.as_ref()?);
            summary.buckets.retain(|bucket| keep(bucket.provider, &bucket.model));
            Some((status, summary))
        })
        .collect();
    merge::merge(
        kept.iter()
            .map(|(status, summary)| Reported {
                environment: &status.environment,
                label: &status.label,
                summary,
            })
            .collect(),
    )
}

fn allowances(app: &App, usage: &Usage, hidden: &BTreeSet<Provider>) -> Allowances {
    let is_hidden = |driver: &str| hidden.iter().any(|provider| provider.driver() == driver);
    let mut machines: Vec<Machine> = app
        .environments
        .keys()
        .filter(|id| usage.is_selected(id) && server::is_loaded(app, id))
        .map(|id| Machine::read(app, id))
        .collect();
    machines.sort_by_cached_key(|m| (m.label.to_lowercase(), m.environment.clone()));
    for machine in &mut machines {
        machine.logins.retain(|login| !is_hidden(&login.driver));
        machine.sources.retain_mut(|source| {
            let before = source.accounts.len();
            source.accounts.retain(|account| !is_hidden(&account.driver));
            before == 0 || !source.accounts.is_empty()
        });
    }
    let pools = pools::pools(limits::accounts(&machines), usage.now);
    Allowances { pools, sources: limits::web_sources(&machines), machines }
}

pub fn refresh(app: &mut App, tx: &mut Tx) {
    if app.get::<Usage>().is_refreshing() {
        return;
    }
    if app.get::<Usage>().showing_limits() {
        refresh_limits(app, false);
        tx.animated();
        return;
    }
    let usage = app.get_mut::<Usage>();
    usage.window = Window::new(usage.choices.window_days, now_ms());
    let environments: Vec<EnvironmentId> = usage
        .selected()
        .filter(|status| status.connected && status.fault != Some(Fault::Denied))
        .map(|status| status.environment.clone())
        .collect();
    usage.refreshing.extend(environments.iter().cloned());
    for environment in environments {
        let to = environment.clone();
        // New rates first, as the figures are worked out from them. Old ones do if that fails.
        app.call(&environment, "server.refreshUsageRates", json!({}), move |app, tx, _| {
            if app.get::<Usage>().connected.contains(&to) {
                read(app, &to, true);
                derive(app);
            }
            tx.animated();
        });
    }
    derive(app);
    tx.animated();
}

fn refresh_limits(app: &mut App, automatic: bool) {
    let now = now_ms();
    let ready: Vec<EnvironmentId> = {
        let usage = app.get::<Usage>();
        let ready = usage.connected.iter().filter(|&environment| {
            let rests = usage.limits_rest.get(environment).is_some_and(|until| now < *until);
            usage.is_selected(environment)
                && server::is_loaded(app, environment)
                && !(automatic && rests)
        });
        ready.cloned().collect()
    };
    for environment in ready {
        let reads = &mut app.get_mut::<Usage>().limits_reads;
        match reads.get_mut(&environment) {
            Some(read) => read.again |= read.automatic && !automatic,
            None => {
                reads.insert(environment.clone(), LimitsRead { automatic, again: false });
                ask_limits(app, &environment, automatic);
            }
        }
    }
}

fn ask_limits(app: &mut App, environment: &EnvironmentId, automatic: bool) {
    let to = environment.clone();
    let input = json!({ "limitsOnly": true, "fresh": !automatic });
    app.call(environment, "server.refreshProviders", input, move |app, tx, _| {
        let usage = app.get_mut::<Usage>();
        usage.now = now_ms();
        usage.limits_rest.insert(to.clone(), usage.now + LIMITS_REST);
        if usage.limits_reads.remove(&to).is_some_and(|read| read.again) {
            usage.limits_reads.insert(to.clone(), LimitsRead { automatic: false, again: false });
            ask_limits(app, &to, false);
        }
        derive(app);
        tx.animated();
    });
}
