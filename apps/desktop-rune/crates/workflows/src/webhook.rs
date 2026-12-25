//! The webhook half of an automation's form: request filters, duplicate and coalesce keys, and the
//! signature check, validated the way the server will.

use rune::TextEdit;
use serde_json::{Map, Value, json};
use t3_prefs::Translator;

use crate::draft::Problem;
use crate::schedule::{Dedupe, Filter, WebhookSchedule};

pub const DEFAULT_PROMPT: &str = "Handle this webhook:\n{{body}}";
const MAX_FILTERS: usize = 16;
const MAX_AGE_MINUTES: i64 = 24 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    Equals,
    NotEquals,
    In,
    StartsWith,
    Exists,
}

impl FilterOp {
    pub const ALL: [Self; 5] =
        [Self::Equals, Self::NotEquals, Self::In, Self::StartsWith, Self::Exists];

    pub fn id(self) -> &'static str {
        match self {
            Self::Equals => "equals",
            Self::NotEquals => "notEquals",
            Self::In => "in",
            Self::StartsWith => "startsWith",
            Self::Exists => "exists",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Equals => "equals",
            Self::NotEquals => "does not equal",
            Self::In => "is one of",
            Self::StartsWith => "starts with",
            Self::Exists => "exists",
        }
    }
}

/// One row of the form. A list is typed with commas, which its values cannot hold.
#[derive(Clone)]
pub struct FilterDraft {
    /// Tells rows apart on screen after one is removed.
    pub id: u64,
    pub path: TextEdit,
    pub op: FilterOp,
    pub value: TextEdit,
}

impl FilterDraft {
    pub fn empty(id: u64) -> Self {
        Self { id, path: TextEdit::new(""), op: FilterOp::Equals, value: TextEdit::new("") }
    }

    fn saved(id: u64, filter: &Filter) -> Self {
        let (path, op, value) = match filter {
            Filter::Equals { path, value } => (path, FilterOp::Equals, value.clone()),
            Filter::NotEquals { path, value } => (path, FilterOp::NotEquals, value.clone()),
            Filter::In { path, value } => (path, FilterOp::In, value.join(", ")),
            Filter::StartsWith { path, value } => (path, FilterOp::StartsWith, value.clone()),
            Filter::Exists { path } => (path, FilterOp::Exists, String::new()),
        };
        Self { id, path: TextEdit::new(path.as_str()), op, value: TextEdit::new(value) }
    }

    fn same(&self, other: &Self) -> bool {
        let value = self.op == FilterOp::Exists || self.value.text == other.value.text;
        self.path.text == other.path.text && self.op == other.op && value
    }
}

#[derive(Clone)]
pub struct WebhookDraft {
    pub signed: bool,
    pub header: TextEdit,
    pub prefix: TextEdit,
    pub base64: bool,
    /// Never filled in: empty keeps the one the server has.
    pub secret: TextEdit,
    pub max_age: TextEdit,
    pub filters: Vec<FilterDraft>,
    pub replay_key: TextEdit,
    pub coalesce_key: TextEdit,
    pub coalesce_window: TextEdit,
    saved_filters: Vec<FilterDraft>,
    saved_dedupe: [String; 3],
}

impl WebhookDraft {
    pub fn new(saved: Option<&WebhookSchedule>) -> Self {
        let none = WebhookSchedule::default();
        let saved = saved.unwrap_or(&none);
        let signature = saved.signature.as_ref();
        let filters: Vec<_> = (0..)
            .zip(saved.filters.iter().flatten())
            .map(|(id, filter)| FilterDraft::saved(id, filter))
            .collect();
        let dedupe = saved.dedupe.clone().unwrap_or_default();
        let saved_dedupe = [
            dedupe.replay_key.unwrap_or_default(),
            dedupe.coalesce_key.unwrap_or_default(),
            dedupe.coalesce_window_seconds.map_or(String::new(), |seconds| seconds.to_string()),
        ];
        let edit = |text: &str| TextEdit::new(text);
        Self {
            signed: signature.is_some(),
            header: edit(signature.map_or("x-hub-signature-256", |s| &s.header)),
            prefix: edit(signature.map_or("sha256=", |s| &s.prefix)),
            base64: signature.is_some_and(|s| s.encoding == "base64"),
            secret: edit(""),
            max_age: edit(
                &saved.max_delivery_age_minutes.map_or(String::new(), |age| age.to_string()),
            ),
            filters: filters.clone(),
            replay_key: edit(&saved_dedupe[0]),
            coalesce_key: edit(&saved_dedupe[1]),
            coalesce_window: edit(&saved_dedupe[2]),
            saved_filters: filters,
            saved_dedupe,
        }
    }

    pub fn add_filter(&mut self) {
        let id = self.filters.iter().chain(&self.saved_filters).map(|row| row.id + 1).max();
        self.filters.push(FilterDraft::empty(id.unwrap_or(0)));
    }

    fn filters_changed(&self) -> bool {
        self.filters.len() != self.saved_filters.len()
            || self.filters.iter().zip(&self.saved_filters).any(|(now, saved)| !saved.same(now))
    }

    fn dedupe_changed(&self) -> bool {
        let now = [&self.replay_key, &self.coalesce_key, &self.coalesce_window];
        now.iter().zip(&self.saved_dedupe).any(|(now, saved)| now.text != *saved)
    }

    /// The schedule to send. Filters and keys the person did not touch are left out, so the server
    /// keeps its own; `whole` sends them all the same, for when it has none to keep.
    pub fn schedule(&self, tr: &Translator, whole: bool) -> Result<Value, Vec<Problem>> {
        let filters = (whole || self.filters_changed())
            .then(|| parse_filters(tr, &self.filters))
            .transpose()
            .map_err(|why| vec![Problem::new(tr.t("Invalid filter", &[]), why)])?;
        let Some(max_age) = parse_max_age(&self.max_age.text) else {
            let why = tr.t(
                "Enter whole minutes from 1 to {max}, or leave it blank.",
                &[("max", MAX_AGE_MINUTES.into())],
            );
            return Err(vec![Problem::new(tr.t("Invalid age limit", &[]), why)]);
        };
        let dedupe = self.dedupe(tr)?;
        let secret = self.secret.text.trim();
        let signature = self.signed.then(|| {
            let mut signature = json!({
                "header": self.header.text.trim(),
                "encoding": if self.base64 { "base64" } else { "hex" },
                "prefix": self.prefix.text,
            });
            if !secret.is_empty() {
                signature["secret"] = secret.into();
            }
            signature
        });
        let mut schedule = Map::new();
        schedule.insert("type".into(), "webhook".into());
        schedule.insert("signature".into(), json!(signature));
        schedule.insert("maxDeliveryAgeMinutes".into(), json!(max_age));
        if whole || self.dedupe_changed() {
            schedule.insert("dedupe".into(), json!(dedupe));
        }
        if let Some(filters) = filters {
            schedule.insert("filters".into(), json!(filters));
        }
        Ok(schedule.into())
    }

    fn dedupe(&self, tr: &Translator) -> Result<Dedupe, Vec<Problem>> {
        let mut problems = Vec::new();
        let mut wrong = |text| {
            problems.push(Problem::new(tr.t("Invalid webhook settings", &[]), tr.t(text, &[])));
        };
        let key = |edit: &TextEdit| Some(edit.text.trim().to_owned()).filter(|key| !key.is_empty());
        let (replay_key, coalesce_key) = (key(&self.replay_key), key(&self.coalesce_key));
        if replay_key.as_deref().is_some_and(|key| !is_template(key)) {
            wrong("Duplicate request key must contain a valid request placeholder.");
        }
        if coalesce_key.as_deref().is_some_and(|key| !is_template(key)) {
            wrong("Coalesce key must contain a valid request placeholder.");
        }
        let window = key(&self.coalesce_window);
        let seconds: Option<i64> = window.as_deref().and_then(|text| text.parse().ok());
        if window.is_some() && !seconds.is_some_and(|seconds| (10..=3600).contains(&seconds)) {
            wrong("Coalesce window must be whole seconds from 10 to 3600.");
        }
        let dedupe = Dedupe { replay_key, coalesce_key, coalesce_window_seconds: seconds };
        if problems.is_empty() { Ok(dedupe) } else { Err(problems) }
    }
}

/// None when the text is no valid limit, `Some(None)` when there is no limit.
fn parse_max_age(text: &str) -> Option<Option<i64>> {
    match text.trim() {
        "" => Some(None),
        text => {
            let minutes = text.parse().ok()?;
            (1..=MAX_AGE_MINUTES).contains(&minutes).then_some(Some(minutes))
        }
    }
}

fn parse_filters(tr: &Translator, rows: &[FilterDraft]) -> Result<Vec<Filter>, String> {
    if rows.len() > MAX_FILTERS {
        return Err(tr.t("Use at most {max} filters.", &[("max", MAX_FILTERS.into())]));
    }
    let parse = |(index, row): (usize, &FilterDraft)| {
        let path = row.path.text.trim().to_owned();
        let value = row.value.text.clone();
        let needs = match row.op {
            FilterOp::Exists => "Filter {number} needs a path under body, headers or query.",
            FilterOp::In => {
                "Filter {number} needs a path under body, headers or query, and at least one value."
            }
            _ => "Filter {number} needs a path under body, headers or query, and a value.",
        };
        let list = || {
            let values = value.split(',').map(str::trim).filter(|value| !value.is_empty());
            values.map(str::to_owned).collect::<Vec<_>>()
        };
        let complete = match row.op {
            FilterOp::Exists => true,
            FilterOp::In => !list().is_empty(),
            _ => !value.trim().is_empty(),
        };
        if !complete || !is_request_path(&path) {
            return Err(tr.t(needs, &[("number", (index + 1).into())]));
        }
        Ok(match row.op {
            FilterOp::Equals => Filter::Equals { path, value },
            FilterOp::NotEquals => Filter::NotEquals { path, value },
            FilterOp::In => Filter::In { path, value: list() },
            FilterOp::StartsWith => Filter::StartsWith { path, value },
            FilterOp::Exists => Filter::Exists { path },
        })
    };
    rows.iter().enumerate().map(parse).collect()
}

/// `body.pull_request.id`, `headers.x-event`, `query`: every part after the first holds text.
fn is_request_path(path: &str) -> bool {
    let mut parts = path.split('.');
    let root = parts.next().unwrap_or_default().trim_end();
    matches!(root, "body" | "headers" | "query") && parts.all(|part| !part.trim().is_empty())
}

/// Text with at least one whole `{{body.id}}` in it, and no half ones.
fn is_template(text: &str) -> bool {
    let mut rest = text;
    let mut found = 0;
    while let Some(start) = rest.find("{{") {
        let Some(length) = rest[start + 2..].find("}}") else {
            return false;
        };
        let name = rest[start + 2..start + 2 + length].trim();
        if rest[..start].contains("}}") || (name != "request" && !is_request_path(name)) {
            return false;
        }
        found += 1;
        rest = &rest[start + length + 4..];
    }
    found > 0 && !rest.contains("}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn english() -> Translator {
        Translator::load("en", Default::default())
    }

    fn row(path: &str, op: FilterOp, value: &str) -> FilterDraft {
        FilterDraft { id: 0, path: TextEdit::new(path), op, value: TextEdit::new(value) }
    }

    fn saved() -> WebhookSchedule {
        serde_json::from_value(json!({
            "signature": { "header": "x-sig", "encoding": "hex", "prefix": "sha256=" },
            "dedupe": { "replayKey": "{{headers.delivery-id}}", "coalesceWindowSeconds": 120 },
            "filters": [
                { "path": "body.action", "op": "equals", "value": "opened" },
                { "path": "body.label", "op": "in", "value": ["bug", "crash"] },
            ],
        }))
        .unwrap()
    }

    #[test]
    fn only_what_changed_is_sent() {
        let tr = english();
        let mut draft = WebhookDraft::new(Some(&saved()));
        let sent = draft.schedule(&tr, false).unwrap();
        assert_eq!(
            sent["signature"],
            json!({ "header": "x-sig", "encoding": "hex", "prefix": "sha256=" })
        );
        assert!(sent.get("filters").is_none() && sent.get("dedupe").is_none());

        draft.secret = TextEdit::new(" new ");
        draft.coalesce_window = TextEdit::new("240");
        draft.filters.pop();
        let sent = draft.schedule(&tr, false).unwrap();
        assert_eq!(sent["signature"]["secret"], "new");
        assert_eq!(
            sent["dedupe"],
            json!({ "replayKey": "{{headers.delivery-id}}", "coalesceWindowSeconds": 240 })
        );
        assert_eq!(
            sent["filters"],
            json!([{ "path": "body.action", "op": "equals", "value": "opened" }])
        );

        let whole = WebhookDraft::new(Some(&saved())).schedule(&tr, true).unwrap();
        assert_eq!(whole["filters"][1]["value"], json!(["bug", "crash"]));
    }

    #[test]
    fn filters_name_the_first_bad_row() {
        let tr = english();
        let rows = [row("body.a", FilterOp::Equals, "1"), row("cookies.a", FilterOp::Exists, "")];
        let why = parse_filters(&tr, &rows).unwrap_err();
        assert_eq!(why, "Filter 2 needs a path under body, headers or query.");
        assert!(parse_filters(&tr, &[row("body.a", FilterOp::In, " , ")]).is_err());
        assert!(parse_filters(&tr, &[row("body..a", FilterOp::Exists, "")]).is_err());
        assert!(parse_filters(&tr, &[row("headers.x-event", FilterOp::Exists, "")]).is_ok());
    }

    #[test]
    fn keys_need_whole_placeholders() {
        for good in ["{{body.id}}", "{{ request }}", "a-{{query.q}}-{{headers.x y}}"] {
            assert!(is_template(good), "{good}");
        }
        for bad in ["body.id", "{{body.id", "{{cookie.id}}", "{{body.id}} }}", "{{body.}}", "{{}}"]
        {
            assert!(!is_template(bad), "{bad}");
        }
    }

    #[test]
    fn limits_are_whole_numbers_in_range() {
        assert_eq!(parse_max_age(" "), Some(None));
        assert_eq!(parse_max_age("1440"), Some(Some(1440)));
        assert_eq!(
            (parse_max_age("0"), parse_max_age("1441"), parse_max_age("1.5")),
            (None, None, None)
        );
        let mut draft = WebhookDraft::new(None);
        draft.coalesce_window = TextEdit::new("5");
        draft.replay_key = TextEdit::new("id");
        assert_eq!(draft.schedule(&english(), false).unwrap_err().len(), 2);
    }
}
