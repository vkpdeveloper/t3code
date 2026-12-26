//! The list on the workflows page: open questions worked through one by one, or whole runs, and
//! where the selection goes from each.

use std::sync::Arc;

use crate::run::{Lists, Question, QuestionView, Reference, ReferenceKind, Run, Runs, is_web_url};

/// A question to decide, read once for the row and its preview.
#[derive(Clone, Debug)]
pub struct Ask {
    pub key: String,
    pub question: Arc<Question>,
    pub view: QuestionView,
    /// As its workflow declares it, else "".
    pub kind: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Issue,
    PullRequest,
    Other,
}

/// An open question with its run, or a whole piece of work with the first question open in it.
#[derive(Clone, Debug)]
pub struct Row {
    pub key: String,
    pub run: Option<Arc<Run>>,
    pub ask: Option<Ask>,
    pub item: Item,
}

impl Row {
    pub fn panel(run: &Arc<Run>) -> Self {
        Self {
            key: format!("run:{}", run.run_id),
            run: Some(run.clone()),
            ask: None,
            item: item(Some(run)),
        }
    }

    fn asking(runs: &Runs, question: &Arc<Question>) -> Self {
        let ask = ask(runs, question);
        let run = runs.run(&question.run_id).cloned();
        Self { key: ask.key.clone(), item: item(run.as_deref()), run, ask: Some(ask) }
    }

    pub fn title(&self) -> &str {
        let asks = self.ask.as_ref().map(|ask| ask.view.title.as_str());
        self.run.as_ref().map(|run| run.title.as_str()).or(asks).unwrap_or_default()
    }

    fn matches(&self, words: &[String]) -> bool {
        let mut hay = self.title().to_lowercase();
        let more = self.ask.iter().map(|ask| ask.view.title.as_str());
        let run = self.run.iter().flat_map(|run| {
            std::iter::once(run.workflow.as_str()).chain(run.tags.iter().map(String::as_str))
        });
        for part in more.chain(run) {
            hay.push(' ');
            hay.push_str(&part.to_lowercase());
        }
        words.iter().all(|word| hay.contains(word))
    }
}

fn ask(runs: &Runs, question: &Arc<Question>) -> Ask {
    Ask {
        key: question.key(),
        view: question.view(),
        kind: runs.listed_kind(question),
        question: Arc::clone(question),
    }
}

fn item(run: Option<&Run>) -> Item {
    let Some(subject) = run.and_then(|run| run.subject.as_ref()) else { return Item::Other };
    match &*subject.kind {
        "pullRequest" => return Item::PullRequest,
        "issue" => return Item::Issue,
        _ => {}
    }
    let parts: Vec<_> = subject.url.as_deref().unwrap_or_default().split('/').skip(3).collect();
    let numbered = |names: &[&str]| {
        parts.windows(2).any(|pair| {
            names.contains(&pair[0]) && pair[1].starts_with(|digit: char| digit.is_ascii_digit())
        })
    };
    match () {
        () if numbered(&["pull", "pulls"]) => Item::PullRequest,
        () if numbered(&["issues"]) => Item::Issue,
        () => Item::Other,
    }
}

#[derive(Default)]
pub struct Filter<'a> {
    pub text: &'a str,
    /// None for every kind of question.
    pub kind: Option<&'a str>,
    pub newest_first: bool,
}

impl Filter<'_> {
    fn words(&self) -> Vec<String> {
        self.text.split_whitespace().map(str::to_lowercase).collect()
    }
}

/// Every open question, with those of `kept` in their old places: answered or closed ones stay so
/// the rows around them do not move.
pub fn questions(runs: &Runs, kept: &[Row], filter: &Filter) -> Vec<Row> {
    let words = filter.words();
    let mut rows: Vec<_> = runs.questions.iter().map(|asked| Row::asking(runs, asked)).collect();
    for row in kept {
        if !rows.iter().any(|open| open.key == row.key) {
            rows.push(row.clone());
        }
    }
    rows.retain(|row| {
        let is = |kind| row.ask.as_ref().is_some_and(|ask| ask.kind == kind);
        filter.kind.is_none_or(is) && row.matches(&words)
    });
    rows.sort_by(|a, b| {
        let asked = |row: &Row| row.ask.as_ref().map(|ask| ask.question.asked_at);
        let order = asked(a).cmp(&asked(b));
        let order = if filter.newest_first { order.reverse() } else { order };
        order.then_with(|| a.key.cmp(&b.key))
    });
    rows
}

/// Whole runs in the order of `lists`, of one workflow when `workflow` names it.
pub fn whole_runs(runs: &Runs, lists: &Lists, workflow: Option<&str>, text: &str) -> Vec<Row> {
    let words = Filter { text, ..Default::default() }.words();
    let nodes = lists.all.iter().filter(|node| workflow.is_none_or(|name| node.involves(name)));
    let row = |node: &crate::run::Node| Row {
        key: format!("run:{}", node.run.run_id),
        run: Some(Arc::clone(&node.run)),
        ask: node.first_question().map(|asked| ask(runs, asked)),
        item: item(Some(&node.run)),
    };
    nodes.map(row).filter(|row| row.matches(&words)).collect()
}

/// Where the selection goes once `from` is resolved: the next open row after it, else the nearest
/// before it, else nowhere.
pub fn next<'a>(rows: &'a [Row], from: &str, is_open: impl Fn(&Row) -> bool) -> Option<&'a Row> {
    let Some(at) = rows.iter().position(|row| row.key == from) else {
        return rows.iter().find(|row| is_open(row));
    };
    let after = rows[at + 1..].iter().find(|row| is_open(row));
    after.or_else(|| rows[..at].iter().rfind(|row| is_open(row)))
}

/// The row `by` steps from `from`, skipping resolved ones. Stays at either end.
pub fn step<'a>(
    rows: &'a [Row],
    from: Option<&str>,
    by: isize,
    is_open: impl Fn(&Row) -> bool,
) -> Option<&'a Row> {
    let here = |row: &Row| Some(row.key.as_str()) == from;
    let open: Vec<_> = rows.iter().filter(|row| is_open(row) || here(row)).collect();
    let last = open.len().checked_sub(1)?;
    let at = open.iter().position(|row| here(row));
    let to = match at {
        Some(at) => at.saturating_add_signed(by).min(last),
        None if by > 0 => 0,
        None => last,
    };
    Some(open[to])
}

/// What a row links to: what the app opens itself, the run's subject first, and what only opens
/// on the web.
#[derive(Default)]
pub struct Links {
    pub in_app: Vec<Reference>,
    pub external: Vec<(String, String)>,
}

pub fn links(row: &Row, references: &[Reference]) -> Links {
    let mut found = Links::default();
    let mut all: Vec<&Reference> = Vec::new();
    for reference in row.run.iter().filter_map(|run| run.subject.as_ref()).chain(references) {
        if !all.iter().any(|other| other.same(reference)) {
            all.push(reference);
        }
    }
    // The run's own reading of its subject knows its state, which the list's does not.
    let known = |reference: &Reference| {
        references.iter().find(|other| other.same(reference)).unwrap_or(reference).clone()
    };
    let in_app = |reference: &&&Reference| reference.what() != ReferenceKind::Other;
    found.in_app = all.iter().filter(in_app).map(|reference| known(reference)).collect();
    let mut covered: Vec<&str> =
        found.in_app.iter().filter_map(|reference| reference.url.as_deref()).collect();
    let mut external = Vec::new();
    let asked = row.ask.iter().flat_map(|ask| &ask.view.links);
    let web = all.iter().filter(|reference| !in_app(reference)).filter_map(|reference| {
        Some((reference.label(), reference.url.as_deref().filter(|url| is_web_url(url))?))
    });
    for (label, url) in web.chain(asked.map(|(label, url)| (label.clone(), url.as_str()))) {
        if !covered.contains(&url) {
            covered.push(url);
            external.push((label, url.to_owned()));
        }
    }
    found.external = external;
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use t3_store::Timestamp;

    fn runs() -> Runs {
        let run = |id: &str, subject: Value| {
            json!({ "runId": id, "workflow": "review", "title": format!("Review {id}"),
                "status": "waiting", "tags": ["urgent"], "subject": subject, "startedAt": Timestamp(0).to_iso(),
                "updatedAt": Timestamp(0).to_iso() })
        };
        let ask = |id: &str, at: i64, kind: &str| {
            json!({ "runId": id, "name": "ship", "kind": kind, "askedAt": Timestamp(at).to_iso(),
                "request": { "title": format!("Ship {id}?"), "links": [
                    { "label": "Preview", "url": "https://preview.test" },
                    { "label": "Again", "url": "https://git.test/a/pull/7" } ] } })
        };
        let pull = json!({ "kind": "link", "key": "x", "url": "https://git.test/a/pull/7", "title": "Seven" });
        let whole = json!({
            "workflows": [{ "name": "review", "asks": [{ "kind": "merge", "label": "Merge" }] }],
            "runs": [run("a", pull), run("b", Value::Null), run("c", Value::Null)],
            "questions": [ask("a", 30, "merge"), ask("b", 10, "odd"), ask("c", 20, "merge")],
        });
        Runs::apply(None, whole).unwrap()
    }

    fn keys(rows: &[Row]) -> Vec<char> {
        rows.iter().map(|row| row.key.chars().next().unwrap()).collect()
    }

    #[test]
    fn the_queue_is_oldest_first_and_an_answered_row_keeps_its_place() {
        let mut runs = runs();
        let all = questions(&runs, &[], &Filter::default());
        assert_eq!(keys(&all), ['b', 'c', 'a']);
        runs.questions.retain(|asked| &*asked.run_id != "c");
        let rows = questions(&runs, &all[1..2], &Filter::default());
        assert_eq!(keys(&rows), ['b', 'c', 'a']);
        let merges = Filter { kind: Some("merge"), newest_first: true, text: "" };
        assert_eq!(keys(&questions(&runs, &all[1..2], &merges)), ['a', 'c']);
        let words = Filter { text: "URGENT ship a", ..Default::default() };
        assert_eq!(keys(&questions(&runs, &[], &words)), ['a']);
    }

    #[test]
    fn moving_on_skips_what_is_resolved_and_falls_back_to_what_is_before() {
        let rows = questions(&runs(), &[], &Filter::default());
        let open = |row: &Row| !row.key.starts_with('c');
        let key = |row: Option<&Row>| row.map(|row| row.key.chars().next().unwrap());
        assert_eq!(key(next(&rows, &rows[0].key, open)), Some('a'));
        assert_eq!(key(next(&rows, &rows[2].key, open)), Some('b'));
        assert_eq!(key(next(&rows, &rows[0].key, |_| false)), None);
        assert_eq!(key(step(&rows, Some(&rows[0].key), 1, open)), Some('a'));
        assert_eq!(key(step(&rows, Some(&rows[0].key), -1, open)), Some('b'));
        assert_eq!(key(step(&rows, None, -1, open)), Some('a'));
    }

    #[test]
    fn an_address_is_linked_once_and_tells_what_a_row_is_about() {
        let rows = questions(&runs(), &[], &Filter::default());
        let row = rows.iter().find(|row| row.key.starts_with('a')).unwrap();
        assert_eq!(row.item, Item::PullRequest);
        let links = links(row, &[]);
        assert!(links.in_app.is_empty());
        let labels: Vec<_> = links.external.iter().map(|(label, _)| label.as_str()).collect();
        assert_eq!(labels, ["Seven", "Preview"]);
    }
}
