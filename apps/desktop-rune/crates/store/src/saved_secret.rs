//! A key the server keeps in a file, as a message names it. The agent reads the file; the key
//! itself is never in the message.

use std::ops::Range;

const SAVED: &str = " (saved in `";
const RULE: &str = "`; read it inside commands and never print it)";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedSecret {
    pub range: Range<usize>,
    pub name: String,
}

pub fn saved_secret_text(name: &str, file: &str) -> String {
    format!("{name}{SAVED}{file}{RULE}")
}

/// Every key a message names this way.
pub fn saved_secrets(text: &str) -> Vec<SavedSecret> {
    let mut found: Vec<SavedSecret> = Vec::new();
    for (tail, _) in text.match_indices(RULE) {
        let floor = found.last().map_or(0, |last| last.range.end);
        let Some(at) = text[floor..tail].rfind(SAVED).map(|at| floor + at) else { continue };
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let start = text[floor..at].trim_end_matches(is_word).len() + floor;
        let name = &text[start..at];
        if is_secret_name(name) && is_secret_file(&text[at + SAVED.len()..tail]) {
            found.push(SavedSecret { range: start..tail + RULE.len(), name: name.to_owned() });
        }
    }
    found
}

/// Whether a key can go by this name, which commands use as an environment variable.
pub fn is_secret_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Where the server keeps them: `…/secrets/files/<32 hex digits>`.
fn is_secret_file(path: &str) -> bool {
    let mut parts = path.rsplit(['/', '\\']);
    let id = parts.next().unwrap_or_default();
    id.len() == 32
        && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && parts.next() == Some("files")
        && parts.next() == Some("secrets")
        && !path.contains(['`', '\r', '\n'])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_what_it_writes_and_nothing_like_it() {
        let file = "/home/me/.t3/userdata/secrets/files/0123456789abcdef0123456789abcdef";
        let key = saved_secret_text("API_KEY", file);
        let text = format!("use {key} and {}", saved_secret_text("OTHER", file));
        let found = saved_secrets(&text);
        assert_eq!(found[0], SavedSecret { range: 4..4 + key.len(), name: "API_KEY".into() });
        assert_eq!(found[1].name, "OTHER");
        assert!(saved_secrets(&saved_secret_text("API_KEY", "/etc/passwd")).is_empty());
        assert!(saved_secrets(&saved_secret_text("9KEY", file)).is_empty());
    }
}
