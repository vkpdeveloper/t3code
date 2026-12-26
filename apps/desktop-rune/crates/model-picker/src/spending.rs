//! What the threads on screen cost. A bounded snapshot needs one slice of older history.
use std::collections::{HashMap, HashSet};
use std::fs;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use t3_core::intent::Connected;
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, server};
use t3_store::{DetailChanged, DetailState, Id, Node, ProviderTurn, Store};

use crate::cost::{Breakdown, Rates, Usage, catalog};

const DAY: i64 = 86_400_000;
const RETRY: i64 = 600_000;

#[derive(Default)]
struct Catalog {
    rates: Rates,
    next: i64,
    failed: bool,
}

struct RatesChanged;

/// A side chat has its own composer next to the thread's.
#[derive(Default)]
struct Threads(HashMap<ThreadRef, Open>);

#[derive(Default)]
struct Open {
    /// A composer that moves appears in its new place before it leaves the old one.
    shown: usize,
    revision: Option<u64>,
    snapshot: Option<u64>,
    earlier: Option<History>,
    usage: Usage,
    prices: Breakdown,
}

pub fn register(app: &mut App) {
    app.insert(Catalog::default());
    app.insert_per_window::<Threads>();
    app.on::<Connected>(|app, _, _| {
        if app.get::<Catalog>().failed {
            load_rates(app);
        }
    });
    app.on_per_window::<RatesChanged>(|app, _, _| price(app, |_| true));
    app.on_per_window::<server::ServerSettingsChanged>(|app, _, change| {
        price(app, |target| target.environment == change.environment);
    });
    app.on_per_window::<DetailChanged>(|app, _, DetailChanged(target)| {
        if app.get::<Threads>().0.contains_key(target) {
            update(app, target);
        }
    });
}

pub fn show(app: &mut App, target: ThreadRef) {
    app.get_mut::<Threads>().0.entry(target.clone()).or_default().shown += 1;
    if app.get::<Catalog>().next <= now_ms() {
        load_rates(app);
    }
    update(app, &target);
}

pub fn hide(app: &mut App, target: &ThreadRef) {
    let threads = &mut app.get_mut::<Threads>().0;
    let Some(open) = threads.get_mut(target) else { return };
    open.shown -= 1;
    if open.shown == 0 {
        threads.remove(target);
    }
}

pub fn get<'a>(app: &'a App, target: &ThreadRef) -> Option<&'a Breakdown> {
    app.get::<Threads>().0.get(target).map(|open| &open.prices)
}

fn price(app: &mut App, changed: impl Fn(&ThreadRef) -> bool) {
    let rates = &app.get::<Catalog>().rates;
    let threads = app.get::<Threads>().0.iter().filter(|(target, _)| changed(target));
    let prices: Vec<_> = threads
        .map(|(target, open)| {
            (target.clone(), open.usage.prices(rates, server::settings(app, &target.environment)))
        })
        .collect();
    let threads = &mut app.get_mut::<Threads>().0;
    for (target, prices) in prices {
        if let Some(open) = threads.get_mut(&target) {
            open.prices = prices;
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Projection {
    provider_turns: Vec<ProviderTurn>,
}

struct History {
    usage: Usage,
    counted: HashSet<Id>,
}

impl Projection {
    fn earlier(self, known: &HashSet<Id>) -> History {
        // A turn can finish between requesting the projection and receiving it. Keep only
        // IDs with complete usage so unfinished turns can still contribute when they finish.
        let mut counted = HashSet::new();
        // A field-filtered projection never rebuilds removed steps. Only live turns can
        // contribute speed, since a surviving root alone includes time spent waiting for tools.
        let usage = Usage::default().with_matching_turns(&self.provider_turns, &[], |id| {
            !known.contains(id) && counted.insert(id.clone())
        });
        History { usage, counted }
    }
}

impl History {
    fn with_live(&self, turns: &[ProviderTurn], nodes: &[Node]) -> Usage {
        self.usage.clone().with_matching_turns(turns, nodes, |id| !self.counted.contains(id))
    }
}

impl Open {
    fn needs_history(&self, snapshot: u64, revision: u64) -> bool {
        self.revision != Some(revision) && self.snapshot != Some(snapshot)
    }

    fn received(&mut self, earlier: Option<History>, revision: u64) {
        self.earlier = earlier;
        if self.earlier.is_none() {
            // Retry once the turn data changes, even if it changed during the request.
            self.snapshot = None;
            self.revision = Some(revision);
        } else {
            self.revision = None;
        }
    }
}

fn update(app: &mut App, target: &ThreadRef) {
    let Some(open) = app.get::<Threads>().0.get(target) else { return };
    let detail = app.get::<Store>().detail(target);
    if detail.is_some_and(|d| matches!(d.state, DetailState::Loading | DetailState::Stale)) {
        return;
    }
    let revision = detail.map_or(0, |d| d.provider_turns_revision);
    let snapshot = match detail {
        Some(d) if d.state == DetailState::Live => d.bounded_snapshot,
        _ => Some(0),
    };
    if let Some(snapshot) = snapshot
        && open.needs_history(snapshot, revision)
    {
        let Some(handle) = app.handle.clone() else { return };
        let Some(env) = app.environments.get(&target.environment) else { return };
        let window = app.window().cloned();
        let of = target;
        let target = target.clone();
        let known: HashSet<_> =
            detail.into_iter().flat_map(|d| &d.provider_turns).map(|t| t.id.clone()).collect();
        let payload = json!({"threadId": target.thread, "fields": ["providerTurns"]});
        env.client.call("orchestration.getThreadProjection", payload, move |reply| {
            let earlier = reply
                .ok()
                .and_then(|v| serde_json::from_value::<Projection>(v).ok())
                .map(|all| all.earlier(&known));
            handle.update(move |app: &mut App, _| {
                app.within(window.as_ref(), |app| {
                    let open = app.get_mut::<Threads>().0.get_mut(&target);
                    if let Some(open) = open.filter(|open| open.snapshot == Some(snapshot)) {
                        open.received(earlier, revision);
                        update(app, &target);
                    }
                })
            });
        });
        if let Some(open) = app.get_mut::<Threads>().0.get_mut(of) {
            open.snapshot = Some(snapshot);
            open.earlier = None;
        }
        return;
    }
    if open.revision == Some(revision) {
        return;
    }
    let (turns, nodes) =
        detail.map_or((&[][..], &[][..]), |d| (d.provider_turns.as_slice(), d.nodes.as_slice()));
    let usage = if snapshot.is_some() {
        let Some(earlier) = &open.earlier else { return };
        earlier.with_live(turns, nodes)
    } else {
        Usage::default().with_turns(turns, nodes)
    };
    if let Some(open) = app.get_mut::<Threads>().0.get_mut(target) {
        open.revision = Some(revision);
        open.usage = usage;
    }
    price(app, |it| it == target);
}

fn load_rates(app: &mut App) {
    let Some(handle) = app.handle.clone() else { return };
    let state = app.get_mut::<Catalog>();
    state.next = i64::MAX;
    state.failed = false;
    std::thread::spawn(move || {
        let dir = t3_prefs::state_dir();
        let path = dir.join("model-prices.json");
        let checked = dir.join("model-prices.checked");
        let publish = |rates: Rates| {
            handle.update(move |app: &mut App, tx| {
                app.get_mut::<Catalog>().rates = rates;
                app.emit(tx, RatesChanged);
            });
        };
        let schedule = |next: i64, failed| {
            handle.update(move |app: &mut App, _| {
                let state = app.get_mut::<Catalog>();
                state.next = next;
                state.failed = failed;
                let delay = Duration::from_millis((next - now_ms()).max(0) as u64);
                t3_ui::after(app, delay, move |app, _| {
                    if app.get::<Catalog>().next == next {
                        load_rates(app);
                    }
                });
            });
        };
        if let Ok(bytes) = fs::read(&path)
            && let Ok(rates) = serde_json::from_slice::<Rates>(&bytes)
            && !rates.is_empty()
        {
            publish(rates);
            if let Some(last) =
                fs::read_to_string(&checked).ok().and_then(|s| s.parse::<i64>().ok())
                && (0..DAY).contains(&(now_ms() - last))
            {
                return schedule(last + DAY, false);
            }
        }
        let Some(rates) = download() else { return schedule(now_ms() + RETRY, true) };
        let now = now_ms();
        let _ = fs::create_dir_all(&dir);
        let tmp = path.with_extension("tmp");
        if let Ok(bytes) = serde_json::to_vec(&rates)
            && fs::write(&tmp, bytes).is_ok()
            && fs::rename(tmp, path).is_ok()
        {
            let _ = fs::write(checked, now.to_string());
        }
        publish(rates);
        schedule(now + DAY, false);
    });
}

fn download() -> Option<Rates> {
    let mut response = ureq::get("https://models.dev/api.json")
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .call()
        .ok()?;
    let doc = response.body_mut().with_config().limit(32 << 20).read_json().ok()?;
    let rates = catalog(&doc);
    (!rates.is_empty()).then_some(rates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use t3_prefs::server::ServerSettings;

    #[test]
    fn failed_history_waits_for_a_turn_change_then_retries() {
        let mut open = Open { snapshot: Some(7), ..Open::default() };
        open.received(None, 12);
        assert!(!open.needs_history(7, 12), "do not retry on each text delta");
        assert!(open.needs_history(7, 13), "the next turn should retry");
    }

    #[test]
    fn a_turn_finishing_during_history_load_counts_once() {
        let turn = |id: &str| ProviderTurn {
            id: id.into(),
            model: Some("sample".into()),
            turn_token_usage: Some(json!({
                "usageStatus": "complete", "inputTokens": 1_000_000, "outputTokens": 0,
            })),
            ..ProviderTurn::default()
        };
        let mut pending = turn("pending");
        pending.turn_token_usage = None;
        let projection = Projection {
            provider_turns: vec![turn("old"), turn("recent"), turn("concurrent"), pending],
        };
        let history = projection.earlier(&HashSet::from(["recent".into()]));
        let usage = history.with_live(&[turn("recent"), turn("concurrent")], &[]);
        let rates = serde_json::from_value(json!({"sample":{"input":1,"output":2}})).unwrap();
        let prices = usage.prices(&rates, &ServerSettings::default());
        assert_eq!(prices.total.unwrap().input, 3.);
        let finished =
            history.with_live(&[turn("recent"), turn("concurrent"), turn("pending")], &[]);
        assert_eq!(finished.prices(&rates, &ServerSettings::default()).total.unwrap().input, 4.);
    }
}
