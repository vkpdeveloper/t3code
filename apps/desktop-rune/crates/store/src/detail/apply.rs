//! Applies the thread stream. Follows
//! `packages/client-runtime/src/state/orchestrationV2Projection.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::event::{Change, Delta, Loaded, Snapshot, Target};
use super::{DetailEvent, DetailState, Row, ThreadDetail, Visibility};
use crate::model::*;
use crate::next_revision;
use crate::shell::Applied;
use crate::wire::{Id, Timestamp, utf16_len};

trait Keyed {
    fn key(&self) -> &Id;
}

macro_rules! keyed {
    ($($name:ident)*) => {$(impl Keyed for $name { fn key(&self) -> &Id { &self.id } })*};
}
keyed!(Run Attempt Node Subagent ProviderSession ProviderThread ProviderTurn RuntimeRequest Plan
    CheckpointScope Checkpoint ContextTransfer);

// Updates are nearly always about the newest records, so searches start at the end.
fn find<'a, T: Keyed>(list: &'a mut [T], id: &str) -> Option<&'a mut T> {
    list.iter_mut().rev().find(|held| &**held.key() == id)
}

fn upsert<T: Keyed>(list: &mut Vec<T>, next: T) {
    match find(list, next.key()) {
        Some(held) => *held = next,
        None => list.push(next),
    }
}

impl ThreadDetail {
    pub(crate) fn apply(&mut self, event: DetailEvent) -> Applied {
        match event {
            DetailEvent::Snapshot(snapshot) => self.apply_snapshot(*snapshot),
            DetailEvent::Synchronized => return Applied::Yes,
            _ if !self.loaded => return Applied::Yes,
            DetailEvent::Change { sequence, thread, at, change } => {
                if sequence <= self.sequence {
                    return Applied::Yes;
                }
                self.sequence = sequence;
                if thread != self.thread.id {
                    return Applied::Yes;
                }
                self.updated_at = at.unwrap_or(self.updated_at);
                self.apply_change(change);
            }
            DetailEvent::Delta(delta) => {
                if delta.sequence <= self.sequence {
                    return Applied::Yes;
                }
                if self.apply_delta(&delta).is_none() {
                    return Applied::Resync;
                }
                self.sequence = delta.sequence;
                self.updated_at = delta.occurred_at;
            }
        }
        self.revision = next_revision();
        Applied::Yes
    }

    fn apply_snapshot(&mut self, snapshot: Snapshot) {
        let Snapshot { sequence, detail, rows, has_more, cursor, latest_ordinal } = snapshot;
        let Loaded { items, messages, thread, updated_at, .. } = detail;
        (self.thread, self.updated_at) = (thread, updated_at);
        (self.runs, self.attempts, self.nodes) = (detail.runs, detail.attempts, detail.nodes);
        self.provider_sessions = detail.provider_sessions;
        self.provider_threads = detail.provider_threads;
        self.provider_turns = detail.provider_turns;
        self.provider_turns_revision = next_revision();
        self.bounded_snapshot = has_more.then_some(self.provider_turns_revision);
        (self.requests, self.plans) = (detail.requests, detail.plans);
        self.checkpoint_scopes = detail.checkpoint_scopes;
        (self.checkpoints, self.transfers) = (detail.checkpoints, detail.transfers);

        // A reconnect sends the newest window again. Older pages already on screen stay above it,
        // unless too much happened meanwhile for the two to meet.
        let old_rows = std::mem::take(&mut self.rows);
        let first = rows.first().map(|row| &row.item);
        let older = first
            .and_then(|first| old_rows.iter().position(|row| row.item == *first))
            .filter(|&count| has_more && count > 0)
            .map_or(&[][..], |count| &old_rows[..count]);
        if older.is_empty() {
            (self.has_more, self.cursor) = (has_more, cursor);
        }
        self.latest_ordinal = latest_ordinal;
        let mut held = std::mem::take(&mut self.items);
        let older_subagents = std::mem::replace(&mut self.subagents, detail.subagents);
        for row in older {
            self.items.extend(held.remove_entry(&row.item));
        }
        if !older.is_empty() {
            for subagent in older_subagents {
                if find(&mut self.subagents, &subagent.id).is_none() {
                    self.subagents.push(subagent);
                }
            }
        }
        for item in items {
            if let Some((id, old)) = held.remove_entry(&item.id) {
                self.items.entry(id).or_insert(old);
            }
            self.put_item(item);
        }
        let runs: HashMap<_, _> = self.runs.iter().map(|run| (&*run.id, run.status)).collect();
        let keep = |row: &&Row| {
            let run = self.items.get(&row.item).and_then(|item| item.run_id.as_deref());
            run.and_then(|run| runs.get(run)) != Some(&Status::RolledBack)
        };
        let mut next: Vec<Row> = older.iter().filter(keep).cloned().collect();
        next.extend(rows);
        if next != old_rows || self.rows_revision == 0 {
            self.rows_revision = next_revision();
        }
        self.rows = next;
        self.messages = messages.into_iter().map(|it| (it.id.clone(), it)).collect();
        // It may be the whole thread, which `load_older` asks for when it cannot page.
        self.loading_older = false;
        (self.sequence, self.loaded, self.state) = (sequence, true, DetailState::Live);
    }

    /// Stores an item, keeping the held one, revision and all, when nothing in it changed.
    fn put_item(&mut self, mut next: Item) {
        let old = self.items.get(&next.id);
        next.revision = old.map_or(0, |old| old.revision);
        if old.is_none_or(|old| **old != next) {
            next.revision = next_revision();
            self.items.insert(next.id.clone(), Arc::new(next));
        }
    }

    fn apply_change(&mut self, change: Change) {
        match change {
            Change::Thread(thread) => self.thread = *thread,
            Change::Visited { at, opens } => {
                self.thread.last_visited_at = at;
                if opens.is_some() {
                    self.thread.opens = opens;
                }
            }
            Change::PullRequest(link) => {
                let links = self.thread.pull_requests.get_or_insert_default();
                if let Some(held) = links.iter_mut().find(|held| same_link(held, &link)) {
                    *held = *link;
                }
            }
            Change::Run(mut run) => {
                let known = find(&mut self.runs, &run.id);
                if run.output.is_none() {
                    run.output = known.as_ref().and_then(|known| known.output.clone());
                }
                let waited = known.is_some_and(|known| known.status == Status::Queued);
                let left_queue = waited && run.status != Status::Queued;
                let id = run.id.clone();
                upsert(&mut self.runs, *run);
                self.refresh_rows(left_queue.then_some(&*id));
            }
            Change::RunOutput(id, output) => {
                if let Some(run) = find(&mut self.runs, &id) {
                    run.output = Some(output);
                }
            }
            Change::Attempt(attempt) => {
                upsert(&mut self.attempts, attempt);
                self.refresh_rows(None);
            }
            Change::Node(node) => upsert(&mut self.nodes, node),
            Change::Subagent(next) => self.put_subagent(*next),
            Change::Session(session) => upsert(&mut self.provider_sessions, *session),
            Change::SessionEnded(id) => self.provider_sessions.retain(|held| held.id != id),
            Change::ProviderThread { thread, placeholder } => {
                if !placeholder && thread.app_thread_id.as_ref() == Some(&self.thread.id) {
                    self.thread.active_provider_thread_id = Some(thread.id.clone());
                }
                upsert(&mut self.provider_threads, *thread);
            }
            Change::ProviderTurn(mut turn) => {
                // OpenCode leaves the size out on purpose when it compacted after the last step.
                let on_purpose = turn.completed_at.is_some()
                    && turn.turn_token_usage.is_some()
                    && turn.native_turn_ref.as_ref().is_some_and(|it| &*it.driver == "opencode");
                if turn.token_usage.is_none() && !on_purpose {
                    let held = find(&mut self.provider_turns, &turn.id);
                    turn.token_usage = held.and_then(|held| held.token_usage.clone());
                }
                upsert(&mut self.provider_turns, *turn);
                self.provider_turns_revision = next_revision();
            }
            Change::Request(request) => upsert(&mut self.requests, *request),
            Change::Message(message) => {
                self.messages.insert(message.id.clone(), *message);
            }
            Change::Plan(plan) => upsert(&mut self.plans, *plan),
            Change::Item(item) => self.apply_item(*item),
            Change::Scope(scope) => upsert(&mut self.checkpoint_scopes, scope),
            Change::Checkpoint(checkpoint) => upsert(&mut self.checkpoints, checkpoint),
            Change::Transfer(transfer) => upsert(&mut self.transfers, transfer),
            Change::Other => {}
        }
    }

    /// Long texts are sent once; later updates say only that they were left out.
    fn put_subagent(&mut self, mut next: Subagent) {
        if let Some(held) = find(&mut self.subagents, &next.id) {
            if next.prompt_omitted && next.prompt.is_empty() && !held.prompt.is_empty() {
                next.prompt.clone_from(&held.prompt);
                next.prompt_omitted = held.prompt_omitted;
            }
            if next.result_omitted && next.result.is_none() && held.result.is_some() {
                next.result.clone_from(&held.result);
                next.result_omitted = held.result_omitted;
            }
        }
        upsert(&mut self.subagents, next);
    }

    fn apply_item(&mut self, mut item: Item) {
        let held = self.items.get(&item.id);
        if held.is_none() && self.is_before_window(&item) {
            return;
        }
        let mut stop_changed = matches!(item.body, ItemBody::RunInterruptRequest(_));
        if let Some(held) = held {
            stop_changed |= matches!(held.body, ItemBody::RunInterruptRequest(_));
            // A finished thought comes back as a preview. Keep the longer text that was streamed
            // until the rest is fetched.
            if let (ItemBody::Reasoning(next), ItemBody::Reasoning(old)) =
                (&mut item.body, &held.body)
                && next.text_omitted
                && !old.text_omitted
                && old.text.len() > next.text.len()
                && is_preview_of(&next.text, &old.text)
            {
                next.text.clone_from(&old.text);
                item.utf16 = held.utf16;
            }
        }
        let id = item.id.clone();
        self.put_item(item);
        if stop_changed {
            self.refresh_rows(None);
        }
        if let Some(item) = self.items.get(&id).cloned() {
            self.update_row(&item);
        }
    }

    /// None when the delta does not continue the text held, so the thread has to be sent again.
    fn apply_delta(&mut self, delta: &Delta) -> Option<()> {
        let at = delta.updated_at.unwrap_or(delta.occurred_at);
        let length = delta.offset + utf16_len(&delta.chunk);
        let mirrored_at = delta.mirror_updated_at.unwrap_or(at);
        match delta.target {
            Target::TurnItem => return self.extend_item(&delta.id, delta, at, |_| true),
            Target::Message => {
                let message = self.messages.get_mut(&delta.id)?;
                if !message.streaming || message.utf16 != delta.offset {
                    return None;
                }
                message.text.push_str(&delta.chunk);
                (message.utf16, message.updated_at) = (length, at);
                message.streaming = !delta.done;
            }
            Target::Plan => {
                let plan = find(&mut self.plans, &delta.id)?;
                let open = matches!(&*plan.status, "draft" | "active");
                if &*plan.kind != "proposed_plan" || !open || plan.utf16 != delta.offset {
                    return None;
                }
                plan.markdown.push_str(&delta.chunk);
                plan.utf16 = length;
            }
        }
        let Some(mirror) = &delta.mirror_item_id else { return Some(()) };
        self.extend_item(mirror, delta, mirrored_at, |body| match body {
            ItemBody::AssistantMessage(body) => {
                delta.target == Target::Message && body.message_id == delta.id
            }
            ItemBody::ProposedPlan(body) => {
                delta.target == Target::Plan && body.plan_id == delta.id
            }
            _ => false,
        })
    }

    fn extend_item(
        &mut self,
        id: &str,
        delta: &Delta,
        at: Timestamp,
        expected: impl Fn(&ItemBody) -> bool,
    ) -> Option<()> {
        let held = self.items.get_mut(id)?;
        let fits = held.is_streaming()
            && held.status == Status::Running
            && held.utf16 == delta.offset
            && expected(&held.body);
        if !fits {
            return None;
        }
        let item = Arc::make_mut(held);
        let (text, streaming) = item.streaming_mut()?;
        text.push_str(&delta.chunk);
        *streaming = !delta.done;
        item.utf16 += utf16_len(&delta.chunk);
        (item.updated_at, item.revision) = (at, next_revision());
        if delta.done {
            (item.status, item.completed_at) = (Status::Completed, Some(at));
        }
        let item = Arc::clone(held);
        self.update_row(&item);
        Some(())
    }

    /// Adds a page of history. The page ends where the timeline begins, give or take shared rows.
    pub(crate) fn add_older(&mut self, page: HistoryPage) {
        self.loading_older = false;
        (self.cursor, self.has_more) = (page.cursor, page.has_more);
        for message in page.messages {
            self.messages.entry(message.id.clone()).or_insert(message);
        }
        for subagent in page.subagents {
            if find(&mut self.subagents, &subagent.id).is_none() {
                self.subagents.push(subagent);
            }
        }
        let shown: HashSet<Id> = self.rows.iter().map(|row| row.item.clone()).collect();
        let mut fresh = Vec::new();
        let mut at = None;
        for (row, item) in page.rows.into_iter().zip(page.items) {
            if shown.contains(&row.item) {
                at = at.or_else(|| self.rows.iter().position(|held| held.item == row.item));
                continue;
            }
            if row.visibility == Visibility::Local {
                let run = item.run_id.as_deref().and_then(|id| self.run(id));
                if run.is_some_and(|run| run.status == Status::RolledBack) {
                    continue;
                }
                // Held but not shown means hidden, but for requests, which a snapshot sends even
                // when they are older than its window.
                let is_request = matches!(
                    item.body,
                    ItemBody::RunInterruptRequest(_)
                        | ItemBody::ApprovalRequest(_)
                        | ItemBody::UserInputRequest(_)
                );
                if self.items.contains_key(&row.item) && !is_request {
                    continue;
                }
            }
            if !self.items.contains_key(&item.id) {
                self.put_item(item);
            }
            fresh.push(row);
        }
        let at = at.unwrap_or(0);
        self.rows.splice(at..at, fresh);
        self.revision = next_revision();
        self.rows_revision = self.revision;
    }

    /// Takes the reply of `orchestration.getTurnItem`.
    pub(crate) fn fill_item(&mut self, item: Item) {
        // The item may have moved on since it was asked for.
        if self.items.get(&item.id).is_some_and(|held| held.updated_at <= item.updated_at) {
            self.put_item(item);
            self.revision = next_revision();
        }
    }
}

pub(crate) struct HistoryPage {
    pub rows: Vec<Row>,
    pub items: Vec<Item>,
    pub messages: Vec<Message>,
    pub subagents: Vec<Subagent>,
    pub cursor: Option<Id>,
    pub has_more: bool,
}

fn same_link(a: &PullRequestLink, b: &PullRequestLink) -> bool {
    a.number == b.number
        && a.host.eq_ignore_ascii_case(&b.host)
        && a.repository.eq_ignore_ascii_case(&b.repository)
}

fn is_preview_of(preview: &str, text: &str) -> bool {
    let preview = preview.strip_suffix('…').unwrap_or(preview);
    let mut words = text.split_whitespace();
    let mut wanted = preview.split_whitespace().peekable();
    while let Some(want) = wanted.next() {
        match words.next() {
            Some(word) if word == want => {}
            // The cut may fall inside a word.
            Some(word) => return wanted.peek().is_none() && word.starts_with(want),
            None => return false,
        }
    }
    true
}
