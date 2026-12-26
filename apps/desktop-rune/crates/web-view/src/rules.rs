//! What a page an agent made may not load: anything on this machine or the local network, except
//! the page's own file on the server that holds it.

use serde_json::{Value, json};

/// Patterns take no `|`, so there is one per shape. The host ends at `:`, `/` or `?`.
const LOCAL: &[&str] = &[
    r"localhost\.?",
    r"[^/?#]*\.localhost\.?",
    r"[^/?#]*\.local\.?",
    r"[^/?#]*\.internal\.?",
    r"[^/?#]*\.ts\.net\.?",
    r"0\.[0-9.]+",
    r"127\.[0-9.]+",
    r"10\.[0-9.]+",
    r"172\.1[6-9]\.[0-9.]+",
    r"172\.2[0-9]\.[0-9.]+",
    r"172\.3[01]\.[0-9.]+",
    r"192\.168\.[0-9.]+",
    r"169\.254\.[0-9.]+",
    r"100\.6[4-9]\.[0-9.]+",
    r"100\.[7-9][0-9]\.[0-9.]+",
    r"100\.1[01][0-9]\.[0-9.]+",
    r"100\.12[0-7]\.[0-9.]+",
    r"\[::[^\]]*\]",
    r"\[f[cd][^\]]*\]",
    r"\[fe[89ab][^\]]*\]",
];

/// A `WKContentRuleList` source. `page` is the server's address for page files, up to and
/// including the last `/` they all share.
pub fn local_addresses(page: &str) -> String {
    let block = |host: &&str| {
        json!({
            "trigger": { "url-filter": format!(r"^[a-z]+://([^/?#]*@)?{host}[:/?]") },
            "action": { "type": "block" },
        })
    };
    let mut rules: Vec<Value> = LOCAL.iter().map(block).collect();
    rules.push(json!({
        "trigger": { "url-filter": "^file:" },
        "action": { "type": "block" },
    }));
    rules.push(json!({
        "trigger": { "url-filter": format!("^{}", escaped(page)) },
        "action": { "type": "ignore-previous-rules" },
    }));
    Value::from(rules).to_string()
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        if !letter.is_ascii_alphanumeric() && !matches!(letter, '/' | ':' | '-' | '_') {
            out.push('\\');
        }
        out.push(letter);
    }
    out
}
