//! What the word at the caret asks for: `/command`, `@file`, `#12`, `$skill` or `:skill`.
//! A port of `packages/shared/src/composerTrigger.ts`, with byte offsets.

use std::ops::Range;

use crate::fold::{
    closes_bracket, is_alphanumeric, is_currency, is_decimal, is_mark, is_script_punctuation,
    opens_bracket,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `@`: files, folders, threads, bots, machines, models, projects and tools.
    Mention,
    /// `#`
    PullRequest,
    /// `/`
    Command,
    /// `$` or another currency sign, or `:` to paste the skill's instructions.
    Skill,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub kind: Kind,
    /// What is typed after the sign.
    pub query: String,
    /// The bytes that accepting a suggestion replaces, sign included.
    pub range: Range<usize>,
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// The trigger that ends at byte `caret` of `text`, if any.
pub fn detect(text: &str, caret: usize) -> Option<Trigger> {
    let mut caret = caret.min(text.len());
    while !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let before = &text[..caret];
    let start = before
        .char_indices()
        .rev()
        .find(|(_, c)| is_space(*c))
        .map_or(0, |(i, c)| i + c.len_utf8());
    let word = &before[start..];
    let trigger = |kind, at: usize, sign: char| Trigger {
        kind,
        query: word[at + sign.len_utf8()..].to_owned(),
        range: start + at..caret,
    };

    if let Some(typed) = word.strip_prefix('/') {
        // A second slash makes the whole word a path, even when the caret is before it.
        let rest = text[caret..].split(is_space).next().unwrap_or_default();
        let path = [typed, rest].iter().any(|part| part.contains(['/', '\\']));
        return (!path).then(|| trigger(Kind::Command, 0, '/'));
    }
    if let Some(at) = pull_request(word) {
        return Some(trigger(Kind::PullRequest, at, '#'));
    }
    if let Some((at, sign)) = skill(word) {
        let found = trigger(Kind::Skill, at, sign);
        return (sign == ':' || !is_amount(&found.query)).then_some(found);
    }
    mention(word).map(|at| trigger(Kind::Mention, at, '@'))
}

/// Whether the message has only blanks before the trigger, so a command there still starts it.
pub fn at_prompt_start(text: &str, trigger: &Trigger) -> bool {
    text.get(..trigger.range.start).is_some_and(|before| before.trim().is_empty())
}

fn pull_request(word: &str) -> Option<usize> {
    if word.starts_with(|c| c == '@' || is_currency(c)) {
        return None;
    }
    let at = word.rfind('#')?;
    let starts =
        word[..at].chars().next_back().is_none_or(|c| opens_bracket(c) || is_script_punctuation(c));
    let mut query = word[at + 1..].chars();
    let named = query.next().is_none_or(is_alphanumeric)
        && query.all(|c| is_alphanumeric(c) || is_mark(c) || c == '_' || c == '-');
    (starts && named).then_some(at)
}

fn skill(word: &str) -> Option<(usize, char)> {
    // A query holds no full-width mark, so the sign comes right after the last one, or is it.
    let last = word.char_indices().rev().find(|(_, c)| is_script_punctuation(*c));
    let after = last.map_or(0, |(i, c)| i + c.len_utf8());
    let mut chars = word[after..].chars();
    let sign = chars.next();
    if sign == Some(':') && chars.next().is_none_or(|c| is_alphanumeric(c) || c == '_' || c == '-')
    {
        return Some((after, ':'));
    }
    let wide = last.filter(|(at, c)| {
        is_currency(*c) && word[..*at].chars().next_back().is_none_or(is_script_punctuation)
    });
    wide.or_else(|| sign.filter(|c| is_currency(*c)).map(|c| (after, c)))
}

fn mention(word: &str) -> Option<usize> {
    let later = word
        .rmatch_indices('@')
        .map(|(at, _)| at)
        .find(|at| word[..*at].chars().next_back().is_some_and(is_script_punctuation));
    let at = later.or_else(|| match word.as_bytes() {
        [b'@', ..] => Some(0),
        [b'(', b'@', ..] => Some(1),
        _ => None,
    })?;
    let query = &word[at + 1..];
    if names_lines(query) {
        return None;
    }
    // The `)` that closes `(@src/a.ts)` ends the mention; `(@app/(home)/a.ts` keeps its own pair.
    let count = |bracket| query.matches(bracket).count();
    let closed = word[..at].ends_with('(') && count(')') > count('(');
    (!closed).then_some(at)
}

/// `table.tsx:266-271` and `terminal-1:12` already name lines, so there is nothing to search for.
fn names_lines(query: &str) -> bool {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    query.match_indices(':').any(|(at, _)| {
        if query[..at].chars().next_back().is_none_or(|c| c == ':') {
            return false;
        }
        let rest = &query[at + 1..];
        let first = digits(rest);
        if first == 0 {
            return false;
        }
        let mut rest = &rest[first..];
        if let Some(range) = rest.strip_prefix('-') {
            rest = &range[digits(range)..];
        }
        !rest.contains(|c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '\\'))
    })
}

/// `$5`, `$1.2bn`, `$5-10`, `$1,000+`, `$20/month`, `$3/1M` and the punctuation after one are money,
/// not skills. So are parts of them, such as `$5-`, so the menu does not flash while typing.
fn is_amount(query: &str) -> bool {
    let mut rest = Scan(query);
    rest.one(|c| c == '.' || c == '٫');
    if !rest.amount() {
        return false;
    }
    if rest.one(|c| c == '-' || c == '–') {
        rest.one(is_currency);
        rest.amount();
    }
    if rest.one(|c| c == '+') {
        rest.many(|c| c.is_ascii_alphabetic());
    } else {
        rest.one(|c| c == '%');
    }
    while rest.one(|c| c == '/') {
        if rest.many(is_decimal) {
            let whole = rest.0;
            if !(rest.one(|c| c == '.' || c == '٫') && rest.many(is_decimal)) {
                rest.0 = whole;
            }
        }
        rest.many(|c| c.is_ascii_alphabetic());
    }
    rest.many(|c| closes_bracket(c) || ".,;:!?*~\"'«“‘‹’”»›…".contains(c));
    rest.0.is_empty()
}

struct Scan<'a>(&'a str);

impl Scan<'_> {
    fn one(&mut self, wanted: impl Fn(char) -> bool) -> bool {
        let found = self.0.chars().next().filter(|c| wanted(*c));
        self.0 = &self.0[found.map_or(0, char::len_utf8)..];
        found.is_some()
    }

    fn many(&mut self, wanted: impl Fn(char) -> bool) -> bool {
        let rest = self.0.trim_start_matches(wanted);
        let found = rest.len() < self.0.len();
        self.0 = rest;
        found
    }

    /// Digits with their separators, then `k`, `mn`, `bn` or an exponent.
    fn amount(&mut self) -> bool {
        if !self.0.starts_with(is_decimal) {
            return false;
        }
        self.many(|c| is_decimal(c) || ",._٫٬".contains(c));
        if self.one(|c| "mMbBtT".contains(c)) {
            self.one(|c| c == 'n');
        } else if !self.one(|c| "kK".contains(c)) {
            let digits = self.0;
            if !(self.one(|c| "eE".contains(c)) && self.many(is_decimal)) {
                self.0 = digits;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at_end(text: &str) -> Option<(Kind, String, usize)> {
        detect(text, text.len()).map(|found| (found.kind, found.query, found.range.start))
    }

    #[test]
    fn finds_the_word_at_the_caret() {
        use Kind::*;
        for (text, kind, query) in [
            ("/", Command, ""),
            ("Use /review", Command, "review"),
            ("Look at @src/in", Mention, "src/in"),
            ("(@src/a.ts", Mention, "src/a.ts"),
            ("(@app/(home)/a.ts", Mention, "app/(home)/a.ts"),
            ("Compare #8737", PullRequest, "8737"),
            ("(#12", PullRequest, "12"),
            ("请看，#", PullRequest, ""),
            ("请看，#123，#456", PullRequest, "456"),
            ("Use $review", Skill, "review"),
            ("Use €review", Skill, "review"),
            ("Use :review", Skill, "review"),
            ("日本語\u{3000}@src", Mention, "src"),
            ("日本語\u{3000}#123", PullRequest, "123"),
            ("日本語\u{3000}$review", Skill, "review"),
            ("日本語\u{3000}/model", Command, "model"),
        ] {
            let sign = text.len() - query.len();
            let sign = text[..sign].char_indices().next_back().unwrap().0;
            assert_eq!(at_end(text), Some((kind, query.to_owned(), sign)), "{text}");
        }
    }

    #[test]
    fn leaves_paths_links_and_line_references_alone() {
        for text in [
            "",
            "plain words",
            "Run /tmp/build.sh",
            "/etc/hosts",
            "https://example.com/review",
            "https://example.com/#123",
            "mail me@example.com",
            "@app/_components/table.tsx:266-271???",
            "Check @terminal-1:12",
            "See @app.ts:42.",
            "(@src/a.ts)",
            "# Heading",
            "color:#fff",
            "foo#123",
            "请看，#123，再看",
        ] {
            assert_eq!(at_end(text), None, "{text}");
        }
        // The caret sits inside the path, before its second slash.
        assert_eq!(detect("/etc/hosts", 3), None);
    }

    #[test]
    fn money_is_not_a_skill() {
        for text in ["$5", "$10k.", "$5-10", "$5-", "$1,000+", "$20/month", "$3/1M", "$1.2bn", "€5"]
        {
            assert_eq!(at_end(text), None, "{text}");
        }
        assert!(at_end("$3d-model").is_some());
    }

    #[test]
    fn the_caret_ends_the_query() {
        let found = detect("fix @src/main now", 8).unwrap();
        assert_eq!((found.query.as_str(), found.range), ("src", 4..8));
        // Inside a character, the caret falls back to its start.
        assert_eq!(detect("@é", 2).unwrap().query, "");
    }

    #[test]
    fn a_command_starts_the_message_only_after_blanks() {
        let start = |text: &str| at_prompt_start(text, &detect(text, text.len()).unwrap());
        assert!(start("  \n/mo"));
        assert!(!start("then /mo"));
    }
}
