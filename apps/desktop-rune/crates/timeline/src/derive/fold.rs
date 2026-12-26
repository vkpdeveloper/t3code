//! Finished turns fold to one line and their answer, and an attempt a steer cut off folds too.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use t3_store::{Id, ItemBody, Timestamp};

use super::entry::{Entry, Kind};
use super::replies::{self, Step};
use super::{Facts, FoldLabel, Input};

/// Agents a turn lists before the rest wait behind "Show more".
pub const INLINE_AGENTS: usize = 3;

/// One turn: every entry between a message and the next that starts a response.
pub struct Turn<'a> {
    pub key: Arc<str>,
    /// Its own run, then those its subagents' news started.
    pub runs: Vec<&'a Id>,
    /// Where the fold line goes.
    anchor: usize,
    pub start: Timestamp,
    pub entries: Vec<usize>,
    /// Positions in `entries` where a steer came in, with the steer.
    steers: Vec<(usize, usize)>,
    wakes: Vec<usize>,
}

pub struct Fold {
    pub key: Arc<str>,
    pub anchor: usize,
    pub hidden: Vec<usize>,
    pub label: FoldLabel,
    pub elapsed: Option<i64>,
    pub at: Timestamp,
    pub turn: usize,
}

pub struct AttemptFold {
    pub key: Arc<str>,
    pub anchor: usize,
    pub hidden: Vec<usize>,
}

pub fn turns<'a>(entries: &[Entry<'a>]) -> Vec<Turn<'a>> {
    let mut turns: Vec<Turn<'a>> = Vec::new();
    let mut by_run: HashMap<&str, usize> = HashMap::new();
    let mut boundary: Option<(usize, Timestamp)> = None;
    // The turn that entries without a run belong to.
    let mut current: Option<usize> = None;
    let agent_turn = |turns: &[Turn], entry: &Entry| {
        let ("subagent" | "delegated_task", Some(child)) = entry.notification()? else {
            return None;
        };
        turns.iter().rposition(|turn| {
            turn.entries.iter().any(|at| {
                matches!(&entries[*at].item.body, ItemBody::Subagent(agent)
                    if agent.child_thread_id.as_deref() == Some(child))
            })
        })
    };
    for (at, entry) in entries.iter().enumerate() {
        if entry.starts_response() {
            let run = entry.run();
            let own = run.is_none_or(|run| !by_run.contains_key(&**run));
            if own && let Some(turn) = agent_turn(&turns, entry) {
                if let Some(run) = run {
                    by_run.insert(run, turn);
                    turns[turn].runs.push(run);
                }
                let wake = turns[turn].entries.len();
                turns[turn].wakes.push(wake);
                current = Some(turn);
                if entry.folds() {
                    turns[turn].entries.push(at);
                }
                continue;
            }
            boundary = Some((at + 1, entry.at));
            if own {
                current = None;
            }
        }
        if entry.is_steer() {
            let turn = entry.run().and_then(|run| by_run.get(&**run)).copied().or(current);
            if let Some(turn) = turn.map(|turn| &mut turns[turn]) {
                let start = turn.entries.len();
                turn.steers.retain(|(before, _)| *before != start);
                turn.steers.push((start, at));
            }
            continue;
        }
        if !entry.folds() {
            continue;
        }
        let known = match entry.run() {
            Some(run) => by_run.get(&**run).copied(),
            None => current,
        };
        let turn = known.unwrap_or_else(|| {
            let (anchor, start) = match boundary.take() {
                // A notification both starts its turn and belongs to it.
                Some((next, start)) => (next.min(at), start),
                None => (at, entry.at),
            };
            let key = match entry.run() {
                Some(run) => run.clone(),
                None => format!("runless:{}", entry.id()).into(),
            };
            turns.push(Turn {
                key,
                runs: entry.run().into_iter().collect(),
                anchor,
                start,
                entries: Vec::new(),
                steers: Vec::new(),
                wakes: Vec::new(),
            });
            turns.len() - 1
        });
        if let Some(run) = entry.run() {
            by_run.insert(run, turn);
        }
        current = Some(turn);
        turns[turn].entries.push(at);
    }
    turns
}

impl Turn<'_> {
    pub fn is_active(&self, facts: &Facts) -> bool {
        match self.runs.as_slice() {
            [] => facts.active_runless,
            runs => runs.iter().any(|run| facts.active_runs.contains(*run)),
        }
    }

    /// The last reply, which is the answer.
    pub fn terminal(&self, entries: &[Entry]) -> Option<usize> {
        let is_answer =
            |at: &&usize| entries[**at].kind == Kind::Assistant && !entries[**at].is_async_reply();
        self.entries.iter().rev().find(is_answer).copied()
    }

    /// Replies that stay in view besides the last.
    pub fn retained(&self, entries: &[Entry]) -> HashSet<usize> {
        let mut steps = Vec::with_capacity(self.entries.len() + self.steers.len());
        for position in 0..=self.entries.len() {
            steps.extend(self.steers.iter().filter(|(at, _)| *at == position).map(|_| Step::Steer));
            steps.extend(self.wakes.iter().filter(|at| **at == position).map(|_| Step::Wake));
            if let Some(at) = self.entries.get(position) {
                steps.push(Step::Entry(*at, &entries[*at]));
            }
        }
        let mut kept: HashSet<_> =
            replies::retained(&steps, self.terminal(entries)).into_iter().collect();
        let replies = || self.entries.iter().filter(|at| entries[**at].kind == Kind::Assistant);
        kept.extend(replies().filter(|at| entries[**at].phase() == Some("final_answer")));
        kept.extend(self.cut_off_answers(entries));
        kept
    }

    /// An attempt's last words, when it had finished saying them before a steer replaced it.
    fn cut_off_answers(&self, entries: &[Entry]) -> Vec<usize> {
        let mut last: Vec<(&Id, usize)> = Vec::new();
        for at in &self.entries {
            let Some(attempt) = entries[*at].attempt else { continue };
            if &*attempt.status == "superseded" {
                last.retain(|(id, _)| **id != attempt.id);
                last.push((&attempt.id, *at));
            }
        }
        let is_answer = |at: &usize| {
            let entry = &entries[*at];
            let ended = entry.attempt.and_then(|attempt| attempt.completed_at);
            entry.kind == Kind::Assistant
                && entry.phase().is_none()
                && entry.item.status == t3_store::Status::Completed
                && ended.is_some_and(|ended| entry.item.updated_at < ended)
        };
        last.into_iter().map(|(_, at)| at).filter(is_answer).collect()
    }

    fn fold(&self, turn: usize, entries: &[Entry], input: &Input, facts: &Facts) -> Vec<Fold> {
        let stopped = self.runs.first().is_some_and(|run| facts.stopped.contains_key(*run));
        let latest_stopped = facts.latest_run.is_some_and(|run| {
            run.status == t3_store::Status::Interrupted && self.runs.first() == Some(&&run.id)
        });
        // The turn just stopped stays open, so what it was doing can be read.
        let unread =
            stopped && facts.latest_run.is_none_or(|run| self.runs.first() == Some(&&run.id));
        let streaming = self.entries.iter().any(|at| entries[*at].item.is_streaming());
        if self.is_active(facts) || unread || streaming {
            return Vec::new();
        }
        let terminal = self.terminal(entries);
        let ends = terminal
            .and_then(|terminal| self.entries.iter().position(|at| *at == terminal))
            .unwrap_or(self.entries.len());
        let retained = self.retained(entries);
        let divider = self.entries.iter().rfind(|at| entries[**at].is_compaction());
        let live = live_agents(&self.entries, entries, input);
        let hides = |position: usize, at: usize| {
            let entry = &entries[at];
            let trails = position > ends && !entry.is_compaction();
            Some(at) != terminal
                && !(trails && (!entry.is_work() || entry.is_running() || entry.failed()))
                && Some(&at) != divider
                && !entry.is_resource()
                && !live.contains(&at)
                && !retained.contains(&at)
                && !entry.is_failed_turn()
                && !(entry.is_notification() && entry.run() == self.runs.first().copied())
                && !entry.is_question_answer()
        };
        let hidden: Vec<bool> =
            self.entries.iter().enumerate().map(|(i, at)| hides(i, *at)).collect();
        // Agents that background work started once the turn had settled add no time to it.
        let late = |position: usize| {
            position > ends && entries[self.entries[position]].kind == Kind::Subagent
        };
        let end_of = |range: std::ops::Range<usize>| {
            range.filter(|at| !late(*at)).map(|at| entries[self.entries[at]].end()).max()
        };
        let segment = |range: std::ops::Range<usize>| {
            let hidden: Vec<_> =
                range.filter(|at| hidden[*at]).map(|position| self.entries[position]).collect();
            let hides_work = hidden.iter().any(|at| !entries[*at].is_compaction());
            hides_work.then_some(hidden)
        };
        let all = 0..self.entries.len();
        if segment(all.clone()).is_none() {
            return Vec::new();
        }

        let is_latest = facts.latest_run.is_some_and(|run| self.runs.contains(&&run.id));
        let label = match () {
            () if stopped || latest_stopped => FoldLabel::Stopped,
            () if facts.waiting && is_latest => FoldLabel::Waiting,
            () => FoldLabel::Worked,
        };
        let first = 0..self.steers.first().map_or(all.end, |(at, _)| *at);
        let mut folds = vec![Fold {
            key: self.key.clone(),
            anchor: self.anchor,
            hidden: first.clone().filter(|at| hidden[*at]).map(|at| self.entries[at]).collect(),
            label,
            elapsed: self.elapsed(entries, facts, &end_of).filter(|_| label != FoldLabel::Waiting),
            at: self.start,
            turn,
        }];
        for (index, (start, steer)) in self.steers.iter().enumerate() {
            let end = self.steers.get(index + 1).map_or(all.end, |(next, _)| *next);
            let Some(hidden) = segment(*start..end) else { continue };
            let since = entries[*steer].at;
            folds.push(Fold {
                key: format!("{}:steer:{}", self.key, entries[*steer].id()).into(),
                anchor: self.entries[*start],
                hidden,
                label: FoldLabel::Continued,
                elapsed: end_of(*start..end).map(|end| (end.0 - since.0).max(0)),
                at: since,
                turn,
            });
        }
        folds
    }

    /// Working time. Runs that news woke count their own, not the wait before them, and nobody
    /// works while a question is open.
    fn elapsed(
        &self,
        entries: &[Entry],
        facts: &Facts,
        end_of: &dyn Fn(std::ops::Range<usize>) -> Option<Timestamp>,
    ) -> Option<i64> {
        let count = self.entries.len();
        let starts = || std::iter::once(0).chain(self.wakes.iter().copied());
        let own = |from: usize, to: usize| self.entries[from..to].iter().map(|at| &entries[*at]);
        let mut total = 0;
        for (span, from) in starts().enumerate() {
            let to = self.wakes.get(span).copied().unwrap_or(count);
            let run = self.runs.get(span).copied();
            let latest = facts.latest_run.filter(|latest| run == Some(&latest.id));
            if let Some((start, end)) = latest.and_then(|run| run.started_at.zip(run.completed_at))
            {
                total += (end.0 - start.0).max(0) - waited(own(from, to), start, end);
                continue;
            }
            let start = match span {
                0 => self.start,
                _ => match self.entries.get(from) {
                    Some(at) => entries[*at].at,
                    None => continue,
                },
            };
            let stopped = run.and_then(|run| facts.stopped.get(run)).copied();
            let Some(end) = end_of(from..to).max(stopped) else { continue };
            total += (end.0 - start.0).max(0) - waited(own(from, to), start, end);
        }
        Some(total)
    }
}

/// How long questions and approvals held up the work between two times.
pub fn waited<'e, 'a: 'e>(
    entries: impl Iterator<Item = &'e Entry<'a>>,
    from: Timestamp,
    to: Timestamp,
) -> i64 {
    let mut asked: Vec<(i64, i64)> = entries
        .filter(|entry| {
            matches!(entry.item.body, ItemBody::UserInputRequest(_) | ItemBody::ApprovalRequest(_))
        })
        .map(|entry| {
            let end = match entry.is_running() {
                true => to,
                false => entry.item.completed_at.unwrap_or(entry.item.updated_at),
            };
            (entry.at.0.max(from.0), end.0.min(to.0))
        })
        .collect();
    asked.sort_unstable();
    let mut reached = from.0;
    let mut total = 0;
    for (start, end) in asked {
        total += (end - start.max(reached)).max(0);
        reached = reached.max(end);
    }
    total
}

/// Agents still at work, with up to two finished ones of the same batch.
fn live_agents(of: &[usize], entries: &[Entry], input: &Input) -> HashSet<usize> {
    let mut batches: Vec<(Option<&Id>, Option<&Id>, Vec<usize>)> = Vec::new();
    for at in of.iter().filter(|at| entries[**at].kind == Kind::Subagent) {
        let item = entries[*at].item;
        let (run, turn) = (item.run_id.as_ref(), item.provider_turn_id.as_ref());
        match batches.iter_mut().find(|batch| (batch.0, batch.1) == (run, turn)) {
            Some(batch) => batch.2.push(*at),
            None => batches.push((run, turn, vec![*at])),
        }
    }
    let is_live = |at: &usize| input.is_live_agent(entries[*at].item);
    let mut live = HashSet::new();
    for (_, _, batch) in batches {
        if batch.len() <= INLINE_AGENTS && batch.iter().any(is_live) {
            live.extend(batch);
        } else {
            live.extend(batch.into_iter().filter(|at| is_live(at)));
        }
    }
    live
}

pub fn turn_folds(turns: &[Turn], entries: &[Entry], input: &Input, facts: &Facts) -> Vec<Fold> {
    turns
        .iter()
        .enumerate()
        .flat_map(|(index, turn)| turn.fold(index, entries, input, facts))
        .collect()
}

pub fn attempt_folds(entries: &[Entry], turns: &[Turn], input: &Input) -> Vec<AttemptFold> {
    let superseded =
        |entry: &Entry| entry.attempt.is_some_and(|attempt| &*attempt.status == "superseded");
    if !entries.iter().any(superseded) {
        return Vec::new();
    }
    let failed: HashSet<_> =
        entries.iter().filter(|entry| entry.is_failed_turn()).filter_map(Entry::run).collect();
    let retained: HashSet<usize> = turns.iter().flat_map(|turn| turn.retained(entries)).collect();
    let mut attempts: Vec<(&Id, Vec<usize>)> = Vec::new();
    for (at, entry) in entries.iter().enumerate().filter(|(_, entry)| superseded(entry)) {
        let Some(attempt) = entry.attempt else { continue };
        if failed.contains(&attempt.run_id) {
            continue;
        }
        match attempts.iter_mut().find(|(id, _)| **id == attempt.id) {
            Some((_, of)) => of.push(at),
            None => attempts.push((&attempt.id, vec![at])),
        }
    }
    let stays = |at: &usize| {
        let entry = &entries[*at];
        matches!(entry.kind, Kind::User { .. } | Kind::Event | Kind::Resource)
            || matches!(entry.item.body, ItemBody::SystemNotice(_))
            || (entry.kind == Kind::Subagent && input.is_live_agent(entry.item))
    };
    let fold = |(id, of): (&Id, Vec<usize>)| {
        if of.iter().any(|at| retained.contains(at)) {
            return None;
        }
        let hidden: Vec<_> = of.into_iter().filter(|at| !stays(at)).collect();
        Some(AttemptFold { key: id.clone(), anchor: *hidden.first()?, hidden })
    };
    attempts.into_iter().filter_map(fold).collect()
}
