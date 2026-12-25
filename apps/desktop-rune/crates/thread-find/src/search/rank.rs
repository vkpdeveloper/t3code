//! Which threads match a query by name, and in what order.

use std::ops::Range;
use std::sync::Arc;

use t3_core::ThreadRef;
use t3_store::{Actor, Id, Thread, Timestamp};

use super::words::{Field, Loose, WHOLE, fold};

const HALF_LIFE: f64 = 14.0 * 24.0 * 60.0 * 60.0 * 1000.0;
const FILLER: [&str; 11] = ["a", "an", "and", "for", "in", "of", "on", "the", "to", "with", "or"];

/// What someone typed, ready to match.
pub(crate) struct Typed {
    pub text: String,
    phrase: Vec<char>,
    tokens: Vec<Vec<char>>,
    /// The words were in quotes, so they have to sit together.
    exact: bool,
}

impl Typed {
    pub fn new(query: &str) -> Self {
        let text = query.trim().to_lowercase();
        let quoted = text.strip_prefix(['"', '“']).and_then(|rest| rest.strip_suffix(['"', '”']));
        let quoted = quoted.map(str::trim).filter(|inside| !inside.is_empty());
        let exact = quoted.is_some();
        let plain = quoted.unwrap_or_else(|| without_kind(&text));
        let phrase = fold(&plain.split_whitespace().collect::<Vec<_>>().join(" "));
        let word = |word: &[char]| (!word.is_empty()).then(|| word.to_vec());
        let mut tokens: Vec<Vec<char>> = phrase.split(|c| *c == ' ').filter_map(word).collect();
        let filler =
            |token: &Vec<char>| FILLER.iter().any(|word| token.iter().copied().eq(word.chars()));
        if !exact && !tokens.iter().all(filler) {
            tokens.retain(|token| !filler(token));
        }
        Self { text, phrase, tokens, exact }
    }

    pub fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }
}

/// "pr 12" and "#12" look for 12, and "t3/fix-row" for the branch without its prefix.
fn without_kind(query: &str) -> &str {
    let number =
        |rest: &str| rest.trim_start_matches('#').starts_with(|c: char| c.is_ascii_digit());
    for kind in ["pull request", "pull", "pr"] {
        if let Some(rest) =
            query.strip_prefix(kind).map(str::trim_start).filter(|rest| number(rest))
        {
            return rest.trim_start_matches('#');
        }
    }
    branch_name(query.trim_start_matches('#').trim_start())
}

fn branch_name(branch: &str) -> &str {
    let rest =
        branch.strip_prefix("t3/").or_else(|| branch.strip_prefix("t3code/")).unwrap_or(branch);
    match rest.strip_prefix("t3-").and_then(|rest| rest.split_at_checked(8)) {
        Some((id, rest)) if id.chars().all(|c| c.is_ascii_hexdigit()) => {
            rest.trim_start_matches('-')
        }
        _ => rest,
    }
}

/// A thread's names, folded once per change of the thread.
#[derive(Clone, Debug)]
pub(crate) struct Names {
    title: Field,
    branch: Field,
    project: Field,
    environment: Option<Field>,
    pull_requests: Vec<(u64, Field)>,
    pull_request_titles: Vec<Field>,
}

impl Names {
    pub fn new(thread: &Thread, project: &str, environment: Option<&str>) -> Self {
        let mut linked: Vec<_> = thread.shown_pull_requests().collect();
        linked.sort_by_key(|link| std::cmp::Reverse(link.linked_at));
        let found = [&thread.linked_pull_request, &thread.branch_pull_request];
        let found = found.into_iter().flatten().map(|link| link.number);
        let mut numbers: Vec<u64> = linked.iter().map(|link| link.number).chain(found).collect();
        numbers.sort_unstable();
        numbers.dedup();
        let titles = linked.iter().filter_map(|link| link.snapshot.as_ref()).take(3);
        Self {
            title: Field::new(&thread.title),
            branch: Field::new(branch_name(thread.branch.as_deref().unwrap_or_default())),
            project: Field::new(project),
            environment: environment.map(Field::new),
            pull_requests: numbers.iter().map(|n| (*n, Field::new(&n.to_string()))).collect(),
            pull_request_titles: titles.map(|snapshot| Field::new(&snapshot.title)).collect(),
        }
    }
}

/// A thread found by its names.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub thread: ThreadRef,
    /// Bytes of the title that matched.
    pub title: Vec<Range<usize>>,
    /// The linked pull request whose number matched.
    pub pull_request: Option<u64>,
    /// Only the project or environment name matched.
    pub context_only: bool,
    linked: bool,
    class: u8,
    whole_words: usize,
    score: f64,
    settled: bool,
    pull: f64,
}

/// Threads whose names match, best first.
pub(crate) fn rank<'a>(
    typed: &Typed,
    threads: impl Iterator<Item = (ThreadRef, &'a Arc<Thread>, &'a Names)> + Clone,
    now: Timestamp,
) -> Vec<Hit> {
    let pass = |typo: bool| -> Vec<Hit> {
        let hit = |(id, thread, names): (ThreadRef, &'a Arc<Thread>, &'a Names)| {
            score(typed, id, thread, names, typo, now)
        };
        threads.clone().filter_map(hit).collect()
    };
    let mut hits = pass(false);
    if !typed.exact && !hits.iter().any(|hit| hit.linked || hit.class > 0) {
        hits = pass(true);
    }
    hits.sort_by(|a, b| {
        let key = |hit: &Hit| (hit.linked, hit.class.min(2), hit.whole_words);
        key(b)
            .cmp(&key(a))
            .then(b.score.total_cmp(&a.score))
            .then(a.settled.cmp(&b.settled))
            .then(b.pull.total_cmp(&a.pull))
    });
    hits
}

fn score(
    typed: &Typed,
    id: ThreadRef,
    thread: &Thread,
    names: &Names,
    typo: bool,
    now: Timestamp,
) -> Option<Hit> {
    let linked = names_link(&typed.text, thread);
    let found = if typed.exact { phrase(typed, names) } else { words(typed, names, typo) };
    let found = found.or_else(|| {
        let known = linked || names_thread(&typed.text, &thread.id);
        known.then(|| Match { quality: 0.6, ..Match::default() })
    })?;
    let pull = pull(thread, now);
    Some(Hit {
        thread: id,
        title: merged(found.title.iter().map(|at| names.title.source(at)).collect()),
        pull_request: found.pull_request,
        context_only: found.context_only && !linked,
        linked,
        class: if found.quality >= 0.7 { 2 } else { u8::from(found.quality >= 0.4) },
        whole_words: found.whole_words,
        score: f64::from(found.quality) * pull.min(2.5),
        settled: thread.is_settled(),
        pull,
    })
}

#[derive(Default)]
struct Match {
    quality: f32,
    title: Vec<Range<usize>>,
    pull_request: Option<u64>,
    whole_words: usize,
    context_only: bool,
}

fn phrase(typed: &Typed, names: &Names) -> Option<Match> {
    let several = typed.tokens.len() > 1;
    let bonus = |field: &Field| if field.is_named(&typed.phrase) { 0.5 } else { 0.0 };
    if let Some(at) = names.title.phrase(&typed.phrase) {
        let quality = 1.0 + bonus(&names.title) + if several { 0.25 } else { 0.0 };
        return Some(Match {
            quality,
            title: vec![at],
            whole_words: typed.tokens.len(),
            ..Match::default()
        });
    }
    let branch = (&names.branch, 0.6, false);
    let titles = names.pull_request_titles.iter().map(|title| (title, 0.5, false));
    let context = [Some(&names.project), names.environment.as_ref()];
    let context = context.into_iter().flatten().map(|field| (field, 0.25, true));
    let mut fields = std::iter::once(branch).chain(titles).chain(context);
    let (field, weight, context_only) =
        fields.find(|(field, ..)| field.phrase(&typed.phrase).is_some())?;
    let whole_words = typed.tokens.len();
    Some(Match { quality: weight + bonus(field), context_only, whole_words, ..Match::default() })
}

/// Every word has to match somewhere, each counting the best place it does.
fn words(typed: &Typed, names: &Names, typo: bool) -> Option<Match> {
    let in_title = Loose { inside: true, typo };
    let elsewhere = Loose { inside: false, typo };
    let context = |token: &[char]| {
        let fields = [Some(&names.project), names.environment.as_ref()];
        fields
            .into_iter()
            .flatten()
            .filter_map(|field| field.best(token, elsewhere))
            .map(|hit| hit.0)
            .max_by(f32::total_cmp)
    };
    let mut found = Match { context_only: true, ..Match::default() };
    let mut unplaced = Vec::new();
    for token in &typed.tokens {
        let title = names.title.best(token, in_title);
        let pull_request = names.pull_requests.iter().find_map(|(number, field)| {
            field.best(token, Loose::default()).map(|hit| (hit.0, *number))
        });
        let branch = names.branch.best(token, elsewhere).map(|hit| (hit.0 * 0.6, hit.0));
        let titles =
            names.pull_request_titles.iter().filter_map(|field| field.best(token, elsewhere));
        let titles = titles.map(|hit| (hit.0 * 0.5, hit.0)).max_by(|a, b| a.0.total_cmp(&b.0));
        let around = context(token).map(|hit| (hit * 0.25, hit));

        let named = title.as_ref().map(|hit| (hit.0, hit.0));
        let numbered = pull_request.map(|hit| (hit.0, hit.0));
        let own = [named, numbered, branch, titles].into_iter().flatten();
        let own = own.max_by(|a, b| a.0.total_cmp(&b.0));
        let best = own.into_iter().chain(around).max_by(|a, b| a.0.total_cmp(&b.0))?;
        found.quality += best.0;
        found.whole_words += usize::from(best.1 >= WHOLE);
        found.context_only &= own.is_none();
        if title.is_none() && around.is_none() {
            unplaced.push(token);
        }
        found.title.extend(title.map(|hit| hit.1));
        if named.is_none() {
            found.pull_request = found.pull_request.or(pull_request.map(|hit| hit.1));
        }
    }
    found.quality /= typed.tokens.len() as f32;
    // Words scattered over a branch, a pull request and a project say little about a thread.
    if typed.tokens.len() > 1 && found.title.is_empty() && !found.context_only {
        let holds = |field: &Field, tokens: &[&Vec<char>]| {
            tokens.iter().all(|token| field.best(token, elsewhere).is_some())
        };
        let all: Vec<_> = typed.tokens.iter().collect();
        let mut fields = std::iter::once(&names.branch).chain(&names.pull_request_titles);
        let explained = fields.any(|field| holds(field, &all) || holds(field, &unplaced));
        if !explained && found.pull_request.is_none() {
            return None;
        }
    }
    if names.title.is_named(&typed.phrase) {
        found.quality += 0.5;
    } else if typed.tokens.len() > 1 && names.title.contains(&typed.phrase) {
        found.quality += 0.25;
    }
    Some(found)
}

/// Whether the query is the name of a pull request or issue linked to the thread.
fn names_link(query: &str, thread: &Thread) -> bool {
    let bare = without_kind(query);
    let number = bare.trim_start_matches('#').parse::<u64>().ok();
    let scoped = query
        .rsplit_once('#')
        .and_then(|(repository, n)| Some((repository, n.parse::<u64>().ok()?)));
    let is = |n: u64, repository: &str, url: &str| {
        number == Some(n)
            || url.eq_ignore_ascii_case(query.trim_end_matches('/'))
            || scoped.is_some_and(|(scope, m)| m == n && scope.eq_ignore_ascii_case(repository))
    };
    let found = [&thread.linked_pull_request, &thread.branch_pull_request];
    found.into_iter().flatten().any(|link| is(link.number, &link.repository, &link.url))
        || thread.shown_pull_requests().any(|link| is(link.number, &link.repository, &link.url))
        || thread.issues.iter().any(|issue| {
            issue.display_key.eq_ignore_ascii_case(query)
                || issue.url.eq_ignore_ascii_case(query)
                || scoped.is_some_and(|(scope, n)| {
                    scope.eq_ignore_ascii_case(&issue.scope) && issue.key == n.to_string()
                })
        })
}

fn names_thread(query: &str, id: &Id) -> bool {
    let id = id.to_lowercase();
    query.len() >= 8
        && (id.starts_with(query)
            || query.contains(|c: char| c.is_ascii_digit()) && id.contains(query))
}

/// How likely the thread is wanted at all: recent, often opened, pinned.
pub(crate) fn pull(thread: &Thread, now: Timestamp) -> f64 {
    let untouched = thread.latest_user_message_at.is_some()
        && thread.latest_user_authored_message_at.is_none()
        && thread.opens.is_none()
        && thread.created_by != Actor::User;
    if untouched {
        return 0.65;
    }
    let decay = |since: f64| 0.5_f64.powf((now.0 as f64 - since).max(0.0) / HALF_LIFE);
    let opens = thread
        .opens
        .as_ref()
        .map_or(0.0, |opens| opens.score * decay(opens.scored_at.unwrap_or(opens.opened_at)));
    1.0 + decay(thread.active_at().0 as f64)
        + 0.5 * (1.0 + opens).log2()
        + if thread.is_pinned() { 0.15 } else { 0.0 }
        - if thread.is_settled() { 0.15 } else { 0.0 }
}

/// Sorted, with ranges that touch or overlap made one.
pub(crate) fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut out: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;
    use serde_json::{Value, json};

    use super::*;

    fn found(query: &str, threads: &[Value]) -> Vec<String> {
        let now = Timestamp::now();
        let threads: Vec<_> = threads
            .iter()
            .map(|value| Arc::new(Thread::deserialize(value.clone()).unwrap()))
            .collect();
        let names: Vec<_> = threads.iter().map(|t| Names::new(t, "atlas", None)).collect();
        let rows = threads.iter().zip(&names).map(|(thread, names)| {
            let id = ThreadRef { environment: "local".into(), thread: thread.id.clone() };
            (id, thread, names)
        });
        let hits = rank(&Typed::new(query), rows, now);
        hits.into_iter().map(|hit| hit.thread.thread.to_string()).collect()
    }

    fn thread(id: &str, title: &str, days: i64, more: Value) -> Value {
        let at = Timestamp::now().plus(-days * 24 * 60 * 60 * 1000);
        let mut value = json!({
            "id": id, "projectId": "p", "title": title, "createdBy": "user",
            "createdAt": at, "updatedAt": at, "latestUserMessageAt": at,
        });
        for (key, field) in more.as_object().into_iter().flatten() {
            value[key] = field.clone();
        }
        value
    }

    #[test]
    fn orders_by_how_well_then_how_recently() {
        let rows = [
            thread("old", "Fix the sidebar", 90, json!({})),
            thread("new", "Fix the sidebar scroll", 1, json!({})),
            thread("branch", "Another job", 0, json!({ "branch": "t3/sidebar-fix" })),
            thread("none", "Write docs", 0, json!({})),
        ];
        assert_eq!(found("sidebar", &rows), ["new", "old", "branch"]);
        assert_eq!(found("\"sidebar scroll\"", &rows), ["new"]);
        assert_eq!(found("sidbear", &rows)[..2], ["new", "old"]);
        assert!(found("sidebar docs", &rows).is_empty());
    }

    #[test]
    fn a_named_pull_request_comes_first() {
        let link = |number: u64| {
            json!({ "pullRequests": [{
                "host": "github.com", "repository": "acme/atlas", "number": number,
                "url": format!("https://github.com/acme/atlas/pull/{number}"),
                "source": "created", "linkedAt": Timestamp::now(),
            }] })
        };
        let rows = [
            thread("title", "Close 12 issues", 0, json!({})),
            thread("linked", "Tidy up", 60, link(12)),
            thread("other", "Tidy up more", 0, link(120)),
        ];
        for query in ["#12", "pr 12", "acme/atlas#12", "https://github.com/acme/atlas/pull/12"] {
            assert_eq!(found(query, &rows)[0], "linked", "{query}");
        }
    }
}
