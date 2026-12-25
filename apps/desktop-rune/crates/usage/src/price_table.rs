//! What the edits in the prices dialog mean for each environment, and what is wrong with them.
//! Port of `usagePriceTable.ts` and `usagePriceForm.ts`.

use std::collections::{BTreeMap, HashMap, HashSet};

use t3_core::EnvironmentId;
use t3_prefs::Translator;

/// Input, output, cache read and cache write, in dollars per million tokens. A blank cache rate
/// uses the input rate.
pub type Rates = [Option<f64>; 4];

pub const FIELDS: [&str; 4] = [
    "inputCostPerMillionTokens",
    "outputCostPerMillionTokens",
    "cacheReadCostPerMillionTokens",
    "cacheWriteCostPerMillionTokens",
];
const REQUIRED: usize = 2;

pub fn field_labels(tr: &Translator) -> [String; 4] {
    [
        tr.t_in("input tokens", "Input", &[]),
        tr.t("Output", &[]),
        tr.t("Cache read", &[]),
        tr.t("Cache write", &[]),
    ]
}

pub fn is_optional(field: usize) -> bool {
    field >= REQUIRED
}

/// An environment the prices can apply to. `None` where it has not said.
#[derive(Clone, Debug)]
pub struct Target {
    pub environment: EnvironmentId,
    pub label: String,
    pub prices: Option<BTreeMap<String, Rates>>,
    pub aliases: Option<BTreeMap<String, String>>,
    pub unavailable: Option<String>,
}

impl Target {
    fn price(&self, model: &str) -> Option<&Rates> {
        self.prices.as_ref()?.get(model)
    }

    fn alias(&self, model: &str) -> Option<&str> {
        self.aliases.as_ref()?.get(model).map(String::as_str)
    }

    pub fn customises(&self, model: &str) -> bool {
        self.price(model).is_some() || self.alias(model).is_some()
    }
}

/// An edited row. A rate or alias left `None` keeps what each environment has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub id: String,
    pub model: String,
    pub is_new: bool,
    pub rates: [Option<String>; 4],
    /// Blank removes the mapping.
    pub alias: Option<String>,
    pub removed: bool,
}

fn blank(text: &str) -> bool {
    text.trim().is_empty()
}

impl Draft {
    fn has_rates(&self) -> bool {
        self.rates.iter().flatten().any(|rate| !blank(rate))
    }

    /// A new row with at most a model ID, as "Set price" opens it: not yet tied to a destination.
    pub fn is_model_only(&self) -> bool {
        self.is_new && self.alias.as_deref().is_none_or(blank) && !self.has_rates()
    }

    pub fn is_empty(&self) -> bool {
        self.is_model_only() && blank(&self.model)
    }

    /// Nothing left to save.
    pub fn is_untouched(&self) -> bool {
        !self.is_new && !self.removed && self.alias.is_none() && self.rates == [const { None }; 4]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Issue {
    ModelId,
    SameModel,
    Invalid,
    Mapped,
    Cycle,
    Required(usize),
}

impl Issue {
    /// `on` names the environments it is limited to; empty is every one.
    pub fn message(self, tr: &Translator, on: &[&str]) -> String {
        let target = || ("target", on.join(", ").into());
        match self {
            Self::ModelId => tr.t("Enter a model ID.", &[]),
            Self::SameModel => tr.t("Map to a different model.", &[]),
            Self::Invalid => tr.t("Use non-negative numbers for prices.", &[]),
            Self::Required(field) => {
                let field = ("field", field_labels(tr)[field].clone().into());
                if on.is_empty() {
                    tr.t("{field} is required.", &[field])
                } else {
                    tr.t("{field} is required on {target}.", &[field, target()])
                }
            }
            Self::Cycle if on.is_empty() => tr.t("Model mappings cannot form a cycle.", &[]),
            Self::Cycle => tr.t("Model mappings cannot form a cycle on {target}.", &[target()]),
            Self::Mapped => tr.t(
                "{count, plural, =1 {{target} maps this model. Remove it from \"Apply to\" or clear its mapping first.} other {{target} map this model. Remove them from \"Apply to\" or clear their mappings first.}}",
                &[("count", (on.len() as i64).into()), target()],
            ),
        }
    }
}

/// `None` takes the custom price or mapping away.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Price(String, Option<Rates>),
    Alias(String, Option<String>),
}

#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub issues: Vec<(String, Issue)>,
}

/// `Ok(None)` for a blank rate, `Err` for text that is not a non-negative number.
pub fn parse_rate(text: &str) -> Result<Option<f64>, ()> {
    let raw = text.trim().replacen(',', ".", 1);
    if raw.is_empty() {
        return Ok(None);
    }
    let plain = raw.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    let starts = raw.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let value: f64 = raw.parse().map_err(|_| ())?;
    let digits = raw.split(['e', 'E']).next().unwrap_or_default();
    let vanished = value == 0.0 && digits.contains(|c: char| ('1'..='9').contains(&c));
    if plain && starts && value.is_finite() && !vanished { Ok(Some(value)) } else { Err(()) }
}

/// Whether typing may turn `before` into `after`: towards a number, or by deleting.
pub fn is_rate_edit(before: &str, after: &str) -> bool {
    if towards_number(after.trim()) {
        return true;
    }
    if after.len() >= before.len() {
        return false;
    }
    let same = before.chars().zip(after.chars()).take_while(|(a, b)| a == b);
    let same: usize = same.map(|(c, _)| c.len_utf8()).sum();
    before.ends_with(&after[same..])
}

fn towards_number(text: &str) -> bool {
    let digits = |text: &str| text.chars().all(|c| c.is_ascii_digit());
    let decimal = |text: &str| match text.split_once(['.', ',']) {
        Some((whole, part)) => digits(whole) && digits(part),
        None => digits(text),
    };
    match text.split_once(['e', 'E']) {
        None => decimal(text),
        Some((number, power)) => {
            decimal(number)
                && number.contains(|c: char| c.is_ascii_digit())
                && digits(power.strip_prefix(['+', '-']).unwrap_or(power))
        }
    }
}

fn written(rates: Option<&Rates>, field: usize) -> String {
    rates.and_then(|rates| rates[field]).map_or_else(String::new, |rate| rate.to_string())
}

pub struct Cell {
    pub value: String,
    pub placeholder: String,
    /// One saved value for every environment, which typing it again restores.
    pub settled: bool,
}

/// One value when every environment agrees, else why there is none.
fn cell<T: PartialEq>(
    tr: &Translator,
    targets: &[&Target],
    known: impl Fn(&Target) -> bool,
    value: impl Fn(&Target) -> T,
) -> Result<Option<T>, Cell> {
    let unsettled =
        |why: &str| Cell { value: String::new(), placeholder: tr.t(why, &[]), settled: false };
    if targets.iter().any(|target| !known(target)) {
        return Err(unsettled("Unavailable"));
    }
    let mut values = targets.iter().map(|target| value(target));
    let first = values.next();
    if values.any(|value| Some(&value) != first.as_ref()) {
        return Err(unsettled("Mixed"));
    }
    Ok(first)
}

pub fn alias_cell(tr: &Translator, targets: &[&Target], model: &str) -> Cell {
    let alias = |target: &Target| target.alias(model).unwrap_or_default().to_owned();
    match cell(tr, targets, |target| target.aliases.is_some(), alias) {
        Ok(value) => {
            Cell { value: value.unwrap_or_default(), placeholder: tr.t("None", &[]), settled: true }
        }
        Err(cell) => cell,
    }
}

pub fn rate_cell(tr: &Translator, targets: &[&Target], model: &str, field: usize) -> Cell {
    let rate = |target: &Target| target.price(model).map(|rates| written(Some(rates), field));
    match cell(tr, targets, |target| target.prices.is_some(), rate) {
        Ok(value) => {
            let value = value.flatten();
            let placeholder = match value {
                None => tr.t("Automatic", &[]),
                Some(_) if is_optional(field) => tr.t("Input rate", &[]),
                Some(_) => "0.00".to_owned(),
            };
            Cell { value: value.unwrap_or_default(), placeholder, settled: true }
        }
        Err(cell) => cell,
    }
}

/// What saving `drafts` changes on `target`, and which of them it cannot take.
pub fn plan(target: &Target, drafts: &[Draft]) -> Plan {
    let mut plan = Plan::default();
    for draft in drafts.iter().filter(|draft| !draft.is_empty()) {
        if let Err(issue) = plan_row(target, draft, &mut plan.changes) {
            plan.issues.push((draft.id.clone(), issue));
        }
    }
    // Checked on the final mappings, so clearing one and reversing it in one save stays valid.
    let mut aliases = target.aliases.clone().unwrap_or_default();
    for change in &plan.changes {
        match change {
            Change::Alias(model, Some(alias)) => {
                aliases.insert(model.clone(), alias.clone());
            }
            Change::Alias(model, None) => {
                aliases.remove(model);
            }
            Change::Price(..) => {}
        }
    }
    for draft in drafts {
        if draft.removed || plan.issues.iter().any(|(id, _)| *id == draft.id) {
            continue;
        }
        let mut seen = HashSet::new();
        let mut model = draft.model.trim();
        while let Some(next) = aliases.get(model) {
            if !seen.insert(model) {
                plan.issues.push((draft.id.clone(), Issue::Cycle));
                break;
            }
            model = next;
        }
    }
    plan
}

fn plan_row(target: &Target, draft: &Draft, changes: &mut Vec<Change>) -> Result<(), Issue> {
    let model = draft.model.trim();
    let (price, mapped) = (target.price(model), target.alias(model));
    let named = || model.to_owned();
    if draft.removed {
        changes.extend(price.map(|_| Change::Price(named(), None)));
        changes.extend(mapped.map(|_| Change::Alias(named(), None)));
        return Ok(());
    }
    let alias = draft.alias.as_deref().or(mapped).unwrap_or_default().trim();
    if !alias.is_empty() {
        return match () {
            () if draft.alias.is_none() && draft.has_rates() => Err(Issue::Mapped),
            () if model.is_empty() => Err(Issue::ModelId),
            () if alias == model => Err(Issue::SameModel),
            () => {
                if Some(alias) != mapped {
                    changes.push(Change::Alias(named(), Some(alias.to_owned())));
                }
                changes.extend(price.map(|_| Change::Price(named(), None)));
                Ok(())
            }
        };
    }
    changes.extend(mapped.map(|_| Change::Alias(named(), None)));
    if (mapped.is_some() || !draft.is_new) && price.is_none() && !draft.has_rates() {
        return Ok(());
    }
    if model.is_empty() {
        return Err(Issue::ModelId);
    }
    let texts: [String; 4] = std::array::from_fn(|field| {
        draft.rates[field].clone().unwrap_or_else(|| written(price, field))
    });
    let mut rates = [None; 4];
    for (rate, text) in rates.iter_mut().zip(&texts) {
        // A typed non-number is reported even while another price is blank.
        *rate = parse_rate(text).map_err(|()| Issue::Invalid)?;
    }
    if let Some(missing) = (0..REQUIRED).find(|&field| rates[field].is_none()) {
        return Err(Issue::Required(missing));
    }
    if price != Some(&rates) {
        changes.push(Change::Price(named(), Some(rates)));
    }
    Ok(())
}

pub struct RowError {
    pub message: String,
    /// Only required prices are missing, as while the row is still being filled in.
    pub incomplete: bool,
}

/// One message per row that covers every environment it cannot be saved on.
pub fn row_errors(
    tr: &Translator,
    targets: &[&Target],
    drafts: &[Draft],
) -> HashMap<String, RowError> {
    let checked = targets.iter().filter(|t| t.unavailable.is_none() && t.prices.is_some());
    let checked: Vec<&&Target> = checked.collect();
    let mut found: BTreeMap<String, Vec<(Issue, Vec<&str>)>> = BTreeMap::new();
    for target in &checked {
        for (id, issue) in plan(target, drafts).issues {
            let issues = found.entry(id).or_default();
            match issues.iter_mut().find(|(known, _)| *known == issue) {
                Some((_, on)) => on.push(&target.label),
                None => issues.push((issue, vec![&target.label])),
            }
        }
    }
    let message = |(issue, on): &(Issue, Vec<&str>)| {
        // A mapping lives on specific environments, so its message always says which.
        let everywhere = *issue != Issue::Mapped && on.len() == checked.len();
        issue.message(tr, if everywhere { &[] } else { on })
    };
    let row = |(id, issues): (String, Vec<(Issue, Vec<&str>)>)| {
        let incomplete = issues.iter().all(|(issue, _)| matches!(issue, Issue::Required(_)));
        let messages: Vec<String> = issues.iter().map(message).collect();
        (id, RowError { message: messages.join(" "), incomplete })
    };
    found.into_iter().map(row).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(prices: &[(&str, Rates)], aliases: &[(&str, &str)]) -> Target {
        Target {
            environment: "a".into(),
            label: "Laptop".into(),
            prices: Some(prices.iter().map(|(m, r)| ((*m).to_owned(), *r)).collect()),
            aliases: Some(
                aliases.iter().map(|(m, a)| ((*m).to_owned(), (*a).to_owned())).collect(),
            ),
            unavailable: None,
        }
    }

    fn draft(model: &str, rates: [Option<&str>; 4], alias: Option<&str>) -> Draft {
        Draft {
            id: model.to_owned(),
            model: model.to_owned(),
            rates: rates.map(|rate| rate.map(str::to_owned)),
            alias: alias.map(str::to_owned),
            ..Draft::default()
        }
    }

    #[test]
    fn rates_are_read_as_people_write_them() {
        assert_eq!(parse_rate("  "), Ok(None));
        assert_eq!(parse_rate("1,25"), Ok(Some(1.25)));
        assert_eq!(parse_rate(".5"), Ok(Some(0.5)));
        assert_eq!(parse_rate("2e-3"), Ok(Some(0.002)));
        for wrong in ["-1", "1.2.3", "inf", "nan", "1e-999", "+1", "1e"] {
            assert_eq!(parse_rate(wrong), Err(()), "{wrong}");
        }
    }

    #[test]
    fn typing_moves_towards_a_number_or_deletes() {
        assert!(is_rate_edit("", "1."));
        assert!(is_rate_edit("1", "1e-"));
        assert!(!is_rate_edit("1", "1x"));
        assert!(!is_rate_edit("", "e"));
        assert!(is_rate_edit("1x2", "1x"));
        assert!(is_rate_edit("abc", "c"));
        assert!(!is_rate_edit("12x", "9x"));
    }

    #[test]
    fn only_real_changes_are_saved() {
        let on = target(&[("opus", [Some(5.0), Some(25.0), None, None])], &[("old", "opus")]);
        let same = draft("opus", [Some("5.0"), None, None, None], None);
        assert_eq!(plan(&on, &[same]).changes, []);
        let cheaper = draft("opus", [None, Some("20"), None, Some("0")], None);
        assert_eq!(
            plan(&on, &[cheaper]).changes,
            [Change::Price("opus".into(), Some([Some(5.0), Some(20.0), None, Some(0.0)]))]
        );
        let mapped = draft("opus", [const { None }; 4], Some("sonnet"));
        assert_eq!(
            plan(&on, &[mapped]).changes,
            [
                Change::Alias("opus".into(), Some("sonnet".into())),
                Change::Price("opus".into(), None),
            ]
        );
    }

    #[test]
    fn what_cannot_be_saved_is_said() {
        let on = target(&[], &[("old", "opus")]);
        let issue = |draft: Draft| plan(&on, &[draft]).issues.first().map(|(_, issue)| *issue);
        assert_eq!(
            issue(draft("x", [Some("1"), None, None, None], None)),
            Some(Issue::Required(1))
        );
        assert_eq!(issue(draft("x", [Some("1.."), None, None, None], None)), Some(Issue::Invalid));
        assert_eq!(issue(draft("x", [const { None }; 4], Some("x"))), Some(Issue::SameModel));
        assert_eq!(issue(draft("old", [Some("1"), None, None, None], None)), Some(Issue::Mapped));
        assert_eq!(issue(draft("opus", [const { None }; 4], Some("old"))), Some(Issue::Cycle));
        let reversed = [
            draft("old", [const { None }; 4], Some("")),
            draft("opus", [const { None }; 4], Some("old")),
        ];
        assert!(plan(&on, &reversed).issues.is_empty());
    }
}
