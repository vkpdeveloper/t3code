//! The conditions on keybindings: `terminalFocus && !(isMac || editableFocus)`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Deeper conditions are refused, as the server refuses them.
const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum When {
    Identifier { name: String },
    Not { node: Box<When> },
    And { left: Box<When>, right: Box<When> },
    Or { left: Box<When>, right: Box<When> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhenError {
    /// Byte offset in the text.
    pub at: usize,
}

impl fmt::Display for WhenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the condition is not valid at character {}", self.at + 1)
    }
}

impl std::error::Error for WhenError {}

impl When {
    /// `&&` binds tighter than `||`. Names are not checked: an unknown one is false.
    pub fn parse(text: &str) -> Result<Self, WhenError> {
        let mut parser = Parser { text, at: 0 };
        let when = parser.or(0)?;
        parser.skip_space();
        if parser.at == text.len() { Ok(when) } else { Err(WhenError { at: parser.at }) }
    }

    pub fn holds(&self, is: &dyn Fn(&str) -> bool) -> bool {
        match self {
            Self::Identifier { name } if name == "true" => true,
            Self::Identifier { name } if name == "false" => false,
            Self::Identifier { name } => is(name),
            Self::Not { node } => !node.holds(is),
            Self::And { left, right } => left.holds(is) && right.holds(is),
            Self::Or { left, right } => left.holds(is) || right.holds(is),
        }
    }

    /// The names that must be true for the first way this can hold.
    pub(super) fn wants<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Self::Identifier { name } => out.push(name),
            Self::Not { .. } => {}
            Self::And { left, right } => {
                left.wants(out);
                right.wants(out);
            }
            Self::Or { left, .. } => left.wants(out),
        }
    }
}

/// Writes the text [`When::parse`] reads back.
impl fmt::Display for When {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let nested = |node: &When, parens: bool| {
            if parens { format!("({node})") } else { node.to_string() }
        };
        match self {
            Self::Identifier { name } => f.write_str(name),
            Self::Not { node } => {
                let parens = matches!(**node, Self::And { .. } | Self::Or { .. });
                write!(f, "!{}", nested(node, parens))
            }
            Self::And { left, right } => {
                let left = nested(left, matches!(**left, Self::Or { .. }));
                let right = nested(right, matches!(**right, Self::Or { .. } | Self::And { .. }));
                write!(f, "{left} && {right}")
            }
            Self::Or { left, right } => {
                write!(f, "{left} || {}", nested(right, matches!(**right, Self::Or { .. })))
            }
        }
    }
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl Parser<'_> {
    fn skip_space(&mut self) {
        let rest = &self.text[self.at..];
        self.at += rest.len() - rest.trim_start().len();
    }

    fn take(&mut self, token: &str) -> bool {
        self.skip_space();
        let found = self.text[self.at..].starts_with(token);
        if found {
            self.at += token.len();
        }
        found
    }

    fn or(&mut self, depth: usize) -> Result<When, WhenError> {
        let mut left = self.and(depth)?;
        while self.take("||") {
            left = When::Or { left: left.into(), right: self.and(depth)?.into() };
        }
        Ok(left)
    }

    fn and(&mut self, depth: usize) -> Result<When, WhenError> {
        let mut left = self.unary(depth)?;
        while self.take("&&") {
            left = When::And { left: left.into(), right: self.unary(depth)?.into() };
        }
        Ok(left)
    }

    fn unary(&mut self, depth: usize) -> Result<When, WhenError> {
        self.skip_space();
        if depth >= MAX_DEPTH {
            return Err(WhenError { at: self.at });
        }
        if self.take("!") {
            return Ok(When::Not { node: self.unary(depth + 1)?.into() });
        }
        if self.take("(") {
            let inner = self.or(depth + 1)?;
            return if self.take(")") { Ok(inner) } else { Err(WhenError { at: self.at }) };
        }
        let rest = &self.text[self.at..];
        let name = |c: char| c.is_ascii_alphanumeric() || "_.-".contains(c);
        let end = rest.find(|c: char| !name(c)).unwrap_or(rest.len());
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
            return Err(WhenError { at: self.at });
        }
        self.at += end;
        Ok(When::Identifier { name: rest[..end].into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(text: &str, names: &[&str]) -> bool {
        When::parse(text).unwrap().holds(&|name| names.contains(&name))
    }

    #[test]
    fn and_binds_tighter_than_or() {
        assert!(holds("a || b && c", &["a"]));
        assert!(!holds("(a || b) && c", &["a"]));
        assert!(holds("!a && !(b || c)", &[]));
        assert!(holds("!!a", &["a"]));
        assert!(holds("true && !false && !never.heard-of", &[]));
    }

    #[test]
    fn text_survives_a_round_trip() {
        for text in ["a || b && c", "(a || b) && c", "!a && !(b || c)", "a && (b && c)"] {
            assert_eq!(When::parse(text).unwrap().to_string(), text);
        }
    }

    #[test]
    fn broken_conditions_are_refused() {
        for text in ["", "a &&", "a b", "(a", "a)", "a & b", "1a", &"!".repeat(65)] {
            assert!(When::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn the_wire_form_reads() {
        let wire = r#"{"type":"and","left":{"type":"identifier","name":"a"},
            "right":{"type":"not","node":{"type":"identifier","name":"b"}}}"#;
        assert_eq!(serde_json::from_str::<When>(wire).unwrap(), When::parse("a && !b").unwrap());
    }
}
