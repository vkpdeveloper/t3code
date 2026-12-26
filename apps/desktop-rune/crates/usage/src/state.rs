//! What the page is showing.

mod read;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::server::{self, ProvidersChanged, ServerConfigChanged, ServerSettingsChanged};
use t3_prefs::{now_ms, ui_state};

use crate::chart::Hover;
use crate::limits::Machine;
use crate::merge::Merged;
use crate::meter::Meter;
use crate::pools::Pool;
use crate::prices::Prices;
use crate::window::Window;
use crate::wire::{LimitSource, Provider, Summary};

use read::{FRESH, derive, follow};
pub use read::{merged, refresh};

pub const PAGE: Route = Route::Page("usage");
const STORED: &str = "usagePage";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Metric {
    Cost,
    Tokens,
    #[default]
    Limits,
}

/// The past 24 hours, or that many days.
pub const PERIODS: [u32; 4] = [1, 7, 30, 90];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Choices {
    pub metric: Metric,
    pub window_days: u32,
    pub hidden_providers: BTreeSet<Provider>,
}

impl Default for Choices {
    fn default() -> Self {
        Self { metric: Metric::Limits, window_days: 30, hidden_providers: BTreeSet::new() }
    }
}

/// The environments the page is about; `None` is all of them.
pub type Selection = Option<BTreeSet<EnvironmentId>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Offline,
    Denied,
    Failed,
}

/// One environment's answer for one window.
#[derive(Default)]
struct Reading {
    summary: Option<Arc<Summary>>,
    fault: Option<Fault>,
    /// The request whose reply counts. Replies to earlier ones are dropped.
    pending: Option<u64>,
    read: i64,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub environment: EnvironmentId,
    pub label: String,
    pub connected: bool,
    pub pending: bool,
    pub fault: Option<Fault>,
    pub summary: Option<Arc<Summary>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    Inactive,
    Loading,
    Stale,
    Partway(BTreeSet<Provider>),
    Ready,
}

impl Status {
    pub fn progress(&self, refreshing: bool) -> Progress {
        if !self.connected || self.fault.is_some() {
            return Progress::Inactive;
        }
        let Some(summary) = &self.summary else { return Progress::Loading };
        if refreshing {
            return Progress::Stale;
        }
        if !self.pending {
            return Progress::Ready;
        }
        let reading = summary.sources.iter().filter(|source| source.refreshing);
        let reading: BTreeSet<Provider> = reading.map(|s| s.fingerprint.provider).collect();
        if reading.is_empty() { Progress::Stale } else { Progress::Partway(reading) }
    }
}

/// The figures on screen, which stay those of the last window until the next one is read.
pub struct Shown {
    pub window: Window,
    pub periods: Rc<Vec<String>>,
    pub merged: Merged,
    pub environments: Vec<Status>,
    selection: Selection,
    hidden: BTreeSet<Provider>,
}

/// Which figures are still being read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waiting {
    pub everything: bool,
    pub providers: BTreeSet<Provider>,
}

impl Waiting {
    pub fn any(&self) -> bool {
        self.everything || !self.providers.is_empty()
    }

    pub fn on(&self, provider: Provider) -> bool {
        self.everything || self.providers.contains(&provider)
    }
}

#[derive(Default)]
pub struct Allowances {
    pub machines: Vec<Machine>,
    pub pools: Vec<Pool>,
    pub sources: Vec<(String, LimitSource)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Breakdown {
    #[default]
    Model,
    Time,
}

/// A limits refresh under way.
struct LimitsRead {
    automatic: bool,
    /// Asked for by hand meanwhile, which has the agents read again.
    again: bool,
}

/// The question whether this app may read an agent's records.
#[derive(Clone, Debug, PartialEq)]
pub struct AccessPrompt {
    pub environment: EnvironmentId,
    pub label: String,
    pub instance: String,
    pub driver: String,
}

impl AccessPrompt {
    pub fn key(&self) -> String {
        format!("{}:{}", self.environment, self.instance)
    }
}

pub struct Usage {
    pub choices: Choices,
    /// What the page shows: [`Choices::metric`], or the cost when no provider reports limits.
    pub metric: Metric,
    /// The page opened on limits before it was known whether there are any.
    unsure: bool,
    pub selection: Selection,
    pub window: Window,
    pub connected: HashSet<EnvironmentId>,
    readings: HashMap<EnvironmentId, HashMap<String, Reading>>,
    requests: u64,
    /// Environments a refresh by hand still waits for.
    pub refreshing: HashSet<EnvironmentId>,
    /// Every environment and what it answered for [`Usage::window`].
    pub statuses: Vec<Status>,
    pub shown: Option<Rc<Shown>>,
    pub allowances: Rc<Allowances>,
    /// The time the limits are shown as of, so clocks do not move on their own.
    pub now: i64,
    limits_reads: HashMap<EnvironmentId, LimitsRead>,
    limits_rest: HashMap<EnvironmentId, i64>,
    /// What decides the figures in each server's settings, to notice when it changes.
    rules: HashMap<EnvironmentId, Value>,
    pub open: bool,
    pub breakdown: Breakdown,
    /// The model whose dialog is open. It stays while the dialog closes.
    pub model: Option<(Provider, String)>,
    pub hover: Option<Hover>,
    /// Charts that have been on screen for a frame, and so show their figures.
    pub drawn: HashSet<&'static str>,
    pub redeems: HashMap<String, Redemption>,
    pub declined: HashSet<String>,
    pub saving_access: bool,
    /// Answers still being saved, and what went wrong with one.
    pub access_saves: usize,
    pub access_failure: Option<String>,
    /// Agents the access dialog asks about when opened from outside the page.
    pub asked: Vec<AccessPrompt>,
    /// Accounts whose address is shown in full.
    pub revealed: HashSet<String>,
    /// Groups of the small meter folded away, or opened, by hand.
    pub folded: HashMap<String, bool>,
    pub prices: Prices,
    pub meters: RefCell<HashMap<String, Option<Rc<Meter>>>>,
}

/// Where using a banked reset stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Redemption {
    Using,
    Done(String),
}

impl Usage {
    pub fn new(choices: Choices) -> Self {
        let now = now_ms();
        Self {
            window: Window::new(choices.window_days, now),
            metric: choices.metric,
            unsure: false,
            choices,
            selection: None,
            connected: HashSet::new(),
            readings: HashMap::new(),
            requests: 0,
            refreshing: HashSet::new(),
            statuses: Vec::new(),
            shown: None,
            allowances: Rc::default(),
            now,
            limits_reads: HashMap::new(),
            limits_rest: HashMap::new(),
            rules: HashMap::new(),
            open: false,
            breakdown: Breakdown::default(),
            model: None,
            hover: None,
            drawn: HashSet::new(),
            redeems: HashMap::new(),
            declined: HashSet::new(),
            saving_access: false,
            access_saves: 0,
            access_failure: None,
            asked: Vec::new(),
            revealed: HashSet::new(),
            folded: HashMap::new(),
            prices: Prices::default(),
            meters: RefCell::default(),
        }
    }

    pub fn is_selected(&self, environment: &str) -> bool {
        self.selection.as_ref().is_none_or(|chosen| chosen.contains(environment))
    }

    pub fn selected(&self) -> impl Iterator<Item = &Status> {
        self.statuses.iter().filter(|status| self.is_selected(&status.environment))
    }

    pub fn showing_limits(&self) -> bool {
        self.metric == Metric::Limits
    }

    /// Once it is known which providers report limits. Limits that arrive later do not turn the
    /// page over again.
    fn settle_metric(&mut self) {
        let none = self.allowances.pools.is_empty() && self.allowances.sources.is_empty();
        if std::mem::take(&mut self.unsure) && none {
            self.metric = Metric::Cost;
        }
    }

    pub fn is_refreshing(&self) -> bool {
        if self.showing_limits() {
            self.limits_reads.values().any(|read| !read.automatic || read.again)
        } else {
            !self.refreshing.is_empty()
        }
    }

    /// Whether the figures on screen are of an earlier window.
    pub fn showing_kept(&self) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.window != self.window)
    }

    pub fn waiting(&self) -> Waiting {
        if self.showing_kept() {
            return Waiting { everything: true, providers: BTreeSet::new() };
        }
        let mut waiting = Waiting::default();
        for status in self.selected() {
            match status.progress(!self.refreshing.is_empty()) {
                Progress::Loading | Progress::Stale => waiting.everything = true,
                Progress::Partway(providers) => waiting.providers.extend(providers),
                Progress::Inactive | Progress::Ready => {}
            }
        }
        waiting.providers.retain(|provider| !self.choices.hidden_providers.contains(provider));
        waiting
    }

    fn reading(&mut self, environment: &EnvironmentId, window: &str) -> &mut Reading {
        let windows = self.readings.entry(environment.clone()).or_default();
        windows.entry(window.to_owned()).or_default()
    }
}

pub fn register(app: &mut App) {
    let choices: Choices = ui_state::get(app, STORED).unwrap_or_default();
    let known = PERIODS.contains(&choices.window_days);
    let window_days = if known { choices.window_days } else { 30 };
    let folded = ui_state::get(app, crate::meter_view::FOLDED).unwrap_or_default();
    app.insert(Usage { folded, ..Usage::new(Choices { window_days, ..choices }) });
    app.on::<Connected>(|app, tx, Connected(environment)| {
        app.get_mut::<Usage>().connected.insert(environment.clone());
        catch_up(app, tx);
    });
    app.on::<Disconnected>(|app, tx, Disconnected(environment)| {
        let usage = app.get_mut::<Usage>();
        usage.connected.remove(environment);
        usage.refreshing.remove(environment);
        usage.limits_reads.remove(environment);
        for reading in usage.readings.get_mut(environment).into_iter().flat_map(|r| r.values_mut())
        {
            reading.pending = None;
        }
        catch_up(app, tx);
    });
    app.on::<ProvidersChanged>(|app, tx, _| catch_up(app, tx));
    app.on::<ServerConfigChanged>(|app, tx, _| catch_up(app, tx));
    app.on::<ServerSettingsChanged>(|app, tx, changed| {
        let environment = &changed.environment;
        let rules = rules(app, environment);
        let usage = app.get_mut::<Usage>();
        let known = usage.rules.insert(environment.clone(), rules.clone());
        if known.is_some_and(|known| known != rules)
            && let Some(readings) = usage.readings.get_mut(environment)
        {
            // Kept on screen until the new figures arrive.
            readings.values_mut().for_each(|reading| (reading.read, reading.pending) = (0, None));
        }
        catch_up(app, tx);
    });
}

/// The settings that change what a server counts, or what it charges for it.
fn rules(app: &App, environment: &str) -> Value {
    let settings = server::settings(app, environment);
    let agents: BTreeMap<&String, Value> = settings
        .provider_instances
        .iter()
        .map(|(id, instance)| (id, json!([instance.enabled, instance.rest.get("usageAccess")])))
        .collect();
    json!([
        settings.usage_price_overrides,
        settings.usage_model_aliases,
        settings.usage_model_filter,
        agents
    ])
}

/// After anything outside the page changed.
fn catch_up(app: &mut App, tx: &mut Tx) {
    let usage = app.get_mut::<Usage>();
    usage.meters.borrow_mut().clear();
    if usage.open {
        follow(app);
    }
    if t3_ui::is_open(app, crate::prices::KEY) {
        crate::prices::fill(app);
    }
    tx.animated();
}

pub fn opened(app: &mut App, tx: &mut Tx) {
    let now = now_ms();
    let usage = app.get_mut::<Usage>();
    usage.open = true;
    usage.now = now;
    usage.metric = usage.choices.metric;
    usage.unsure = usage.showing_limits();
    usage.window = Window::new(usage.choices.window_days, now);
    for readings in usage.readings.values_mut() {
        readings.retain(|_, reading| reading.pending.is_some() || now - reading.read < FRESH);
    }
    follow(app);
    tx.animated();
}

pub fn closed(app: &mut App) {
    let usage = app.get_mut::<Usage>();
    usage.open = false;
    usage.hover = None;
    usage.selection = None;
    usage.redeems.clear();
}

pub fn choose(app: &mut App, change: impl FnOnce(&mut Choices)) {
    let usage = app.get_mut::<Usage>();
    change(&mut usage.choices);
    let choices = usage.choices.clone();
    ui_state::set(app, STORED, &choices);
}

pub fn choose_metric(app: &mut App, tx: &mut Tx, metric: Metric) {
    let usage = app.get_mut::<Usage>();
    usage.hover = None;
    (usage.metric, usage.unsure) = (metric, false);
    if metric == Metric::Limits {
        usage.now = now_ms();
    }
    choose(app, |choices| choices.metric = metric);
    follow(app);
    tx.animated();
}

pub fn choose_period(app: &mut App, tx: &mut Tx, days: u32) {
    let usage = app.get_mut::<Usage>();
    usage.hover = None;
    if usage.choices.window_days == days {
        return;
    }
    usage.window = Window::new(days, now_ms());
    choose(app, |choices| choices.window_days = days);
    follow(app);
    tx.animated();
}

pub fn offered_providers(app: &App) -> Vec<Provider> {
    let copilot = app.get::<Usage>().selected().any(|status| {
        server::providers(app, &status.environment)
            .iter()
            .any(|provider| provider.driver == Provider::Copilot.driver())
    });
    Provider::ALL.into_iter().filter(|p| *p != Provider::Copilot || copilot).collect()
}

/// Shows or hides a provider, or all of them with `None`.
pub fn toggle_provider(app: &mut App, tx: &mut Tx, provider: Option<Provider>) {
    let offered = offered_providers(app);
    choose(app, |choices| {
        let hidden = &mut choices.hidden_providers;
        match provider {
            None if offered.iter().all(|p| !hidden.contains(p)) => hidden.extend(offered),
            None => hidden.retain(|p| !offered.contains(p)),
            Some(provider) if !hidden.remove(&provider) => {
                hidden.insert(provider);
            }
            Some(_) => {}
        }
    });
    derive(app);
    tx.animated();
}

/// Adds or leaves out an environment, or all of them with `None`.
pub fn toggle_environment(app: &mut App, tx: &mut Tx, environment: Option<&EnvironmentId>) {
    let all: BTreeSet<EnvironmentId> = app.environments.keys().cloned().collect();
    let usage = app.get_mut::<Usage>();
    usage.selection = toggled(&usage.selection, all, environment);
    follow(app);
    tx.animated();
}

pub fn toggled(
    selection: &Selection,
    all: BTreeSet<EnvironmentId>,
    environment: Option<&EnvironmentId>,
) -> Selection {
    let Some(environment) = environment else {
        return if selection.is_none() { Some(BTreeSet::new()) } else { None };
    };
    let mut chosen = selection.clone().unwrap_or_else(|| all.clone());
    if !chosen.remove(environment) {
        chosen.insert(environment.clone());
    }
    if chosen.is_superset(&all) { None } else { Some(chosen) }
}

/// Opens the page, or goes back to where it was opened from.
pub fn toggle_page(app: &mut App, tx: &mut Tx) {
    if app.shows(&PAGE) { app.close_modal(tx) } else { app.emit(tx, Navigate(PAGE)) }
}

/// The agents still waiting for an answer. A summary lists who was when its scan began, so it is
/// checked against the settings as they are now.
pub fn access_prompts(app: &App) -> Vec<AccessPrompt> {
    let mut prompts = Vec::new();
    for status in app.get::<Usage>().selected() {
        let environment = &status.environment;
        if !status.connected || !server::is_loaded(app, environment) {
            continue;
        }
        let instances = &server::settings(app, environment).provider_instances;
        for request in status.summary.iter().flat_map(|summary| &summary.access_requests) {
            let instance = instances.get(&request.instance_id);
            let answered = instance.is_some_and(|i| i.rest.contains_key("usageAccess"));
            let enabled = server::provider(app, environment, &request.instance_id)
                .is_some_and(|provider| provider.enabled);
            if !answered && enabled {
                prompts.push(AccessPrompt {
                    environment: environment.clone(),
                    label: status.label.clone(),
                    instance: request.instance_id.clone(),
                    driver: request.driver.clone(),
                });
            }
        }
    }
    prompts
}
