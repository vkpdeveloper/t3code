//! Lays the entries out as rows, from the oldest to what is happening now.

use std::collections::{HashMap, HashSet};

use t3_prefs::client::ToolCallVisibility;
use t3_store::{Id, ItemBody, Status, Timestamp};

use super::entry::{Entry, Kind, is_compact_command};
use super::fold::{self, INLINE_AGENTS, Turn};
use super::{Facts, Input, Key, MoreAgents, Row, RowKind};

struct Walk<'i, 'a> {
    input: &'i Input<'a>,
    entries: &'i [Entry<'a>],
    facts: Facts<'a>,
    /// Folded, or past the number of agents a turn lists.
    hidden: Vec<bool>,
    /// A fold line goes above these, which also ends a group.
    folds: HashMap<usize, Vec<Row>>,
    more_agents: HashMap<usize, MoreAgents>,
    working_agents: Option<MoreAgents>,
    rows: Vec<Row>,
}

pub fn rows(input: &Input, entries: &[Entry], steers: &[Entry]) -> Vec<Row> {
    let facts = Facts::read(input, entries);
    let turns = fold::turns(entries);
    let mut walk = Walk {
        input,
        entries,
        facts,
        hidden: vec![false; entries.len()],
        folds: HashMap::new(),
        more_agents: HashMap::new(),
        working_agents: None,
        rows: Vec::with_capacity(entries.len() / 2),
    };
    walk.fold(&turns);
    walk.list_agents(&turns);
    walk.run(steers);

    let answers: HashSet<&Id> = turns
        .iter()
        .filter(|turn| !turn.is_active(&walk.facts))
        .filter_map(|turn| turn.terminal(entries))
        .filter(|at| !entries[*at].item.is_streaming())
        .map(|at| entries[at].id())
        .collect();
    place_footers(walk.rows, &answers)
}

fn toggle(prefix: &str, id: &str) -> Key {
    format!("{prefix}:{id}").into()
}

impl<'i, 'a> Walk<'i, 'a> {
    fn fold(&mut self, turns: &[Turn]) {
        if self.input.tools != ToolCallVisibility::Zen {
            for fold in fold::turn_folds(turns, self.entries, self.input, &self.facts) {
                let toggle = toggle("turn-fold", &fold.key);
                let open = self.input.is_toggled(&toggle);
                if !open {
                    fold.hidden.iter().for_each(|at| self.hidden[*at] = true);
                }
                let turn = &turns[fold.turn];
                let is_live = |at: &&usize| self.input.is_live_agent(self.entries[**at].item);
                let kind = RowKind::TurnFold {
                    toggle: toggle.clone(),
                    label: fold.label,
                    elapsed: fold.elapsed,
                    agents: turn.entries.iter().filter(is_live).count(),
                    open,
                };
                let run = turn.runs.first().map(|run| (*run).clone());
                self.folds.entry(fold.anchor).or_default().push(Row {
                    key: toggle,
                    run,
                    at: fold.at,
                    kind,
                });
            }
        }
        for fold in fold::attempt_folds(self.entries, turns, self.input) {
            // Inside a folded turn there is nothing left to fold.
            if self.hidden[fold.anchor] {
                continue;
            }
            let toggle = toggle("attempt-fold", &fold.key);
            let open = self.input.is_toggled(&toggle);
            if !open {
                fold.hidden.iter().for_each(|at| self.hidden[*at] = true);
            }
            let entry = &self.entries[fold.anchor];
            let kind = RowKind::AttemptFold { toggle: toggle.clone(), open };
            let row = Row { key: toggle, run: entry.run().cloned(), at: entry.at, kind };
            self.folds.entry(fold.anchor).or_default().push(row);
        }
    }

    /// Keeps agents that need someone in view, and holds back those past the first few.
    fn list_agents(&mut self, turns: &[Turn]) {
        for turn in turns {
            let agents: Vec<usize> = turn
                .entries
                .iter()
                .copied()
                .filter(|at| self.entries[*at].kind == Kind::Subagent)
                .collect();
            if agents.is_empty() {
                continue;
            }
            let (mut running, mut settled) = (Vec::new(), Vec::new());
            for at in &agents {
                let item = self.entries[*at].item;
                if matches!(item.status, Status::Failed | Status::Waiting) {
                    self.hidden[*at] = false;
                } else if !self.hidden[*at] {
                    let live = self.input.is_live_agent(item);
                    if live { &mut running } else { &mut settled }.push(*at);
                }
            }
            let active = self.input.working && turn.is_active(&self.facts);
            let away = toggle("collapsed-work", &turn.key);
            let collapsed = active && self.input.is_toggled(&away);
            if active {
                let is_live = |at: &&usize| self.input.is_live_agent(self.entries[**at].item);
                let count = agents.iter().filter(is_live).count();
                self.working_agents = Some(MoreAgents { toggle: away, count, open: !collapsed });
            }
            let listed: Vec<usize> = running.into_iter().chain(settled).collect();
            let more = toggle("agents", &turn.key);
            let open = self.input.is_toggled(&more);
            let count = listed.len().saturating_sub(INLINE_AGENTS);
            let shown = match (collapsed, open) {
                (true, _) => 0,
                (_, true) => listed.len(),
                _ => INLINE_AGENTS,
            };
            listed.iter().skip(shown).for_each(|at| self.hidden[*at] = true);
            if !collapsed
                && count > 0
                && let Some(last) = agents.iter().rfind(|at| !self.hidden[**at])
            {
                self.more_agents.insert(*last, MoreAgents { toggle: more, count, open });
            }
            if collapsed {
                for at in &turn.entries {
                    let entry = &self.entries[*at];
                    let speaks = self.input.is_pending_approval(entry.item)
                        || entry.is_question_answer()
                        || entry.is_compaction()
                        || entry.is_notification()
                        || matches!(entry.item.body, ItemBody::Error(_));
                    if entry.is_work() && !speaks && !entry.failed() {
                        self.hidden[*at] = true;
                    }
                }
            }
        }
    }

    fn push(&mut self, key: impl Into<Key>, entry: &Entry, kind: RowKind) {
        let run = entry.run().cloned();
        self.rows.push(Row { key: key.into(), run, at: entry.at, kind });
    }

    /// News of a command that ends during live work joins that work.
    fn stands_alone(&self, entry: &Entry) -> bool {
        let news = entry.is_notification()
            && !(self.input.working
                && self.facts.is_active(entry.run())
                && entry.is_command_completion());
        news || entry.stands_alone() || self.input.is_pending_approval(entry.item)
    }

    /// The work at the very end of a live turn, which one row stands for.
    fn live_tail(&self) -> std::ops::Range<usize> {
        let end = self.entries.len();
        let working = self.input.working
            && self.working_agents.as_ref().is_none_or(|agents| agents.open)
            && (self.facts.unsettled.is_some() || self.facts.active_runless);
        if !working {
            return end..end;
        }
        let first = self.facts.boundary.map_or(0, |at| at + 1);
        let attempt = |at: usize| self.entries[at].attempt.map(|attempt| &attempt.id);
        let joins = |at: &usize| {
            let entry = &self.entries[*at];
            entry.is_work()
                && !self.stands_alone(entry)
                && !entry.is_compaction()
                && self.facts.is_active(entry.run())
                && !self.hidden[*at]
                && !self.folds.contains_key(at)
                && attempt(*at) == attempt(end - 1)
        };
        let start = (first..end).rev().take_while(joins).last().unwrap_or(end);
        start..end
    }

    fn run(&mut self, steers: &[Entry]) {
        let (input, entries) = (self.input, self.entries);
        let compactions = Compactions::read(self);
        let tail = self.live_tail();
        let live: Vec<usize> =
            tail.clone().filter(|at| entries[*at].shows_in_group(true)).collect();
        let latest = live.iter().rfind(|at| !entries[**at].is_notification()).copied();
        let last_failed = latest.is_some_and(|at| entries[at].failed());
        let header = self.facts.boundary.map_or(0, |at| at + 1);
        let sending: Vec<_> = input.sending.iter().filter(|message| !message.queued).collect();
        let mut has_activity = false;
        let mut secrets = Vec::new();

        let mut at = 0;
        while at < entries.len() {
            let entry = &entries[at];
            if input.working && at == header {
                self.push_working(&compactions);
            }
            if at == tail.start {
                has_activity |= self.push_live(&live, last_failed, entry);
            }
            self.rows.extend(self.folds.remove(&at).unwrap_or_default());
            at += 1;
            if self.hidden[at - 1] || tail.contains(&(at - 1)) || self.is_overtaken(entry) {
                continue;
            }
            match entry.kind {
                Kind::User { .. } if is_compact_command(entry.item) && entry.run().is_some() => {
                    self.push_compact_command(entry, &compactions);
                }
                Kind::User { .. } => {
                    let item = entry.id().clone();
                    self.push(entry.message_key(), entry, RowKind::User { item, grouped: false });
                }
                Kind::Assistant => {
                    let item = entry.id().clone();
                    self.push(item.clone(), entry, RowKind::Assistant { item, footer: false });
                }
                Kind::Work if entry.is_compaction() => self.push_compaction(entry, &compactions),
                Kind::Work => {
                    let first = at - 1;
                    at = self.group_end(first, header, &tail);
                    has_activity |= self.push_group(first..at);
                }
                Kind::Subagent => self.push_agent(at - 1, entry),
                Kind::Event if matches!(entry.item.body, ItemBody::RunInterruptRequest(_)) => {}
                // The divider of a compaction that was stopped says so itself.
                Kind::Event
                    if matches!(entry.item.body, ItemBody::RunInterruptResult(_))
                        && entry.run().is_some_and(|run| compactions.done.contains(run)) => {}
                Kind::Plan | Kind::Resource | Kind::Event => {
                    let item = entry.id().clone();
                    let waits = matches!(&entry.item.body, ItemBody::SecretRequest(ask)
                        if entry.local && &*ask.secret_status == "pending");
                    self.push(item.clone(), entry, RowKind::Card { item });
                    if waits {
                        secrets.extend(self.rows.pop());
                    }
                }
            }
        }

        let sent_first = !input.working && !sending.is_empty();
        if input.working && header >= entries.len() {
            self.push_working(&compactions);
        }
        let streaming = entries
            .last()
            .is_some_and(|entry| entry.kind == Kind::Assistant && entry.item.is_streaming());
        let put_away = self.working_agents.as_ref().is_some_and(|agents| !agents.open);
        let idle = last_failed || (!has_activity && input.pending.is_empty());
        if input.working && !streaming && !put_away && !compactions.is_running && idle {
            self.push_thinking();
        }
        self.rows.extend(secrets);
        for steer in steers {
            let item = steer.id().clone();
            self.push(steer.message_key(), steer, RowKind::User { item, grouped: false });
        }
        for message in &sending {
            let id = message.id.clone();
            let kind = RowKind::Sending { id: id.clone() };
            self.rows.push(Row { key: id, run: None, at: message.sent_at, kind });
        }
        if sent_first {
            let since = sending.last().map(|message| message.sent_at);
            let at = since.unwrap_or_default();
            let kind = RowKind::Working { since, waiting: false, compacting: false, agents: None };
            self.rows.push(Row { key: WORKING.into(), run: None, at, kind });
            let kind = RowKind::Thinking { waiting_on: 0 };
            self.rows.push(Row { key: ACTIVITY.into(), run: None, at, kind });
        }
        for at in 1..self.rows.len() {
            let follows =
                matches!(self.rows[at].kind, RowKind::User { .. } | RowKind::Sending { .. });
            if let RowKind::User { grouped, .. } = &mut self.rows[at - 1].kind {
                *grouped = follows;
            }
        }
    }

    /// The server stopped the run but kept its question, which can still be answered. The notice
    /// that all was cancelled would say otherwise.
    fn is_overtaken(&self, entry: &Entry) -> bool {
        let cancelled = self.facts.latest_run.filter(|run| run.status == Status::Cancelled);
        self.facts.waiting
            && matches!(entry.item.body, ItemBody::SystemNotice(_))
            && cancelled.is_some_and(|run| entry.run() == Some(&run.id))
    }

    fn push_working(&mut self, compactions: &Compactions) {
        if compactions.is_command && !compactions.on_return {
            return;
        }
        let waiting = self.facts.waiting;
        let own = self.entries.iter().filter(|entry| self.facts.is_active(entry.run()));
        let since = self
            .input
            .since
            .filter(|_| !waiting)
            .map(|since| Timestamp(since.0 + fold::waited(own, since, Timestamp(i64::MAX))));
        let kind = RowKind::Working {
            since,
            waiting,
            compacting: compactions.is_command,
            agents: self.working_agents.clone(),
        };
        let run = self.facts.unsettled.cloned();
        self.rows.push(Row { key: WORKING.into(), run, at: since.unwrap_or_default(), kind });
    }

    /// Returns whether something is seen to be going on.
    fn push_live(&mut self, live: &[usize], last_failed: bool, anchor: &Entry) -> bool {
        let entries = self.entries;
        let latest = live.iter().rfind(|at| !entries[**at].is_notification());
        let Some(latest) = latest.map(|at| &entries[*at]) else { return false };
        let running = live.iter().any(|at| entries[*at].is_running());
        let ended = latest.item.status == Status::Completed;
        let active = !last_failed && (running || (ended && self.input.pending.is_empty()));
        self.push_items(live, anchor, active);
        active
    }

    /// The group is named after its first entry, whether or not that one has anything to show.
    fn push_items(&mut self, shown: &[usize], anchor: &Entry, active: bool) {
        let ids = shown.iter().map(|at| self.entries[*at].id()).filter(|id| *id != anchor.id());
        let items = std::iter::once(anchor.id()).chain(ids).cloned().collect();
        self.push(toggle("work", anchor.id()), anchor, RowKind::Group { items, active });
    }

    fn push_thinking(&mut self) {
        let waiting_on = self.agents_waited_on();
        let at = self.input.since.unwrap_or_default();
        let run = self.facts.unsettled.cloned();
        let kind = RowKind::Thinking { waiting_on };
        self.rows.push(Row { key: ACTIVITY.into(), run, at, kind });
    }

    /// Agents still at work when starting them was the last thing the turn did.
    fn agents_waited_on(&self) -> usize {
        let of_turn = |entry: &&Entry| entry.run() == self.facts.unsettled;
        let quiet = |entry: &&Entry| {
            entry.kind == Kind::Subagent || (entry.is_reasoning() && entry.is_blank())
        };
        let tail = self.entries.iter().rev().take_while(of_turn).take_while(quiet);
        tail.filter(|entry| self.input.is_live_agent(entry.item)).count()
    }

    fn group_end(&self, first: usize, header: usize, tail: &std::ops::Range<usize>) -> usize {
        let entry = &self.entries[first];
        if self.stands_alone(entry) {
            return first + 1;
        }
        let attempt = |entry: &Entry<'a>| entry.attempt.map(|attempt| &attempt.id);
        let joins = |at: &usize| {
            let next = &self.entries[*at];
            *at != header
                && next.is_work()
                && !next.is_compaction()
                && !self.stands_alone(next)
                && !tail.contains(at)
                && !self.hidden[*at]
                && !self.folds.contains_key(at)
                && next.run() == entry.run()
                && attempt(next) == attempt(entry)
        };
        first + 1 + (first + 1..self.entries.len()).take_while(joins).count()
    }

    fn push_group(&mut self, range: std::ops::Range<usize>) -> bool {
        let entries = self.entries;
        let anchor = &entries[range.start];
        if self.stands_alone(anchor) {
            let item = anchor.id().clone();
            self.push(item.clone(), anchor, RowKind::Work { item });
            return false;
        }
        let is_live = |entry: &Entry| {
            self.input.working
                && match entry.run() {
                    Some(run) => Some(run) == self.facts.unsettled,
                    None => self.facts.active_runless,
                }
        };
        let shown: Vec<usize> =
            range.filter(|at| entries[*at].shows_in_group(is_live(&entries[*at]))).collect();
        let Some(first) = shown.first() else { return false };
        if shown.len() == 1 && entries[*first].is_card() {
            let item = entries[*first].id().clone();
            self.push(toggle("work", anchor.id()), anchor, RowKind::Work { item });
            return false;
        }
        let running = shown.iter().any(|at| entries[*at].is_running() && is_live(&entries[*at]));
        self.push_items(&shown, anchor, running);
        running
    }

    fn push_agent(&mut self, at: usize, entry: &Entry) {
        let more = self.more_agents.remove(&at);
        let of = |entry: &Entry<'a>| (entry.run().cloned(), entry.item.provider_turn_id.clone());
        let id = entry.id().clone();
        if let Some(Row { kind: RowKind::Subagents { items, more: shown }, .. }) =
            self.rows.last_mut()
        {
            let first = self.entries[..at].iter().rfind(|entry| Some(entry.id()) == items.last());
            if first.is_some_and(|first| of(first) == of(&self.entries[at])) {
                items.push(id);
                *shown = more;
                return;
            }
        }
        self.push(id.clone(), entry, RowKind::Subagents { items: vec![id], more });
    }

    fn push_compaction(&mut self, entry: &Entry, compactions: &Compactions) {
        let active = entry.is_running() && self.facts.is_active(entry.run());
        let run = entry.run();
        let reason = run.and_then(|run| compactions.asked.get(run)).cloned().flatten();
        if active && compactions.on_return && run == self.facts.unsettled {
            return;
        }
        // One divider stands for several in a row, unless the earlier one failed.
        let replaces = self.rows.last().is_some_and(|row| {
            let RowKind::Compaction { item, .. } = &row.kind else { return false };
            let before = self.entries.iter().find(|entry| entry.id() == item);
            row.run.as_ref() == run
                && before.is_none_or(|before| before.item.status != Status::Failed)
        });
        if replaces {
            self.rows.pop();
        }
        let item = entry.id().clone();
        self.push(item.clone(), entry, RowKind::Compaction { item, reason, active });
    }

    fn push_compact_command(&mut self, entry: &Entry, compactions: &Compactions) {
        let Some(run) = entry.run() else { return };
        let active = compactions.is_command && Some(run) == self.facts.unsettled;
        if compactions.done.contains(run) || (active && compactions.on_return) {
            return;
        }
        let reason = compactions.asked.get(run).cloned().flatten();
        let item = entry.id().clone();
        self.push(toggle("compaction", run), entry, RowKind::Compaction { item, reason, active });
    }
}

const WORKING: &str = "working-indicator-row";
const ACTIVITY: &str = "live-activity-row";

/// Runs that a `/compact` started, and runs that have a divider to show.
struct Compactions<'a> {
    asked: HashMap<&'a Id, Option<Id>>,
    done: HashSet<&'a Id>,
    /// The run at work is a compaction the user or T3 Code asked for.
    is_command: bool,
    /// It holds back the message just sent.
    on_return: bool,
    is_running: bool,
}

impl<'a> Compactions<'a> {
    fn read(walk: &Walk<'_, 'a>) -> Self {
        let mut asked = HashMap::new();
        for entry in walk.entries.iter().filter(|entry| is_compact_command(entry.item)) {
            if let (Some(run), ItemBody::UserMessage(message)) = (entry.run(), &entry.item.body) {
                asked.insert(run, message.idle_compaction.clone());
            }
        }
        let dividers = || walk.entries.iter().filter(|entry| entry.is_compaction());
        let is_current = |entry: &&Entry| entry.run() == walk.facts.unsettled;
        let reason = walk.facts.unsettled.and_then(|run| asked.get(run));
        let finished = dividers().filter(is_current).any(|entry| !entry.is_running());
        let is_command = walk.input.working && reason.is_some() && !finished;
        let live = |entry: &Entry| entry.is_running() && walk.facts.is_active(entry.run());
        Self {
            done: dividers().filter_map(Entry::run).collect(),
            on_return: is_command && reason.cloned().flatten().as_deref() == Some("onReturn"),
            is_command,
            is_running: walk.input.working && (is_command || dividers().any(live)),
            asked,
        }
    }
}

/// Gives each finished answer its footer, below any work of its run that trails it.
fn place_footers(rows: Vec<Row>, answers: &HashSet<&Id>) -> Vec<Row> {
    let mut placed: Vec<Row> = Vec::with_capacity(rows.len() + answers.len());
    let mut rows = rows.into_iter().peekable();
    while let Some(mut row) = rows.next() {
        let answer = match &row.kind {
            RowKind::Assistant { item, .. } if answers.contains(item) => item.clone(),
            _ => {
                placed.push(row);
                continue;
            }
        };
        let run = row.run.clone();
        let trails = |next: &Row| {
            run.is_some()
                && next.run == run
                && matches!(
                    next.kind,
                    RowKind::Group { .. } | RowKind::Work { .. } | RowKind::Card { .. }
                )
        };
        let below = rows.peek().is_some_and(trails);
        let at = row.at;
        if let RowKind::Assistant { footer, .. } = &mut row.kind {
            *footer = !below;
        }
        placed.push(row);
        if below {
            while let Some(next) = rows.next_if(trails) {
                placed.push(next);
            }
            let key = toggle("assistant-meta", &answer);
            placed.push(Row { key, run, at, kind: RowKind::Footer { item: answer } });
        }
    }
    placed
}
