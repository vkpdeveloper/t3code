//! What the search field and the Filters menu ask for: the qualifiers typed into a search, how
//! they combine with the menu, and whether a loaded row fits.

use std::ops::Range;

use icu_normalizer::DecomposingNormalizerBorrowed;
use serde::Serialize;

use crate::model::{Checks, Draft, Entry, Review};

const MAX_VALUES: usize = 10;
const MAX_LENGTH: usize = 200;

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filters {
    /// A row needs one label out of every group.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Vec<String>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub excluded_labels: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<Draft>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    /// Two different authors were typed. A request carries one, so it names none, and the menu's
    /// author still gives way.
    #[serde(skip)]
    pub author_conflict: bool,
}

impl Filters {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Text as search compares it: lower case, without Latin accents, one form of the Greek sigma.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let plain = DecomposingNormalizerBorrowed::new_nfd().normalize(text);
    let plain = plain.chars().filter(|c| !matches!(c, '\u{300}'..='\u{36f}'));
    plain.collect::<String>().to_lowercase().replace('ς', "σ")
}

fn lower(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Cut to `limit` UTF-16 units, which is what the server counts, without splitting a character.
fn bounded(text: &str, limit: usize) -> String {
    let mut units = 0;
    let fits = text.chars().take_while(|c| {
        units += c.len_utf16();
        units <= limit
    });
    fits.collect::<String>().trim().to_owned()
}

/// Where the quoted phrase opening at `start` ends, just past its closing quote. `\"` escapes a
/// quote unless a space, a comma or the end follows: then it closes after a literal backslash.
fn quoted(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = start + 1;
    let mut fallback = None;
    while at < bytes.len() {
        match bytes[at] {
            b'"' => return Some(at + 1),
            b'\\' if bytes.get(at + 1) == Some(&b'"') => {
                let closes =
                    text[at + 2..].chars().next().is_none_or(|c| c.is_whitespace() || c == ',');
                if closes {
                    return Some(at + 2);
                }
                fallback = Some(at + 2);
                at += 2;
            }
            _ => at += 1,
        }
    }
    fallback
}

/// Runs of text broken where `splits` says and at stray quotes, but never inside a quoted phrase.
fn pieces(text: &str, splits: impl Fn(char) -> bool) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut start = None;
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let next = match c {
            '"' => quoted(text, at),
            c if splits(c) => None,
            c => Some(at + c.len_utf8()),
        };
        match next {
            Some(next) => {
                start.get_or_insert(at);
                at = next;
            }
            None => {
                found.extend(start.take().map(|start| start..at));
                at += c.len_utf8();
            }
        }
    }
    found.extend(start.map(|start| start..at));
    found
}

fn tokens(query: &str) -> Vec<Range<usize>> {
    pieces(query, char::is_whitespace)
}

/// The text without its quotes, keeping the escaped ones inside a phrase.
fn unquoted(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut at = 0;
    while let Some(c) = raw[at..].chars().next() {
        if c != '"' {
            out.push(c);
            at += c.len_utf8();
        } else if let Some(end) = quoted(raw, at) {
            out.push_str(&raw[at + 1..end - 1].replace("\\\"", "\""));
            at = end;
        } else {
            at += 1;
        }
    }
    out.trim().to_owned()
}

fn list(raw: &str) -> Vec<String> {
    let items = pieces(raw, |c| c == ',').into_iter().map(|range| unquoted(&raw[range]));
    items.filter(|item| !item.is_empty()).collect()
}

fn unique<T>(values: impl IntoIterator<Item = T>, key: impl Fn(&T) -> String) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    values.into_iter().filter(|value| seen.insert(key(value))).collect()
}

fn names(names: Vec<String>) -> Vec<String> {
    let names = names.iter().map(|name| bounded(name, MAX_LENGTH)).filter(|name| !name.is_empty());
    let mut names = unique(names, |name| lower(name));
    names.truncate(MAX_VALUES);
    names
}

#[expect(clippy::ptr_arg, reason = "passed to `unique`, which hands out references to its items")]
fn group_key(group: &Vec<String>) -> String {
    let mut keys: Vec<String> = group.iter().map(|name| lower(name)).collect();
    keys.sort();
    keys.dedup();
    keys.join("\n")
}

fn is_me(login: &str) -> bool {
    login.eq_ignore_ascii_case("me") || login.eq_ignore_ascii_case("@me")
}

/// GitHub's own search qualifiers the list cannot apply. They are dropped rather than read as
/// labels, so a pasted GitHub query keeps its results. `label:team:x` still reaches such labels.
const IGNORED: &[&str] = &[
    "archived",
    "assignee",
    "base",
    "closed",
    "commenter",
    "comments",
    "created",
    "head",
    "in",
    "interactions",
    "involves",
    "language",
    "linked",
    "mentions",
    "merged",
    "milestone",
    "no",
    "org",
    "project",
    "reactions",
    "repo",
    "review-involves",
    "review-requested",
    "reviewed-by",
    "sort",
    "state",
    "team",
    "team-review-requested",
    "team-review-requested-user",
    "updated",
    "user",
    "user-review-requested",
];

struct Qualifier<'a> {
    negated: bool,
    name: &'a str,
    raw: &'a str,
}

fn qualifier(token: &str) -> Option<Qualifier<'_>> {
    let (negated, rest) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    let (name, raw) = rest.split_once(':')?;
    let named = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    named.then_some(Qualifier { negated, name, raw })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub text: String,
    pub filters: Filters,
}

pub fn parse(raw: &str) -> Parsed {
    let mut filters = Filters::default();
    let mut text: Vec<String> = Vec::new();
    for range in tokens(raw) {
        let token = &raw[range];
        if qualifier(token).is_some_and(|qualifier| apply(&mut filters, &qualifier)) {
            continue;
        }
        // Hosts search the text as words, so a phrase's own quotes would be searched too.
        let phrase = token.starts_with('"') && quoted(token, 0) == Some(token.len());
        let words = if phrase { unquoted(token) } else { token.to_owned() };
        if !words.is_empty() {
            text.push(words);
        }
    }
    filters.labels = unique(filters.labels, group_key);
    filters.labels.truncate(MAX_VALUES);
    filters.excluded_labels = unique(filters.excluded_labels, |name| lower(name));
    filters.excluded_labels.truncate(MAX_VALUES);
    Parsed { text: bounded(&text.join(" "), MAX_LENGTH), filters }
}

/// Returns whether the token was a qualifier, applied or knowingly dropped, and not search text.
fn apply(filters: &mut Filters, qualifier: &Qualifier) -> bool {
    let Qualifier { negated, name, raw } = *qualifier;
    let value = unquoted(raw);
    if value.is_empty() {
        return false;
    }
    let word = value.to_lowercase();
    let label = |filters: &mut Filters, found: Vec<String>| {
        if found.is_empty() {
            return false;
        }
        if negated {
            filters.excluded_labels.extend(found);
        } else {
            filters.labels.push(found);
        }
        true
    };
    match name.to_ascii_lowercase().as_str() {
        "label" => label(filters, names(list(raw))),
        "author" if negated => true,
        "author" => {
            // `@me` stays as typed: without a known viewer it reaches GitHub, which reads it as you.
            let login = match value.strip_prefix('@') {
                Some(rest)
                    if !rest.eq_ignore_ascii_case("me")
                        && rest.starts_with(|c: char| !c.is_whitespace() && c != '@') =>
                {
                    rest
                }
                _ => &value,
            };
            let login = bounded(login, MAX_LENGTH);
            let same = |held: &str| {
                held.to_lowercase() == login.to_lowercase() || (is_me(held) && is_me(&login))
            };
            if filters.author.as_deref().is_some_and(|held| !same(held)) {
                filters.author = None;
                filters.author_conflict = true;
            } else if filters.author.is_none() && !filters.author_conflict {
                filters.author = Some(login);
            }
            true
        }
        "draft" => {
            let wanted = match word.as_str() {
                "true" => true,
                "false" => false,
                _ => return false,
            };
            filters.draft = Some(if wanted != negated { Draft::Only } else { Draft::Hide });
            true
        }
        "review" => {
            let review = match word.as_str() {
                "approved" => Review::Approved,
                "changes_requested" | "changes-requested" => Review::ChangesRequested,
                "required" | "review-required" => Review::Required,
                "none" => Review::None,
                _ => return false,
            };
            // There is no "not" for this filter, so a negated one is dropped, not searched.
            if !negated {
                filters.review = Some(review);
            }
            true
        }
        kind @ ("status" | "checks") => {
            let checks = match word.as_str() {
                "success" | "passing" => Checks::Passing,
                "failure" | "failing" => Checks::Failing,
                "pending" => return kind == "status",
                _ => return false,
            };
            if !negated {
                filters.checks = Some(checks);
            }
            true
        }
        "is" => {
            if word == "draft" {
                filters.draft = Some(if negated { Draft::Hide } else { Draft::Only });
            }
            true
        }
        ignored if IGNORED.contains(&ignored) => true,
        "type" if !negated && word == "pr" => true,
        // A link or a Windows path, not a label with a colon in it.
        _ if value.starts_with('/') || (!negated && name.len() == 1 && raw.starts_with('\\')) => {
            false
        }
        _ => {
            let space = format!("{name}:");
            let found = list(&format!("{space}{raw}")).into_iter().enumerate();
            let found = found.filter(|(index, item)| *index > 0 || *item != space);
            let found = found.map(|(index, item)| {
                if index == 0 || item.contains(':') { item } else { format!("{space}{item}") }
            });
            label(filters, names(found.collect()))
        }
    }
}

/// Typed qualifiers outrank the menu's values, but the labels of both apply together.
pub fn combine(menu: &Filters, typed: &Filters) -> Filters {
    let labels = menu.labels.iter().chain(&typed.labels).cloned();
    let excluded = menu.excluded_labels.iter().chain(&typed.excluded_labels).cloned();
    Filters {
        labels: unique(labels, group_key),
        excluded_labels: unique(excluded, |name| lower(name)),
        author: match typed.author_conflict {
            true => None,
            false => typed.author.clone().or_else(|| menu.author.clone()),
        },
        draft: typed.draft.or(menu.draft),
        review: typed.review.or(menu.review),
        checks: typed.checks.or(menu.checks),
        author_conflict: false,
    }
}

/// What one request can carry. The rest still applies to the rows once they are here.
pub fn bound(mut filters: Filters) -> Filters {
    filters.labels.truncate(MAX_VALUES);
    filters.excluded_labels.truncate(MAX_VALUES);
    filters
}

fn menu_author(author: Option<&str>) -> Option<String> {
    author.map(|author| if is_me(author) { "me".to_owned() } else { author.to_owned() })
}

/// What the Filters menu shows as chosen: a typed qualifier stands in for the menu's own value.
pub fn shown(typed: &Filters, menu: &Filters) -> Filters {
    let combined = combine(menu, typed);
    Filters {
        author: menu_author(combined.author.as_deref()),
        labels: menu.labels.clone(),
        excluded_labels: menu.excluded_labels.clone(),
        ..combined
    }
}

/// Picking another menu value takes the matching typed qualifier out of the search, where it
/// would keep outranking the menu. A reset replaces every one of them.
pub fn change(query: &str, menu: &Filters, next: Filters, reset: bool) -> (String, Filters) {
    let shown = shown(&parse(query).filters, menu);
    let author = reset || menu_author(next.author.as_deref()) != shown.author;
    let draft = reset || next.draft != shown.draft;
    let review = reset || next.review != shown.review;
    let checks = reset || next.checks != shown.checks;
    let mut rest = query.to_owned();
    let mut cut = false;
    // From the end, so the spans before each cut stay true. Text the tokens skip stays as typed.
    for range in tokens(query).into_iter().rev() {
        let typed = parse(&query[range.clone()]).filters;
        if (author && typed.author.is_some())
            || (draft && typed.draft.is_some())
            || (review && typed.review.is_some())
            || (checks && typed.checks.is_some())
        {
            rest = format!("{}{}", &rest[..range.start], rest[range.end..].trim_start());
            cut = true;
        }
    }
    let filters = Filters {
        author: if author { next.author } else { menu.author.clone() },
        draft: if draft { next.draft } else { menu.draft },
        review: if review { next.review } else { menu.review },
        checks: if checks { next.checks } else { menu.checks },
        ..next
    };
    (if cut { rest.trim().to_owned() } else { rest }, filters)
}

pub fn fits(entry: &Entry, filters: &Filters, viewer: Option<&str>) -> bool {
    let holds = |label: &String| entry.labels.iter().any(|held| lower(&held.name) == lower(label));
    let author = |wanted: &String| {
        let wanted = match viewer {
            Some(viewer) if is_me(wanted.trim()) => viewer,
            _ => wanted.trim(),
        };
        entry.author.as_ref().is_some_and(|a| a.login.to_lowercase() == wanted.to_lowercase())
    };
    filters.draft.is_none_or(|draft| entry.is_draft == (draft == Draft::Only))
        && filters.review.is_none_or(|review| match review {
            Review::None => entry.review_decision.is_none(),
            review => entry.review_decision == Some(review),
        })
        // A row whose checks the host did not send cannot be ruled out.
        && filters.checks.is_none_or(|c| entry.checks_state.is_none_or(|state| state == c))
        && filters.labels.iter().all(|group| group.iter().any(holds))
        && !filters.excluded_labels.iter().any(holds)
        && filters.author.as_ref().is_none_or(author)
}

/// Whether a loaded row matches free text, for a host that cannot search.
pub fn matches(entry: &Entry, text: &str) -> bool {
    let text = fold(text.trim());
    if text.is_empty() {
        return true;
    }
    let hay = fold(&format!(
        "#{} {} {} {} {}",
        entry.number,
        entry.title,
        entry.repository,
        entry.head_branch,
        entry.author_login()
    ));
    text.split_whitespace().all(|term| hay.contains(term))
}

/// How well a row answers a search. Ten and below means nothing on the row shows why.
pub fn score(entry: &Entry, text: &str) -> i32 {
    let needle = fold(text.trim());
    if needle.is_empty() {
        return 0;
    }
    if needle.strip_prefix('#').unwrap_or(&needle) == entry.number.to_string() {
        return 100;
    }
    let title = fold(&entry.title);
    let mut terms = needle.split_whitespace();
    let several = needle.contains(char::is_whitespace);
    match () {
        () if title == needle => 90,
        () if title.contains(&needle) => 80,
        () if several && terms.clone().all(|term| title.contains(term)) => 70,
        () if fold(&entry.head_branch).contains(&needle) => 60,
        () if fold(entry.author_login()).contains(&needle) => 50,
        () if fold(&entry.repository).contains(&needle) => 40,
        () if terms.any(|term| title.contains(term)) => 30,
        () => 10,
    }
}

#[cfg(test)]
mod tests;
