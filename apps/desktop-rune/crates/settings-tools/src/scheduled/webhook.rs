//! What a webhook task keeps besides its address: signature, filters and duplicate handling.

use rune::TextEdit;
use serde::Deserialize;
use serde_json::{Map, Value, json};

const LONGEST_AGE: u32 = 24 * 60;
pub const MOST_FILTERS: usize = 16;

/// A test's name on the wire and in the form.
pub const TESTS: [(&str, &str); 5] = [
    ("equals", "equals"),
    ("notEquals", "does not equal"),
    ("in", "is one of"),
    ("startsWith", "starts with"),
    ("exists", "exists"),
];

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    signature: Option<Signature>,
    max_delivery_age_minutes: Option<u32>,
    dedupe: Option<Dedupe>,
    filters: Vec<SavedFilter>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Signature {
    header: String,
    encoding: String,
    prefix: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Dedupe {
    replay_key: Option<String>,
    coalesce_key: Option<String>,
    coalesce_window_seconds: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
struct SavedFilter {
    path: String,
    op: String,
    #[serde(default)]
    value: Value,
}

pub struct Filter {
    /// Tells rows apart in the form; the server never sees it.
    pub id: u64,
    pub path: TextEdit,
    pub test: &'static str,
    /// A list of values is typed with commas, which none of them may contain.
    pub value: TextEdit,
}

/// Why a form cannot be saved, in source strings, with the filter it is about.
#[derive(Debug, PartialEq, Eq)]
pub struct Problem {
    pub title: &'static str,
    pub why: &'static str,
    pub number: usize,
}

pub fn problem(title: &'static str, why: &'static str) -> Problem {
    Problem { title, why, number: 0 }
}

pub struct Form {
    pub signed: bool,
    pub header: TextEdit,
    pub prefix: TextEdit,
    pub base64: bool,
    pub secret: TextEdit,
    pub max_age: TextEdit,
    pub replay_key: TextEdit,
    pub coalesce_key: TextEdit,
    pub coalesce_window: TextEdit,
    pub filters: Vec<Filter>,
    next: u64,
    saved_dedupe: [String; 3],
    saved_filters: Vec<(String, &'static str, String)>,
}

impl Form {
    pub fn new(saved: &Settings) -> Self {
        let signature = saved.signature.clone();
        let signed = signature.is_some();
        let signature = signature.unwrap_or_else(|| Signature {
            header: "x-hub-signature-256".into(),
            encoding: "hex".into(),
            prefix: "sha256=".into(),
        });
        let dedupe = saved.dedupe.clone().unwrap_or_default();
        let number = |value: Option<u32>| value.map(|value| value.to_string()).unwrap_or_default();
        let saved_dedupe = [
            dedupe.replay_key.unwrap_or_default(),
            dedupe.coalesce_key.unwrap_or_default(),
            number(dedupe.coalesce_window_seconds),
        ];
        let mut form = Self {
            signed,
            header: TextEdit::new(signature.header),
            prefix: TextEdit::new(signature.prefix),
            base64: signature.encoding == "base64",
            secret: TextEdit::new(""),
            max_age: TextEdit::new(number(saved.max_delivery_age_minutes)),
            replay_key: TextEdit::new(saved_dedupe[0].clone()),
            coalesce_key: TextEdit::new(saved_dedupe[1].clone()),
            coalesce_window: TextEdit::new(saved_dedupe[2].clone()),
            filters: Vec::new(),
            next: 0,
            saved_dedupe,
            saved_filters: Vec::new(),
        };
        for filter in &saved.filters {
            let test = TESTS.iter().find(|(id, _)| *id == filter.op).map_or("equals", |(id, _)| id);
            let value = match &filter.value {
                Value::String(value) => value.clone(),
                Value::Array(values) => {
                    values.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
                }
                _ => String::new(),
            };
            form.add_filter(&filter.path, test, &value);
        }
        form.saved_filters = form.typed_filters();
        form
    }

    pub fn add_filter(&mut self, path: &str, test: &'static str, value: &str) {
        let (path, value) = (TextEdit::new(path), TextEdit::new(value));
        self.filters.push(Filter { id: self.next, path, test, value });
        self.next += 1;
    }

    fn typed_filters(&self) -> Vec<(String, &'static str, String)> {
        let typed = self.filters.iter().map(|filter| {
            let value = if filter.test == "exists" { "" } else { &*filter.value.text };
            (filter.path.text.to_string(), filter.test, value.to_owned())
        });
        typed.collect()
    }

    /// What to save. `whole` sends filters and duplicate handling even when they were not touched,
    /// which the server otherwise keeps as they are. `has_secret` says it holds a signing secret.
    pub fn schedule(&self, whole: bool, has_secret: bool) -> Result<Value, Problem> {
        const SETTINGS: &str = "Invalid webhook settings";
        let filters = (whole || self.typed_filters() != self.saved_filters).then(|| self.filters());
        let filters = filters.transpose()?;
        let max_age = match self.max_age.text.trim() {
            "" => None,
            typed => Some(typed.parse().ok().filter(|age| (1..=LONGEST_AGE).contains(age)).ok_or(
                problem(
                    "Invalid age limit",
                    "Enter whole minutes from 1 to {max}, or leave it blank.",
                ),
            )?),
        };
        let (replay, coalesce) = (self.replay_key.text.trim(), self.coalesce_key.text.trim());
        if !replay.is_empty() && !is_template(replay) {
            let why = "Duplicate request key must contain a valid request placeholder.";
            return Err(problem(SETTINGS, why));
        }
        if !coalesce.is_empty() && !is_template(coalesce) {
            let why = "Coalesce key must contain a valid request placeholder.";
            return Err(problem(SETTINGS, why));
        }
        let window = match self.coalesce_window.text.trim() {
            "" => None,
            typed => {
                let seconds = typed.parse::<u32>().ok().filter(|s| (10..=3600).contains(s));
                let why = "Coalesce window must be whole seconds from 10 to 3600.";
                Some(seconds.ok_or(problem(SETTINGS, why))?)
            }
        };
        let secret = self.secret.text.trim();
        let header = self.header.text.trim();
        if self.signed && (header.is_empty() || secret.is_empty() && !has_secret) {
            let why = "Enter the signature header and secret.";
            return Err(problem("Signing secret is required", why));
        }
        let mut signature = Value::Null;
        if self.signed {
            let encoding = if self.base64 { "base64" } else { "hex" };
            let prefix = &*self.prefix.text;
            signature = json!({"header": header, "encoding": encoding, "prefix": prefix});
            if !secret.is_empty() {
                signature["secret"] = secret.into();
            }
        }
        let mut schedule = json!({
            "type": "webhook", "signature": signature, "maxDeliveryAgeMinutes": max_age,
        });
        let typed = [&self.replay_key, &self.coalesce_key, &self.coalesce_window];
        let same = typed.iter().zip(&self.saved_dedupe).all(|(now, saved)| *now.text == **saved);
        if whole || !same {
            let mut dedupe = Map::new();
            let keys = [("replayKey", replay), ("coalesceKey", coalesce)];
            for (name, key) in keys.into_iter().filter(|(_, key)| !key.is_empty()) {
                dedupe.insert(name.into(), key.into());
            }
            if let Some(window) = window {
                dedupe.insert("coalesceWindowSeconds".into(), window.into());
            }
            schedule["dedupe"] = dedupe.into();
        }
        if let Some(filters) = filters {
            schedule["filters"] = filters.into();
        }
        Ok(schedule)
    }

    fn filters(&self) -> Result<Vec<Value>, Problem> {
        const TITLE: &str = "Invalid filter";
        if self.filters.len() > MOST_FILTERS {
            return Err(problem(TITLE, "Use at most {max} filters."));
        }
        let read = |(at, filter): (usize, &Filter)| {
            let (path, test, typed) = (filter.path.text.trim(), filter.test, &*filter.value.text);
            let values = typed.split(',').map(str::trim).filter(|value| !value.is_empty());
            let values: Vec<&str> = values.collect();
            let (value, why) = match test {
                "exists" => (None, "Filter {number} needs a path under body, headers or query."),
                "in" => (
                    Some(json!(values)),
                    "Filter {number} needs a path under body, headers or query, and at least one \
                     value.",
                ),
                _ => (
                    Some(json!(typed)),
                    "Filter {number} needs a path under body, headers or query, and a value.",
                ),
            };
            if !is_path(path) || test == "in" && values.is_empty() {
                return Err(Problem { title: TITLE, why, number: at + 1 });
            }
            let mut read = json!({"path": path, "op": test});
            if let Some(value) = value {
                read["value"] = value;
            }
            Ok(read)
        };
        self.filters.iter().enumerate().map(read).collect()
    }
}

/// `body`, `headers` or `query`, then dotted names that are not blank.
fn is_path(path: &str) -> bool {
    let mut parts = path.split('.');
    matches!(parts.next(), Some("body" | "headers" | "query"))
        && parts.all(|name| !name.trim().is_empty())
}

/// Text around at least one `{{request placeholder}}`, with no stray braces.
fn is_template(text: &str) -> bool {
    let (mut rest, mut around, mut found) = (text, String::new(), false);
    while let Some(start) = rest.find("{{") {
        let inside = &rest[start + 2..];
        let Some(end) = inside.find("}}") else { return false };
        let name = inside[..end].trim();
        if name != "request" && !is_path(name) || name.contains(['{', '}']) {
            return false;
        }
        around.push_str(&rest[..start]);
        (rest, found) = (&inside[end + 2..], true);
    }
    found && !around.contains("}}") && !rest.contains("}}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(value: Value) -> Settings {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn templates_need_a_placeholder_the_server_knows() {
        for good in ["{{body.id}}", "a-{{ headers.x-id }}-{{request}}", "{{query}}"] {
            assert!(is_template(good), "{good}");
        }
        for bad in ["", "id", "{{body.}}", "{{cookies.a}}", "{{body.id}} }}", "{{body.id"] {
            assert!(!is_template(bad), "{bad}");
        }
    }

    #[test]
    fn untouched_filters_and_keys_are_left_to_the_server() {
        let settings = saved(json!({"signature": null, "dedupe": {"replayKey": "{{body.id}}"},
            "filters": [{"path": "body.action", "op": "in", "value": ["a", "b"]}]}));
        let mut form = Form::new(&settings);
        assert_eq!(
            form.schedule(false, false).unwrap(),
            json!({"type": "webhook", "signature": null, "maxDeliveryAgeMinutes": null})
        );
        let whole = form.schedule(true, false).unwrap();
        assert_eq!(whole["dedupe"], json!({"replayKey": "{{body.id}}"}));
        assert_eq!(whole["filters"][0]["value"], json!(["a", "b"]));
        form.filters.clear();
        assert_eq!(form.schedule(false, false).unwrap()["filters"], json!([]));
    }

    #[test]
    fn a_wrong_filter_is_named_by_its_place() {
        let mut form = Form::new(&Settings::default());
        form.add_filter("body.a", "exists", "");
        form.add_filter("cookies.a", "equals", "b");
        assert_eq!(form.schedule(false, false).unwrap_err().number, 2);
    }

    #[test]
    fn a_signature_needs_a_secret_unless_the_server_has_one() {
        let mut form = Form::new(&Settings::default());
        form.signed = true;
        assert!(form.schedule(false, false).is_err());
        let kept = form.schedule(false, true).unwrap();
        assert_eq!(kept["signature"].get("secret"), None);
        form.secret = TextEdit::new("hunter2");
        assert_eq!(form.schedule(false, false).unwrap()["signature"]["secret"], "hunter2");
    }
}
