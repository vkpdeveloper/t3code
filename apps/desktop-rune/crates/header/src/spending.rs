//! An open header follows its live turns. A bounded snapshot needs one slice of older history.
use std::collections::HashSet;
use std::fs;
use std::time::Duration;

use serde::Deserialize;
use serde_json::json;
use t3_core::intent::Connected;
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, server};
use t3_store::{DetailChanged, DetailState, Node, ProviderTurn, Store};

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

#[derive(Default)]
struct Open {
    target: Option<ThreadRef>,
    revision: Option<u64>,
    snapshot: Option<u64>,
    earlier: Option<Usage>,
    usage: Usage,
    prices: Breakdown,
}

pub fn register(app: &mut App) {
    app.insert(Catalog::default());
    app.insert_per_window::<Open>();
    app.on::<Connected>(|app, _, _| {
        if app.get::<Catalog>().failed {
            load_rates(app);
        }
    });
    app.on_per_window::<RatesChanged>(|app, _, _| price(app));
    app.on_per_window::<server::ServerSettingsChanged>(|app, _, change| {
        if crate::current(app).is_some_and(|t| t.environment == change.environment) {
            price(app);
        }
    });
    app.on_per_window::<DetailChanged>(|app, _, DetailChanged(target)| {
        if app.get::<Open>().target.as_ref() == Some(target) {
            update(app, target);
        }
    });
}

pub fn show(app: &mut App, target: ThreadRef) {
    *app.get_mut::<Open>() = Open { target: Some(target.clone()), ..Open::default() };
    if app.get::<Catalog>().next <= now_ms() {
        load_rates(app);
    }
    update(app, &target);
}

pub fn hide(app: &mut App, target: &ThreadRef) {
    if app.get::<Open>().target.as_ref() == Some(target) {
        *app.get_mut::<Open>() = Open::default();
    }
}

pub fn get<'a>(app: &'a App, target: &ThreadRef) -> Option<&'a Breakdown> {
    let open = app.get::<Open>();
    (open.target.as_ref() == Some(target)).then_some(&open.prices)
}

fn price(app: &mut App) {
    let open = app.get::<Open>();
    let Some(target) = &open.target else { return };
    let prices =
        open.usage.prices(&app.get::<Catalog>().rates, server::settings(app, &target.environment));
    app.get_mut::<Open>().prices = prices;
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Projection {
    provider_turns: Vec<ProviderTurn>,
    nodes: Vec<Node>,
}

fn update(app: &mut App, target: &ThreadRef) {
    let open = app.get::<Open>();
    let detail = app.get::<Store>().detail(target);
    if detail.is_some_and(|d| matches!(d.state, DetailState::Loading | DetailState::Stale)) {
        return;
    }
    let revision = detail.map_or(0, |d| d.provider_turns_revision);
    if open.revision == Some(revision) {
        return;
    }
    let snapshot = match detail {
        Some(d) if d.state == DetailState::Live => d.bounded_snapshot,
        _ => Some(0),
    };
    if let Some(snapshot) = snapshot
        && open.snapshot != Some(snapshot)
    {
        let Some(handle) = app.handle.clone() else { return };
        let Some(env) = app.environments.get(&target.environment) else { return };
        let window = app.window().cloned();
        let target = target.clone();
        let known: HashSet<_> =
            detail.into_iter().flat_map(|d| &d.provider_turns).map(|t| t.id.clone()).collect();
        let payload = json!({"threadId": target.thread, "fields": ["providerTurns", "nodes"]});
        env.client.call("orchestration.getThreadProjection", payload, move |reply| {
            let Some(mut all) =
                reply.ok().and_then(|v| serde_json::from_value::<Projection>(v).ok())
            else {
                return;
            };
            all.provider_turns.retain(|turn| !known.contains(&turn.id));
            let earlier = Usage::default().with_turns(&all.provider_turns, &all.nodes);
            handle.update(move |app: &mut App, _| {
                app.within(window.as_ref(), |app| {
                    let open = app.get_mut::<Open>();
                    if open.target.as_ref() == Some(&target) && open.snapshot == Some(snapshot) {
                        open.earlier = Some(earlier);
                        open.revision = None;
                        update(app, &target);
                    }
                })
            });
        });
        let open = app.get_mut::<Open>();
        open.snapshot = Some(snapshot);
        open.earlier = None;
        return;
    }
    let mut usage = if snapshot.is_some() {
        let Some(earlier) = &open.earlier else { return };
        earlier.clone()
    } else {
        Usage::default()
    };
    if let Some(detail) = detail {
        usage = usage.with_turns(&detail.provider_turns, &detail.nodes);
    }
    let open = app.get_mut::<Open>();
    open.revision = Some(revision);
    open.usage = usage;
    price(app);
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
