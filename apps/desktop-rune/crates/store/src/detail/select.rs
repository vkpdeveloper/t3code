//! What the header, timeline and composer ask of an open thread.

use std::sync::Arc;

use super::ThreadDetail;
use crate::model::*;
use crate::wire::Id;

/// Something the agent waits to be allowed. Answer with [`crate::respond`].
#[derive(Clone, Debug)]
pub struct PendingRequestItem {
    pub id: Id,
    /// The timeline item, whose body is an [`ItemBody::ApprovalRequest`].
    pub item: Arc<Item>,
    pub request: RuntimeRequest,
}

/// Questions the agent waits to have answered. Answer with [`crate::answer_questions`].
#[derive(Clone, Debug)]
pub struct PendingQuestion {
    pub id: Id,
    /// The timeline item, whose body is an [`ItemBody::UserInputRequest`].
    pub item: Arc<Item>,
    /// The agent goes on without an answer, so [`crate::dismiss_questions`] is allowed.
    pub dismissible: bool,
}

/// A thread connected to this one.
#[derive(Clone, Debug, PartialEq)]
pub struct Related {
    pub thread: Id,
    pub kind: RelatedKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelatedKind {
    /// This thread was forked from it.
    ForkedFrom,
    /// It runs this thread as a subagent.
    ParentAgent,
    /// A subagent of this thread.
    Subagent,
    /// Context was carried between the two.
    Transfer,
}

impl ThreadDetail {
    pub fn run(&self, id: &str) -> Option<&Run> {
        self.runs.iter().rev().find(|run| &*run.id == id)
    }

    /// The run at work, if any. Queued ones come after it.
    pub fn active_run(&self) -> Option<&Run> {
        self.runs.iter().rev().find(|run| run.status.is_active() && run.status != Status::Queued)
    }

    pub fn latest_run(&self) -> Option<&Run> {
        self.runs.iter().max_by_key(|run| run.ordinal)
    }

    /// Runs waiting their turn, next first.
    pub fn queued_runs(&self) -> Vec<&Run> {
        let mut queued: Vec<_> =
            self.runs.iter().filter(|run| run.status == Status::Queued).collect();
        queued.sort_by_key(|run| (run.queue_position.unwrap_or(run.ordinal), run.ordinal));
        queued
    }

    /// Whether queued runs stand still until [`crate::resume_queue`].
    pub fn is_queue_held(&self) -> bool {
        let held = |run: &Run| run.status == Status::Queued && run.queue_held == Some(true);
        self.runs.iter().any(held)
    }

    /// The message that starts a run.
    pub fn run_message(&self, run: &Run) -> Option<&Message> {
        self.message(run.user_message_id.as_deref()?)
    }

    pub fn request(&self, id: &str) -> Option<&RuntimeRequest> {
        self.requests.iter().rev().find(|request| &*request.id == id)
    }

    fn request_item(&self, matches: impl Fn(&ItemBody) -> bool) -> Option<&Arc<Item>> {
        self.items.values().find(|item| matches(&item.body))
    }

    fn pending(&self) -> impl Iterator<Item = &RuntimeRequest> {
        self.requests.iter().filter(|request| &*request.status == "pending")
    }

    /// Requests for permission, oldest first.
    pub fn pending_requests(&self) -> Vec<PendingRequestItem> {
        let asks = self.pending().filter(|request| {
            !matches!(
                request.kind,
                RequestKind::UserInput | RequestKind::AuthRefresh | RequestKind::DynamicToolCall
            )
        });
        let mut pending: Vec<_> = asks
            .filter_map(|request| {
                let item = self.request_item(|body| {
                    matches!(body, ItemBody::ApprovalRequest(it) if it.request_id == request.id)
                })?;
                Some(PendingRequestItem {
                    id: request.id.clone(),
                    item: Arc::clone(item),
                    request: request.clone(),
                })
            })
            .collect();
        pending.sort_by_key(|pending| pending.request.created_at);
        pending
    }

    /// Sets of questions, oldest first.
    pub fn pending_questions(&self) -> Vec<PendingQuestion> {
        let mut asks: Vec<_> =
            self.pending().filter(|request| request.kind == RequestKind::UserInput).collect();
        asks.sort_by_key(|request| request.created_at);
        let question = |request: &RuntimeRequest| {
            let item = self.request_item(|body| {
                matches!(body, ItemBody::UserInputRequest(it) if it.request_id == request.id)
            })?;
            let ItemBody::UserInputRequest(body) = &item.body else { return None };
            let dismissible = body.response_mode.as_deref() == Some("message")
                || &*request.response_capability.kind == "message";
            Some(PendingQuestion { id: request.id.clone(), item: Arc::clone(item), dismissible })
        };
        asks.into_iter().filter_map(question).collect()
    }

    pub fn subagent(&self, id: &str) -> Option<&Subagent> {
        self.subagents.iter().rev().find(|subagent| &*subagent.id == id)
    }

    /// Subagents that have not finished.
    pub fn running_subagents(&self) -> impl Iterator<Item = &Subagent> {
        self.subagents.iter().filter(|subagent| subagent.status.is_active())
    }

    /// The items a tool call or subagent did, oldest first.
    pub fn child_items<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = &'a Arc<Item>> {
        self.items().filter(move |item| item.parent_item_id.as_deref() == Some(parent))
    }

    pub fn plan(&self, id: &str) -> Option<&Plan> {
        self.plans.iter().rev().find(|plan| &*plan.id == id)
    }

    /// The task list to show beside the composer.
    pub fn todo_list(&self) -> Option<&Plan> {
        let is_open = |plan: &&Plan| &*plan.kind == "todo_list" && &*plan.status == "active";
        self.plans.iter().rev().find(is_open)
    }

    /// The provider conversation in use, which knows how full its context is.
    pub fn provider_thread(&self) -> Option<&ProviderThread> {
        let active = self.thread.active_provider_thread_id.as_ref()?;
        self.provider_threads.iter().rev().find(|thread| thread.id == *active)
    }

    /// The size of the conversation as last measured.
    pub fn context_usage(&self) -> Option<&ContextUsage> {
        let thread = self.provider_thread()?;
        let turns = self.provider_turns.iter().filter(|turn| turn.provider_thread_id == thread.id);
        let latest = turns.filter(|turn| turn.token_usage.is_some()).max_by_key(|it| it.ordinal);
        latest.and_then(|turn| turn.token_usage.as_ref()).or(thread.context_usage.as_ref())
    }

    /// The checkpoint a run left behind.
    pub fn run_checkpoint(&self, run: &Run) -> Option<&Checkpoint> {
        let id = run.checkpoint_id.as_ref()?;
        self.checkpoints.iter().rev().find(|checkpoint| checkpoint.id == *id)
    }

    /// Where [`crate::merge_back`] would send this thread's work.
    pub fn merge_target(&self) -> Option<&Id> {
        let lineage = &self.thread.lineage;
        let fork = self.thread.forked_from.as_ref().and_then(|point| point.thread_id.as_ref());
        let is_fork = lineage.relationship_to_parent == Some(Relationship::Fork);
        fork.or_else(|| lineage.parent_thread_id.as_ref().filter(|_| is_fork))
    }

    /// The threads connected to this one, each once.
    pub fn related(&self) -> Vec<Related> {
        let mut related: Vec<Related> = Vec::new();
        let mut add = |thread: &Id, kind| {
            if *thread != self.thread.id && !related.iter().any(|it| it.thread == *thread) {
                related.push(Related { thread: thread.clone(), kind });
            }
        };
        if let Some(source) = self.merge_target() {
            add(source, RelatedKind::ForkedFrom);
        }
        if let Some(parent) = &self.thread.lineage.parent_thread_id {
            add(parent, RelatedKind::ParentAgent);
        }
        for child in self.subagents.iter().filter_map(|it| it.child_thread_id.as_ref()) {
            add(child, RelatedKind::Subagent);
        }
        for transfer in &self.transfers {
            add(&transfer.source_thread_id, RelatedKind::Transfer);
            add(&transfer.target_thread_id, RelatedKind::Transfer);
        }
        related
    }
}
