//! One question put to every server, and what has come back so far.

use serde::Serialize;
use serde_json::Value;

use crate::merge::{Merged, Share, merge};
use crate::model::{Cursors, Failure, Involvement, ListResult, ListState, Row};
use crate::order;
use crate::query::Filters;

pub const PAGE: usize = 99;
pub const MOST: usize = 500;
/// The reason of a part whose server is away. It is asked again once the server is back.
pub const AWAY: &str = "disconnected";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The list as the menus filter it, without a search.
    Browse,
    Search,
    /// My own, and those waiting for my review, which lead the list whatever page they are on.
    Authored,
    Reviewing,
    /// Everything loaded in any state, so the filter pickers can count and offer it.
    Facets,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub state: ListState,
    pub involvement: Involvement,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(skip_serializing_if = "Filters::is_empty")]
    pub filters: Filters,
    #[serde(rename = "query", skip_serializing_if = "String::is_empty")]
    pub text: String,
}

struct Page {
    answer: ListResult,
    rows: Vec<Row>,
}

/// One server's part of the answer.
pub struct Part {
    pub share: Share,
    pages: Vec<Page>,
    limit: usize,
    /// The request on its way. An answer to any other one is out of date.
    asked: Option<u64>,
    pub failure: Option<Failure>,
}

pub enum Next {
    Continue(Cursors),
    Grow(usize),
}

impl Part {
    fn new(share: Share) -> Self {
        Self { share, pages: Vec::new(), limit: PAGE, asked: None, failure: None }
    }

    /// How to read past what is here, if there is anything.
    fn next(&self) -> Option<Next> {
        let last = &self.pages.last()?.answer;
        if !last.next_cursors.is_empty() {
            return Some(Next::Continue(last.next_cursors.clone()));
        }
        let more = last.truncated && self.limit < MOST;
        more.then(|| Next::Grow((self.limit + PAGE).min(MOST)))
    }

    fn wants_first(&self, connected: bool) -> bool {
        let away = self.failure.as_ref().is_some_and(|f| f.reason.as_deref() == Some(AWAY));
        self.asked.is_none()
            && ((self.pages.is_empty() && self.failure.is_none()) || (away && connected))
    }
}

#[derive(Default)]
pub struct Read {
    pub question: Question,
    pub parts: Vec<Part>,
    merged: Merged,
    /// The rows of the question before, shown until every server has answered this one.
    held: Option<Merged>,
}

/// A request to send: which part, how many rows, and where to continue from.
pub struct Ask {
    pub part: usize,
    pub limit: usize,
    pub cursors: Option<Cursors>,
}

impl Read {
    /// Moves on to another question or another split of the servers, keeping what still answers it.
    pub fn turn_to(&mut self, question: &Question, shares: Vec<Share>) {
        let same = self.question == *question;
        if same && self.parts.iter().map(|part| &part.share).eq(&shares) {
            return;
        }
        let mut held = self.shown().cloned();
        if let Some(held) = &mut held {
            let (project, host) = (question.project_id.as_deref(), question.host.as_deref());
            held.rows.retain(|row| order::in_scope(row, question.state, project, host));
        }
        let mut old = if same { std::mem::take(&mut self.parts) } else { Vec::new() };
        self.parts = shares
            .into_iter()
            .map(|share| match old.iter().position(|part| part.share == share) {
                Some(at) => old.swap_remove(at),
                None => Part::new(share),
            })
            .collect();
        self.question = question.clone();
        self.held = held.filter(|held| !held.rows.is_empty());
        self.settle();
    }

    /// The parts that have not been asked yet, or whose server came back.
    pub fn unasked(&self, connected: impl Fn(&str) -> bool) -> Vec<Ask> {
        let parts = self.parts.iter().enumerate();
        let parts = parts.filter(|(_, part)| part.wants_first(connected(&part.share.environment)));
        parts.map(|(at, part)| Ask { part: at, limit: part.limit, cursors: None }).collect()
    }

    /// Everything again, as many rows as are here now, from `environment` or from all.
    pub fn again(&self, environment: Option<&str>) -> Vec<Ask> {
        let parts = self.parts.iter().enumerate();
        let parts = parts.filter(|(_, p)| environment.is_none_or(|id| *p.share.environment == *id));
        let grown = |part: &Part| {
            let rows: Vec<Row> = part.pages.iter().flat_map(|page| page.rows.clone()).collect();
            (order::longest_read(&rows).div_ceil(PAGE) * PAGE).clamp(part.limit, MOST)
        };
        parts.map(|(at, part)| Ask { part: at, limit: grown(part), cursors: None }).collect()
    }

    pub fn more(&self) -> Vec<Ask> {
        let parts = self.parts.iter().enumerate().filter(|(_, part)| part.asked.is_none());
        let asks = parts.filter_map(|(at, part)| {
            Some(match part.next()? {
                Next::Continue(cursors) => {
                    Ask { part: at, limit: part.limit, cursors: Some(cursors) }
                }
                Next::Grow(limit) => Ask { part: at, limit, cursors: None },
            })
        });
        asks.collect()
    }

    pub fn has_more(&self) -> bool {
        self.held.is_none() && self.parts.iter().any(|part| part.next().is_some())
    }

    pub fn sent(&mut self, ask: &Ask, id: u64) {
        let part = &mut self.parts[ask.part];
        part.asked = Some(id);
        part.limit = ask.limit;
    }

    pub fn payload(&self, ask: &Ask) -> Value {
        let mut payload = serde_json::to_value(&self.question).unwrap_or_default();
        payload["limit"] = ask.limit.into();
        if let Some(projects) = &self.parts[ask.part].share.projects {
            payload["projectIds"] = projects.clone().into();
        }
        if let Some(cursors) = &ask.cursors {
            payload["cursors"] = serde_json::json!(cursors);
        }
        payload
    }

    /// Takes an answer in. Returns the rows it brought, or `None` when nothing waits for it.
    pub fn answer(
        &mut self,
        id: u64,
        continues: bool,
        answer: Option<ListResult>,
        failure: Option<Failure>,
    ) -> Option<Vec<Row>> {
        let part = self.parts.iter_mut().find(|part| part.asked == Some(id))?;
        part.asked = None;
        part.failure = failure;
        let mut rows = Vec::new();
        if let Some(mut answer) = answer {
            rows = std::mem::take(&mut answer.entries).into_iter().map(Row::new).collect();
            if !continues {
                part.pages.clear();
            }
            part.pages.push(Page { answer, rows: rows.clone() });
        }
        self.settle();
        Some(rows)
    }

    pub fn lose(&mut self, environment: &str) {
        for part in &mut self.parts {
            if *part.share.environment == *environment {
                part.asked = None;
                part.failure = Some(Failure {
                    message: "This server is not connected.".into(),
                    reason: Some(AWAY.into()),
                });
            }
        }
        self.settle();
    }

    fn settle(&mut self) {
        self.merged = merge(self.parts.iter().flat_map(|part| {
            let environment = &part.share.environment;
            part.pages.iter().map(move |page| (environment, &page.answer, page.rows.as_slice()))
        }));
        // An older page still says "truncated" after a later one ended the list.
        self.merged.truncated = self.parts.iter().any(|part| part.next().is_some());
        let first = |part: &Part| part.pages.is_empty() && part.failure.is_none();
        if !self.parts.iter().any(first) && self.parts.iter().any(|part| !part.pages.is_empty()) {
            self.held = None;
        }
    }

    pub fn is_busy(&self) -> bool {
        self.parts.iter().any(|part| part.asked.is_some())
    }

    /// Whether what shows answers this question, rather than the one before.
    pub fn is_answered(&self) -> bool {
        self.held.is_none() && self.parts.iter().any(|part| !part.pages.is_empty())
    }

    pub fn shown(&self) -> Option<&Merged> {
        match &self.held {
            Some(held) => Some(held),
            None => self.parts.iter().any(|part| !part.pages.is_empty()).then_some(&self.merged),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn share(environment: &str) -> Share {
        Share { environment: environment.into(), projects: None }
    }

    fn answer(numbers: std::ops::Range<i64>, more: Value) -> Option<ListResult> {
        let entry = |number: i64| {
            json!({ "provider": "github", "host": "github.com", "projectId": "p",
                "repository": "acme/atlas", "number": number, "title": "t", "state": "open",
                "url": format!("u/{number}"), "updatedAt": "2026-01-01T00:00:00Z" })
        };
        let mut answer = json!({ "entries": numbers.map(entry).collect::<Vec<_>>() });
        answer.as_object_mut()?.extend(more.as_object()?.clone());
        ListResult::read(&"a".into(), answer)
    }

    fn count(read: &Read) -> usize {
        read.shown().map_or(0, |merged| merged.rows.len())
    }

    #[test]
    fn a_new_question_holds_the_old_rows_that_fit_until_it_is_answered() {
        let mut read = Read::default();
        read.turn_to(&Question::default(), vec![share("a")]);
        let ask = &read.unasked(|_| true)[0];
        read.sent(ask, 1);
        assert!(read.unasked(|_| true).is_empty());
        assert_eq!(read.answer(1, false, answer(0..3, json!({})), None).unwrap().len(), 3);

        let merged = Question { state: ListState::Merged, ..Question::default() };
        read.turn_to(&merged, vec![share("a")]);
        assert!(read.shown().is_none());
        let elsewhere = Question { project_id: Some("p".into()), ..Question::default() };
        read.turn_to(&Question::default(), vec![share("a")]);
        read.sent(&read.unasked(|_| true)[0], 2);
        read.answer(2, false, answer(0..3, json!({})), None);
        read.turn_to(&elsewhere, vec![share("a")]);
        assert_eq!((count(&read), read.is_answered()), (3, false));
        // An answer to the question before does not count.
        assert!(read.answer(2, false, answer(0..9, json!({})), None).is_none());
        read.sent(&read.unasked(|_| true)[0], 3);
        read.answer(3, false, answer(0..1, json!({})), None);
        assert_eq!((count(&read), read.is_answered()), (1, true));
    }

    #[test]
    fn pages_continue_where_a_host_says_and_grow_where_it_cannot() {
        let mut read = Read::default();
        read.turn_to(&Question::default(), vec![share("a")]);
        read.sent(&read.unasked(|_| true)[0], 1);
        read.answer(
            1,
            false,
            answer(0..99, json!({ "truncated": true, "nextCursors": { "r": "c1" } })),
            None,
        );
        let more = read.more();
        assert_eq!(read.payload(&more[0])["cursors"], json!({ "r": "c1" }));
        read.sent(&more[0], 2);
        read.answer(2, true, answer(99..120, json!({ "truncated": true })), None);
        assert_eq!(count(&read), 120);
        // This page has no cursor to continue from, so a longer list is asked for.
        assert_eq!(read.more()[0].limit, 198);
        assert_eq!(read.again(None)[0].limit, 198);
        read.sent(&read.again(None)[0], 3);
        read.answer(3, false, answer(0..120, json!({})), None);
        assert!(!read.has_more());
    }

    #[test]
    fn a_server_that_went_away_keeps_its_rows_and_is_asked_again() {
        let mut read = Read::default();
        read.turn_to(&Question::default(), vec![share("a")]);
        read.sent(&read.unasked(|_| true)[0], 1);
        read.answer(1, false, answer(0..2, json!({})), None);
        read.lose("a");
        assert_eq!(count(&read), 2);
        assert!(read.unasked(|_| false).is_empty());
        assert_eq!(read.unasked(|_| true).len(), 1);
    }
}
