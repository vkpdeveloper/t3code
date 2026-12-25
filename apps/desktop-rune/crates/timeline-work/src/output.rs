//! What a tool was given and what it answered, as text to show.

use serde_json::Value;

use crate::entry::is_script_tool;
use crate::labels::arguments;

/// The text inside a tool's result, or its JSON when it has none. None when there is nothing to
/// show.
pub fn value_text(value: &Value) -> Option<String> {
    match blocks_text(value, 0) {
        Some(text) if text.trim().is_empty() => None,
        Some(text) => Some(pretty_text(text)),
        None => pretty(value),
    }
}

/// The words of a result's content blocks. None when some of it is not words.
pub fn blocks_text(value: &Value, depth: u8) -> Option<String> {
    if depth > 4 {
        return None;
    }
    let fields = match value {
        Value::String(text) => return Some(text.clone()),
        Value::Array(blocks) => {
            let parts: Option<Vec<_>> =
                blocks.iter().map(|block| blocks_text(block, depth + 1)).collect();
            let parts: Vec<_> = parts?.into_iter().filter(|part| !part.is_empty()).collect();
            return Some(parts.join("\n"));
        }
        Value::Object(fields) => fields,
        _ => return None,
    };
    let text = |value: &Value, key: &str| value[key].as_str().map(str::to_owned);
    match fields.get("type").and_then(Value::as_str) {
        Some("text") if value["text"].is_string() => return text(value, "text"),
        Some("content") if value["content"].is_object() => {
            return blocks_text(&value["content"], depth + 1);
        }
        Some("image") => return Some("[image]".to_owned()),
        Some("resource_link") if value["uri"].is_string() => return text(value, "uri"),
        Some("resource") => {
            let resource = &value["resource"];
            if let Some(text) = text(resource, "text").or_else(|| text(resource, "uri")) {
                return Some(text);
            }
        }
        _ => {}
    }
    let mut keys: Vec<_> = fields
        .keys()
        .map(String::as_str)
        .filter(|key| !matches!(*key, "isError" | "is_error" | "_meta"))
        .collect();
    keys.sort_unstable();
    match keys.as_slice() {
        ["content"] => blocks_text(&fields["content"], depth + 1),
        ["content", "structuredContent"] => blocks_text(&fields["content"], depth + 1)
            .filter(|text| !text.trim().is_empty())
            .or_else(|| pretty(&fields["structuredContent"])),
        _ => None,
    }
}

fn pretty(value: &Value) -> Option<String> {
    let is_empty = match value {
        Value::Null => true,
        Value::String(text) => text.trim().is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    };
    if is_empty { None } else { serde_json::to_string_pretty(value).ok() }
}

/// Lays out JSON, whether one document or one on each line. Anything else stays as it is.
fn pretty_text(text: String) -> String {
    /// Reading more than this would hold up the frame it is shown in.
    const LARGEST: usize = 200_000;
    let trimmed = text.trim();
    if !trimmed.starts_with(['{', '[']) || trimmed.len() > LARGEST {
        return text;
    }
    let documents = match serde_json::from_str::<Value>(trimmed) {
        Ok(whole) => vec![whole],
        Err(_) => {
            let lines = trimmed.lines().filter(|line| !line.trim().is_empty());
            match lines.map(serde_json::from_str).collect::<Result<Vec<Value>, _>>() {
                Ok(documents) => documents,
                Err(_) => return text,
            }
        }
    };
    let written: Vec<_> =
        documents.iter().filter_map(|value| serde_json::to_string_pretty(value).ok()).collect();
    written.join("\n\n")
}

pub fn is_json(text: &str) -> bool {
    let text = text.trim();
    text.starts_with(['{', '['])
        && text.len() < 200_000
        && serde_json::Deserializer::from_str(text)
            .into_iter::<serde::de::IgnoredAny>()
            .all(|v| v.is_ok())
}

#[derive(Debug, PartialEq)]
pub struct Argument {
    pub key: String,
    pub text: String,
    pub language: Option<&'static str>,
}

pub fn tool_arguments(tool: Option<&str>, input: &Value) -> Vec<Argument> {
    let Value::Object(fields) = arguments(input) else {
        let text = value_text(input);
        return text
            .map(|text| Argument { key: String::new(), language: language(&text), text })
            .into_iter()
            .collect();
    };
    let read = |(key, value): (&String, &Value)| {
        let text = match value {
            Value::String(text) if !text.is_empty() => text.clone(),
            other => other.to_string(),
        };
        let language = match (key.as_str(), value) {
            (_, Value::Null | Value::Bool(_) | Value::Number(_)) => Some("json"),
            ("html", _) => Some("html"),
            ("code", _) if is_script_tool(tool) => Some("typescript"),
            _ => language(&text),
        };
        Argument { key: key.clone(), text, language }
    };
    fields.iter().map(read).collect()
}

fn language(text: &str) -> Option<&'static str> {
    is_json(text).then_some("json")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn results_give_up_their_words() {
        let blocks = json!({ "content": [{ "type": "text", "text": "one" },
            { "type": "content", "content": { "type": "text", "text": "two" } }], "isError": false });
        assert_eq!(value_text(&blocks).as_deref(), Some("one\ntwo"));
        assert_eq!(value_text(&json!("{\"a\":1}")).as_deref(), Some("{\n  \"a\": 1\n}"));
        assert_eq!(value_text(&json!({ "ok": true })).as_deref(), Some("{\n  \"ok\": true\n}"));
        assert_eq!(value_text(&json!({})), None);
        assert_eq!(value_text(&json!("  ")), None);
        let structured = json!({ "content": [], "structuredContent": { "n": 1 } });
        assert_eq!(value_text(&structured).as_deref(), Some("{\n  \"n\": 1\n}"));
    }
}
