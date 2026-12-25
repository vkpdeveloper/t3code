//! Which threads an `@` query finds and in what order. A port of the thread search in
//! `packages/shared/src/paletteSearch.ts` for one word, as an `@` query never holds a space.

use std::cmp::Ordering;

use t3_store::{Thread, Timestamp};

use crate::fold::{
    fold_char, is_alphanumeric, is_letter, is_mark, is_number, is_symbol, nfc, query_words,
};

const WHOLE_WORD: f64 = 1.0;
/// A title equal to the query, or a link the query names.
const WHOLE_NAME: f64 = 1.5;
const PREFIX: f64 = 0.7;
const JOINED_WORDS: f64 = 0.6;
const REFERENCE: f64 = 0.6;
const TYPO: f64 = 0.45;
const MID_WORD: f64 = 0.3;
const BRANCH: f64 = 0.6;
const PULL_REQUEST_TITLE: f64 = 0.5;
const REFERENCE_LENGTH: usize = 8;
/// The app only searches the titles of a thread's latest pull requests.
const PULL_REQUEST_TITLES: usize = 3;

const USE_LIMIT: f64 = 2.5;
const HALF_LIFE_MS: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// The best `limit` threads for `query`.
pub fn find<T>(threads: Vec<(&Thread, T)>, query: &str, now: Timestamp, limit: usize) -> Vec<T> {
    let query = Query::new(query);
    if query.whole.is_empty() {
        return Vec::new();
    }
    let rank = |typos| -> Vec<(Match, usize)> {
        let scored = threads.iter().enumerate();
        scored
            .filter_map(|(at, (thread, _))| Some((query.score(thread, now, typos)?, at)))
            .collect()
    };
    let mut found = rank(false);
    // Near misses are noise beside a real match.
    if !found.iter().any(|(found, _)| found.strong) {
        found = rank(true);
    }
    found.sort_by(|(a, left), (b, right)| a.compare(b).then(left.cmp(right)));
    found.truncate(limit);
    let mut threads: Vec<Option<T>> = threads.into_iter().map(|(_, item)| Some(item)).collect();
    found.into_iter().filter_map(|(_, at)| threads[at].take()).collect()
}

struct Match {
    linked: bool,
    quality: f64,
    whole_words: bool,
    /// Found at the start of a word.
    strong: bool,
    settled: bool,
    used: f64,
}

impl Match {
    fn class(&self) -> u8 {
        match self.quality {
            quality if quality >= WHOLE_NAME => 3,
            quality if quality >= PREFIX => 2,
            quality if quality >= 0.4 => 1,
            _ => 0,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        let score = |found: &Self| found.quality * found.used.min(USE_LIMIT);
        (other.linked.cmp(&self.linked))
            .then(other.class().cmp(&self.class()))
            .then(other.whole_words.cmp(&self.whole_words))
            .then(score(other).total_cmp(&score(self)))
            .then(self.settled.cmp(&other.settled))
            .then(other.used.total_cmp(&self.used))
    }
}

struct Query {
    whole: String,
    word: Vec<char>,
}

impl Query {
    fn new(query: &str) -> Self {
        let whole = query_words(query);
        let word = whole.trim_start_matches('#');
        let word = without_worktree_prefix(word).chars().collect();
        Self { whole, word }
    }

    fn score(&self, thread: &Thread, now: Timestamp, typos: bool) -> Option<Match> {
        let settled = thread.settled_override.as_deref() == Some("settled");
        let found = |linked, quality, strong| Match {
            linked,
            quality,
            whole_words: self.word.len() >= 3 && quality >= WHOLE_WORD,
            strong,
            settled,
            used: used(thread, now),
        };
        if self.names_a_link_of(thread) {
            return Some(Match { whole_words: true, ..found(true, WHOLE_NAME, true) });
        }
        let quality = self.quality(thread, typos);
        if quality > 0.0 {
            return Some(found(false, quality, quality >= PREFIX || self.starts_a_word(thread)));
        }
        self.names_an_id_of(thread).then(|| found(false, REFERENCE, true))
    }

    fn quality(&self, thread: &Thread, typos: bool) -> f64 {
        if self.word.is_empty() {
            return 0.0;
        }
        let title = Field::new(&thread.title);
        let mut best = title.find(&self.word, typos, true);
        if title.text == self.word {
            best += 0.5;
        }
        for (field, weight) in fields(thread) {
            best = best.max(field.find(&self.word, typos, false) * weight);
        }
        best
    }

    /// A match in a branch or a pull request's title counts less, but is no near miss.
    fn starts_a_word(&self, thread: &Thread) -> bool {
        fields(thread).any(|(field, _)| field.find(&self.word, false, false) >= PREFIX)
    }

    /// `#12`, `ENG-7`, `owner/repo#12` or a link, when it is one of the thread's own.
    fn names_a_link_of(&self, thread: &Thread) -> bool {
        let link = item_link(&self.whole);
        let number = self.whole.trim_start_matches('#');
        let names = |key: &str, scope: &str, url: &str| {
            let key = key.trim_start_matches('#').to_lowercase();
            number == key
                || self.whole == format!("{}#{key}", scope.to_lowercase())
                || link.as_ref().is_some_and(|link| Some(link) == item_link(url).as_ref())
        };
        pull_requests(thread).any(|pr| names(&pr.number.to_string(), &pr.repository, &pr.url))
            || thread.issues.iter().any(|issue| names(&issue.display_key, &issue.scope, &issue.url))
    }

    /// Part of a thread's id or a pull request's link. Short parts would find every thread.
    fn names_an_id_of(&self, thread: &Thread) -> bool {
        if self.whole.chars().count() < REFERENCE_LENGTH {
            return false;
        }
        let anywhere = self.whole.contains(is_number);
        let names = |text: &str| {
            let text = text.to_lowercase();
            if anywhere { text.contains(&self.whole) } else { text.starts_with(&self.whole) }
        };
        names(&thread.id) || pull_requests(thread).any(|pr| names(&pr.url))
    }
}

fn pull_requests(thread: &Thread) -> impl Iterator<Item = &t3_store::PullRequestLink> {
    thread.pull_requests.iter().flatten().filter(|pr| &*pr.source != "stack-dismissed")
}

fn fields(thread: &Thread) -> impl Iterator<Item = (Field, f64)> {
    let numbers = pull_requests(thread).map(|pr| (Field::new(&format!("#{}", pr.number)), 1.0));
    let mut latest: Vec<_> = pull_requests(thread).collect();
    latest.sort_by_key(|pr| std::cmp::Reverse(pr.linked_at));
    let titles = latest.into_iter().filter_map(|pr| pr.snapshot.as_ref()).take(PULL_REQUEST_TITLES);
    let titles = titles.map(|pr| (Field::new(&pr.title), PULL_REQUEST_TITLE));
    let branch = thread.branch.as_deref();
    let branch = branch.map(|branch| (Field::new(without_worktree_prefix(branch)), BRANCH));
    numbers.chain(titles).chain(branch)
}

/// Most branches start with the app's own prefix, which would match nearly every thread.
fn without_worktree_prefix(branch: &str) -> &str {
    let named = ["t3/", "t3code/"].iter().find_map(|prefix| branch.strip_prefix(prefix));
    let flat = branch.strip_prefix("t3-").filter(|hex| {
        hex.len() == 8 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    });
    named.filter(|rest| !rest.is_empty()).or(flat).unwrap_or(branch)
}

/// A pull request's or issue's address, without the scheme and anything past its number.
fn item_link(url: &str) -> Option<String> {
    let url = url.to_lowercase();
    let url = url.split("://").last()?.split(['?', '#']).next()?;
    let parts: Vec<&str> = url.split('/').collect();
    let routes = ["pull", "pulls", "pull-requests", "issue", "issues", "merge_requests"];
    let at = parts.windows(2).rposition(|pair| {
        routes.contains(&pair[0]) && pair[1].contains(|c: char| c.is_ascii_digit())
    })?;
    Some(parts[..at + 2].join("/"))
}

/// How much a thread is used, from 0.65 for one nobody has looked at.
fn used(thread: &Thread, now: Timestamp) -> f64 {
    let authored = thread.latest_user_authored_message_at;
    if thread.latest_user_message_at.is_some() && authored.is_none() && thread.opens.is_none() {
        return 0.65;
    }
    let now = now.0 as f64;
    let decay = |at: f64| (-(now - at).max(0.0) / HALF_LIFE_MS).exp2();
    let active = authored.or(thread.latest_user_message_at).unwrap_or(thread.created_at);
    let opens = thread.opens.as_ref().map_or(0.0, |opens| {
        0.5 * (1.0 + opens.score * decay(opens.scored_at.unwrap_or(opens.opened_at))).log2()
    });
    let pinned = if thread.pinned_at.is_some() { 0.15 } else { 0.0 };
    let settled = if thread.settled_override.as_deref() == Some("settled") { 0.15 } else { 0.0 };
    1.0 + decay(active.0 as f64) + opens + pinned - settled
}

/// A text folded for search, with the places where its words start.
struct Field {
    text: Vec<char>,
    starts: Vec<bool>,
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}')
}

fn starts_word(before: Option<char>, previous: Option<char>, c: char, next: Option<char>) -> bool {
    let Some(previous) = previous else { return is_alphanumeric(c) || is_symbol(c) };
    let apostrophe = matches!(previous, '\'' | '’') && before.is_some_and(is_alphanumeric);
    (is_alphanumeric(c) || is_symbol(c))
        && !apostrophe
        && (!(is_alphanumeric(previous) || is_mark(previous))
            || (previous.is_lowercase() && c.is_uppercase())
            // The last capital of an acronym starts the next word: "JSONSchema".
            || (previous.is_uppercase() && c.is_uppercase() && next.is_some_and(char::is_lowercase))
            || is_number(previous) != is_number(c)
            || is_cjk(c))
}

impl Field {
    fn new(source: &str) -> Self {
        let source: Vec<char> = nfc(source).chars().collect();
        let at = |i: usize| source.get(i).copied();
        let start = |(i, c): (usize, &char)| {
            let before = i.checked_sub(2).and_then(at);
            starts_word(before, i.checked_sub(1).and_then(at), *c, at(i + 1))
        };
        let starts = source.iter().enumerate().map(start).collect();
        Self { text: source.into_iter().map(fold_char).collect(), starts }
    }

    fn in_word(&self, at: usize) -> bool {
        self.text.get(at).is_some_and(|c| is_alphanumeric(*c) || is_mark(*c))
    }

    fn word_end(&self, start: usize) -> usize {
        (start + 1..).find(|at| !self.in_word(*at) || self.starts[*at]).unwrap()
    }

    fn run_end(&self, start: usize) -> usize {
        (start..).find(|at| !self.in_word(*at)).unwrap()
    }

    /// 0 when `word` is not here. Only a thread's title is read loosely: inside a branch,
    /// "arch" in "search" is junk.
    fn find(&self, word: &[char], typos: bool, title: bool) -> f64 {
        let mut best: f64 = 0.0;
        // ".ts" brings its own boundary.
        let bounded = word.first().is_some_and(|c| !is_alphanumeric(*c));
        for at in 0..(self.text.len() + 1).saturating_sub(word.len()) {
            if !self.text[at..].starts_with(word) {
                continue;
            }
            let end = at + word.len();
            if self.starts[at] || bounded {
                if !self.in_word(end) || self.starts[end] {
                    return WHOLE_WORD;
                }
                let run = (self.run_end(end) - at) as f64;
                best = best.max(PREFIX + 0.2 * word.len() as f64 / run);
            } else if title && word.len() >= 4 {
                best = best.max(MID_WORD);
            }
        }
        if best > MID_WORD {
            return best;
        }
        if title && self.has_joined(word) {
            return JOINED_WORDS;
        }
        if typos && self.has_typo_of(word) {
            return TYPO;
        }
        best
    }

    /// "vscode" for "VS Code". A few letters of two short words are noise inside a title ("inth"
    /// in "in thread"), so those count only at its start.
    fn has_joined(&self, word: &[char]) -> bool {
        let first = self.starts.iter().position(|start| *start);
        (0..self.text.len()).filter(|at| self.starts[*at]).any(|start| {
            let (mut at, mut rest, mut words, mut short) = (start, word, 0, false);
            while at < self.text.len() {
                let end = self.word_end(at);
                let name = &self.text[at..end];
                if rest.len() <= name.len() {
                    let whole = rest.len() == name.len();
                    return words > 0
                        && name.starts_with(rest)
                        && (whole || rest.len() >= 3 || Some(start) == first || !short);
                }
                if !rest.starts_with(name) {
                    return false;
                }
                rest = &rest[name.len()..];
                short |= name.len() < 3;
                words += 1;
                let next = end + 1;
                let contraction = self.text.get(end) == Some(&'\'')
                    && self.in_word(next)
                    && self.text[next..self.word_end(next)].starts_with(rest);
                at = if contraction {
                    next
                } else {
                    (end..self.text.len()).find(|at| self.starts[*at]).unwrap_or(self.text.len())
                };
            }
            false
        })
    }

    fn has_typo_of(&self, word: &[char]) -> bool {
        // Different pull request numbers must stay apart.
        if word.len() < 3 || !word.iter().any(|c| is_letter(*c)) {
            return false;
        }
        let short = word.len() <= 4;
        (0..self.text.len()).filter(|at| self.starts[*at]).any(|start| {
            let name = &self.text[start..self.run_end(start)];
            let swapped =
                word.len() > 3 && name.first() == word.get(1) && name.get(1) == word.first();
            if name.first() != word.first() && !swapped {
                return false;
            }
            let near = |length: usize| {
                length <= name.len() && within_one_edit(word, &name[..length], short)
            };
            near(word.len()) || (!short && near(word.len() - 1)) || near(word.len() + 1)
        })
    }
}

/// One letter changed, added, left out or swapped with its neighbour.
fn within_one_edit(a: &[char], b: &[char], swap_only: bool) -> bool {
    if swap_only && a.len() != b.len() {
        return false;
    }
    let same = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[same..], &b[same..]);
    if a.is_empty() && b.is_empty() {
        return !swap_only;
    }
    if a.len() == b.len() {
        let swapped = a.len() > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..];
        return swapped || (!swap_only && a[1..] == b[1..]);
    }
    if a.len() > b.len() { a[1..] == *b } else { *a == b[1..] }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    const NOW: i64 = 1_800_000_000_000;

    fn thread(id: &str, title: &str, more: Value) -> Thread {
        let at = Timestamp(NOW).to_iso();
        let mut thread = json!({
            "id": id, "title": title, "projectId": "p", "createdAt": at, "updatedAt": at,
            "latestUserMessageAt": at, "latestUserAuthoredMessageAt": at,
        });
        let fields = thread.as_object_mut().unwrap();
        fields.extend(more.as_object().cloned().unwrap_or_default());
        serde_json::from_value(thread).unwrap()
    }

    fn found(threads: &[Thread], query: &str) -> Vec<String> {
        let threads = threads.iter().map(|thread| (thread, thread.id.to_string())).collect();
        find(threads, query, Timestamp(NOW), 5)
    }

    #[test]
    fn a_word_start_beats_a_mid_word_hit_and_typos_come_last() {
        let threads = [
            thread("mid", "Remodeling", json!(null)),
            thread("prefix", "Models in the picker", json!(null)),
            thread("whole", "Pick a model", json!(null)),
        ];
        assert_eq!(found(&threads, "model"), ["whole", "prefix", "mid"]);
        assert_eq!(found(&threads, "modle"), ["prefix", "whole"]);
        assert_eq!(found(&threads, "del"), Vec::<String>::new());
    }

    #[test]
    fn joined_words_and_camel_case_are_found() {
        let threads = [
            thread("vs", "Open in VS Code", json!(null)),
            thread("camel", "Parse JSONSchema", json!(null)),
            thread("noise", "Words in thread", json!(null)),
        ];
        assert_eq!(found(&threads, "vscode"), ["vs"]);
        assert_eq!(found(&threads, "schema"), ["camel"]);
        assert_eq!(found(&threads, "inth"), Vec::<String>::new());
    }

    #[test]
    fn a_linked_pull_request_leads_and_the_app_branch_prefix_is_ignored() {
        let at = Timestamp(NOW).to_iso();
        let link = json!({ "pullRequests": [{
            "host": "github.com", "repository": "o/r", "number": 12, "source": "manual",
            "url": "https://github.com/o/r/pull/12", "linkedAt": at,
        }]});
        let threads = [
            thread("mentions", "Port 12 is busy", json!(null)),
            thread("linked", "Fix sync", link),
            thread("branch", "Other", json!({ "branch": "t3/retry-sync" })),
        ];
        assert_eq!(found(&threads, "#12"), ["linked", "mentions"]);
        assert_eq!(found(&threads, "o/r#12"), ["linked"]);
        assert_eq!(found(&threads, "github.com/o/r/pull/12/files"), ["linked"]);
        assert_eq!(found(&threads, "retry"), ["branch"]);
        assert_eq!(found(&threads, "t3"), Vec::<String>::new());
    }

    #[test]
    fn used_threads_come_first_among_equals() {
        let threads = [
            thread("automated", "Nightly sync", json!({ "latestUserAuthoredMessageAt": null })),
            thread("settled", "Quick sync", json!({ "settledOverride": "settled" })),
            thread("pinned", "Other sync", json!({ "pinnedAt": Timestamp(NOW).to_iso() })),
        ];
        assert_eq!(found(&threads, "sync"), ["pinned", "settled", "automated"]);
    }
}
