//! Editing what models cost: which environments the edits apply to, and saving them there.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use rune::{TextEdit, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{self, UsagePrice};
use t3_prefs::{t, tr};
use t3_ui::open;

use crate::price_table::{
    Change, Draft, FIELDS, Rates, RowError, Target, alias_cell, is_rate_edit, plan, rate_cell,
    row_errors,
};
use crate::state::{Selection, Usage, toggled};

pub const KEY: &str = "usage-prices";
/// The places of a row's fields: its model, what it maps to, then its rates.
pub const MODEL: usize = 0;
pub const ALIAS: usize = 1;
pub const RATES: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Saving,
    Saved,
    Failed(String),
}

/// A save, until every environment has it.
#[derive(Clone, Debug)]
pub struct Attempt {
    drafts: Vec<Draft>,
    pub destinations: Vec<(EnvironmentId, String, Outcome)>,
}

impl Attempt {
    pub fn is_pending(&self) -> bool {
        self.destinations.iter().any(|(.., outcome)| *outcome == Outcome::Saving)
    }

    pub fn has_failed(&self) -> bool {
        self.destinations.iter().any(|(.., outcome)| matches!(outcome, Outcome::Failed(_)))
    }
}

#[derive(Default)]
pub struct Prices {
    pub selection: Selection,
    drafts: Vec<Draft>,
    pub attempt: Option<Attempt>,
    /// What each field holds, by row and place.
    pub fields: HashMap<(String, usize), TextEdit>,
    /// The row with focus, which is not told off for what is still missing.
    pub editing: Option<String>,
    rows: u64,
}

/// What the dialog draws.
pub struct Sheet {
    pub targets: Vec<Target>,
    pub rows: Vec<Draft>,
    pub errors: HashMap<String, RowError>,
    /// New rows that only name a model: they block saving without a word.
    pub unpriced: BTreeSet<String>,
    pub has_changes: bool,
    /// Edits hold for the environments they were made on.
    pub destination_locked: bool,
}

impl Sheet {
    pub fn selected<'a>(&'a self, selection: &'a Selection) -> Vec<&'a Target> {
        chosen(&self.targets, selection)
    }
}

fn chosen<'a>(targets: &'a [Target], selection: &'a Selection) -> Vec<&'a Target> {
    let is_chosen =
        |target: &&Target| selection.as_ref().is_none_or(|s| s.contains(&target.environment));
    targets.iter().filter(is_chosen).collect()
}

fn rates(price: &UsagePrice) -> Rates {
    let cache = |field: usize| price.rest.get(FIELDS[field]).and_then(Value::as_f64);
    let (input, output) =
        (price.input_cost_per_million_tokens, price.output_cost_per_million_tokens);
    [Some(input), Some(output), cache(2), cache(3)]
}

fn targets(app: &App) -> Vec<Target> {
    let usage = app.get::<Usage>();
    let mut targets: Vec<Target> = app
        .environments
        .iter()
        .map(|(id, environment)| {
            let settings = server::is_loaded(app, id).then(|| server::settings(app, id));
            let maps = server::capability(app, id, "usageModelAliases");
            let prices = settings.map(|settings| {
                let prices = settings.usage_price_overrides.iter();
                prices.map(|(model, price)| (model.clone(), rates(price))).collect()
            });
            Target {
                environment: id.clone(),
                label: environment.label.clone(),
                unavailable: match () {
                    () if !usage.connected.contains(id) => Some(t!(app, "Offline")),
                    () if settings.is_none() => Some(t!(app, "Prices not loaded")),
                    () => match t3_settings_connections::permission(app, id, "settings:write") {
                        None => Some(t!(app, "Checking permissions…")),
                        Some(false) => Some(t!(app, "Read-only access")),
                        Some(true) => None,
                    },
                },
                prices,
                aliases: settings.filter(|_| maps).map(|settings| {
                    let aliases = settings.usage_model_aliases.iter();
                    aliases.map(|(model, alias)| (model.clone(), alias.clone())).collect()
                }),
            }
        })
        .collect();
    targets.sort_by_cached_key(|t| (t.label.to_lowercase(), t.environment.clone()));
    targets
}

fn customised(targets: &[&Target]) -> BTreeSet<String> {
    let models = targets.iter().flat_map(|target| {
        let prices = target.prices.iter().flat_map(BTreeMap::keys);
        prices.chain(target.aliases.iter().flat_map(BTreeMap::keys))
    });
    models.cloned().collect()
}

pub fn sheet(app: &App) -> Sheet {
    let prices = &app.get::<Usage>().prices;
    let targets = targets(app);
    let selected = chosen(&targets, &prices.selection);
    let customised = customised(&selected);
    let new = || prices.drafts.iter().filter(|draft| draft.is_new);
    let is_new = |model: &str| new().any(|draft| draft.model.trim() == model);
    // While saving, a new row stays itself instead of turning into the saved one next to it.
    let saved =
        customised.iter().filter(|model| prices.attempt.is_none() || !is_new(model)).map(|model| {
            let id = format!("model:{model}");
            prices.drafts.iter().find(|draft| draft.id == id).cloned().unwrap_or_else(|| Draft {
                id,
                model: model.clone(),
                ..Draft::default()
            })
        });
    let rows: Vec<Draft> = saved.chain(new().cloned()).collect();
    let staged: Vec<Draft> = prices.drafts.iter().filter(|d| !d.is_empty()).cloned().collect();
    let mut errors = row_errors(&tr(app), &selected, &staged);
    let mut unpriced = BTreeSet::new();
    for draft in staged.iter().filter(|draft| draft.is_new) {
        let model = draft.model.trim();
        let twice = || {
            let twin = |other: &Draft| other.id != draft.id && other.model.trim() == model;
            customised.contains(model) || prices.drafts.iter().any(twin)
        };
        let wrong = match () {
            () if model.is_empty() => t!(app, "Enter a model ID."),
            () if prices.attempt.is_none() && twice() => {
                t!(app, "This model already has a row. Edit its prices there.")
            }
            () => {
                if draft.is_model_only() {
                    unpriced.insert(draft.id.clone());
                }
                continue;
            }
        };
        errors.insert(draft.id.clone(), RowError { message: wrong, incomplete: false });
    }
    let destination_locked = staged.iter().any(|draft| !draft.is_model_only());
    Sheet { rows, errors, unpriced, has_changes: !staged.is_empty(), destination_locked, targets }
}

/// Opens the dialog, with a row for `model` unless it has a price already.
pub fn start(app: &mut App, tx: &mut Tx, model: Option<&str>) {
    let selection = app.get::<Usage>().selection.clone();
    let known = |model: &str| {
        chosen(&targets(app), &selection).iter().any(|target| target.customises(model))
    };
    let drafts = model.filter(|model| !known(model)).map(|model| Draft {
        id: "new:initial".to_owned(),
        model: model.to_owned(),
        is_new: true,
        ..Draft::default()
    });
    app.get_mut::<Usage>().prices =
        Prices { selection, drafts: drafts.into_iter().collect(), ..Prices::default() };
    fill(app);
    open(app, tx, KEY);
}

/// Puts the saved and edited values in the fields, after anything but typing changed them.
pub fn fill(app: &mut App) {
    let translator = tr(app);
    let sheet = sheet(app);
    let prices = &app.get::<Usage>().prices;
    let selected = sheet.selected(&prices.selection);
    let mut wanted = Vec::new();
    for row in &sheet.rows {
        let saved = |text: &Option<String>, saved: String| {
            text.clone().unwrap_or(if row.is_new { String::new() } else { saved })
        };
        wanted.push(((row.id.clone(), MODEL), row.model.clone()));
        let alias = saved(&row.alias, alias_cell(&translator, &selected, &row.model).value);
        wanted.push(((row.id.clone(), ALIAS), alias));
        for (field, rate) in row.rates.iter().enumerate() {
            let rate = saved(rate, rate_cell(&translator, &selected, &row.model, field).value);
            wanted.push(((row.id.clone(), RATES + field), rate));
        }
    }
    let fields = &mut app.get_mut::<Usage>().prices.fields;
    let mut kept = HashMap::new();
    for (key, text) in wanted {
        let mut edit = fields.remove(&key).unwrap_or_default();
        if edit.text != text {
            edit.replace_text(text);
        }
        kept.insert(key, edit);
    }
    *fields = kept;
}

/// Takes in what was typed into a field.
pub fn typed(app: &mut App, tx: &mut Tx, row: &str, place: usize) {
    let translator = tr(app);
    let sheet = sheet(app);
    let Some(mut row) = sheet.rows.iter().find(|known| known.id == row).cloned() else { return };
    let prices = &app.get::<Usage>().prices;
    let selected = sheet.selected(&prices.selection);
    let key = (row.id.clone(), place);
    let Some(text) = prices.fields.get(&key).map(|edit| edit.text.clone()) else { return };
    // Typing a saved value again leaves nothing to save.
    let restores =
        |cell: &crate::price_table::Cell| !row.is_new && cell.settled && text == cell.value;
    match place {
        MODEL => row.model = text,
        ALIAS => {
            if restores(&alias_cell(&translator, &selected, &row.model)) {
                row.alias = None;
                if !text.is_empty() {
                    // The mapping hides the rates, so what was typed there goes too.
                    row.rates = [const { None }; 4];
                }
            } else {
                row.alias = Some(text);
            }
        }
        _ => {
            let cell = rate_cell(&translator, &selected, &row.model, place - RATES);
            let saved = if row.is_new { "" } else { &cell.value };
            let before = row.rates[place - RATES].as_deref().unwrap_or(saved);
            if !is_rate_edit(before, &text) {
                let before = before.to_owned();
                let fields = &mut app.get_mut::<Usage>().prices.fields;
                if let Some(edit) = fields.get_mut(&key) {
                    edit.replace_text(before);
                }
                return;
            }
            row.rates[place - RATES] = (!restores(&cell)).then_some(text);
        }
    }
    put(app, row);
    tx.animated();
}

fn put(app: &mut App, draft: Draft) {
    let prices = &mut app.get_mut::<Usage>().prices;
    prices.attempt = None;
    let known = prices.drafts.iter().position(|known| known.id == draft.id);
    match known {
        Some(at) if draft.is_untouched() => {
            prices.drafts.remove(at);
        }
        Some(at) => prices.drafts[at] = draft,
        None if draft.is_untouched() => {}
        None => prices.drafts.push(draft),
    }
}

pub fn add_row(app: &mut App, tx: &mut Tx) {
    let prices = &mut app.get_mut::<Usage>().prices;
    let id = format!("new:{}", prices.rows);
    prices.rows += 1;
    tx.focus_next_in(id.clone(), false);
    put(app, Draft { id, is_new: true, ..Draft::default() });
    fill(app);
    tx.animated();
}

/// Takes a new row away, or switches a saved one between its price and automatic pricing.
pub fn reset_row(app: &mut App, tx: &mut Tx, mut row: Draft) {
    if row.is_new {
        app.get_mut::<Usage>().prices.drafts.retain(|draft| draft.id != row.id);
    } else {
        row.removed = !row.removed;
        put(app, row);
    }
    fill(app);
    tx.animated();
}

pub fn discard(app: &mut App, tx: &mut Tx) {
    let prices = &mut app.get_mut::<Usage>().prices;
    prices.drafts.clear();
    prices.attempt = None;
    fill(app);
    tx.animated();
}

pub fn choose(app: &mut App, tx: &mut Tx, environment: Option<&EnvironmentId>) {
    let all: BTreeSet<EnvironmentId> = app.environments.keys().cloned().collect();
    let selection = toggled(&app.get::<Usage>().prices.selection, all, environment);
    let targets = targets(app);
    let selected = chosen(&targets, &selection);
    let prices = &mut app.get_mut::<Usage>().prices;
    let known = |model: &str| selected.iter().any(|target| target.customises(model));
    prices.drafts.retain(|draft| !draft.is_model_only() || !known(draft.model.trim()));
    prices.attempt = None;
    prices.selection = selection.clone();
    fill(app);
    tx.animated();
}

/// Saves the edits, or tries again where an earlier save failed.
pub fn save(app: &mut App, tx: &mut Tx) {
    let sheet = sheet(app);
    let translator = tr(app);
    let prices = &app.get::<Usage>().prices;
    let earlier = prices.attempt.clone().filter(Attempt::has_failed);
    if prices.attempt.as_ref().is_some_and(Attempt::is_pending) {
        return;
    }
    let mut attempt = earlier.unwrap_or_else(|| Attempt {
        drafts: prices.drafts.iter().filter(|draft| !draft.is_empty()).cloned().collect(),
        destinations: sheet
            .selected(&prices.selection)
            .iter()
            .map(|t| (t.environment.clone(), t.label.clone(), Outcome::Failed(String::new())))
            .collect(),
    });
    let mut calls = Vec::new();
    for (environment, label, outcome) in &mut attempt.destinations {
        if !matches!(outcome, Outcome::Failed(_)) {
            continue;
        }
        let target = sheet.targets.iter().find(|target| target.environment == *environment);
        let ready = match target {
            None => Err(t!(app, "Environment removed")),
            Some(target) => ready(app, target, &attempt.drafts, |issue| {
                issue.message(&translator, &[label.as_str()])
            }),
        };
        *outcome = match ready {
            Err(why) => Outcome::Failed(why),
            Ok(patch) if patch.is_empty() => Outcome::Saved,
            Ok(patch) => {
                calls.push((environment.clone(), json!({ "patch": patch })));
                Outcome::Saving
            }
        };
    }
    app.get_mut::<Usage>().prices.attempt = Some(attempt);
    settle(app);
    for (environment, payload) in calls {
        let to = environment.clone();
        app.call(&environment, "server.updateSettings", payload, move |app, tx, result| {
            let outcome = match result {
                Ok(_) => Outcome::Saved,
                Err(_) => Outcome::Failed(t!(app, "Could not save. Try again.")),
            };
            let attempt = app.get_mut::<Usage>().prices.attempt.as_mut();
            let mut destinations = attempt.into_iter().flat_map(|a| &mut a.destinations);
            if let Some((.., known)) = destinations.find(|(id, ..)| *id == to) {
                *known = outcome;
            }
            settle(app);
            tx.animated();
        });
    }
    tx.animated();
}

/// Lets go of the edits once every environment has them.
fn settle(app: &mut App) {
    let prices = &mut app.get_mut::<Usage>().prices;
    let done = |attempt: &Attempt| !attempt.is_pending() && !attempt.has_failed();
    if prices.attempt.as_ref().is_some_and(done) {
        prices.drafts.clear();
        fill(app);
    }
}

fn ready(
    app: &App,
    target: &Target,
    drafts: &[Draft],
    say: impl Fn(crate::price_table::Issue) -> String,
) -> Result<Map<String, Value>, String> {
    if let Some(why) = &target.unavailable {
        return Err(why.clone());
    }
    let plan = plan(target, drafts);
    if let Some((_, issue)) = plan.issues.first() {
        return Err(say(*issue));
    }
    let (mut prices, mut aliases) = (Map::new(), Map::new());
    for change in plan.changes {
        match change {
            Change::Price(model, rates) => {
                let price = rates.map(|rates| {
                    let set = FIELDS
                        .iter()
                        .zip(rates)
                        .filter_map(|(field, rate)| Some(((*field).to_owned(), json!(rate?))));
                    Value::Object(set.collect())
                });
                prices.insert(model, price.unwrap_or(Value::Null));
            }
            Change::Alias(model, alias) => {
                aliases.insert(model, json!(alias));
            }
        }
    }
    if !aliases.is_empty() && target.aliases.is_none() {
        return Err(t!(app, "Update server to map models"));
    }
    let mut patch = Map::new();
    for (name, values) in [("usagePriceOverrides", prices), ("usageModelAliases", aliases)] {
        if !values.is_empty() {
            patch.insert(name.to_owned(), Value::Object(values));
        }
    }
    Ok(patch)
}
