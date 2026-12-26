//! What a thread is doing and whether it wants the user, read off its row. Follows
//! `threadStatus.ts`, `threadSettled.ts`, `threadShell.ts` and `models.ts` in
//! `packages/client-runtime/src/state`.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use crate::model::{Relationship, RequestKind, Status, TaskKind, Thread};
use crate::shell::Shell;
use crate::wire::{Id, Timestamp};

/// What a thread's row says about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadStatus {
    /// Waits for the user to allow something.
    Approval,
    /// Waits for an answer.
    Input,
    /// Waits for something only the user can do, such as finishing a sign-in.
    Action,
    /// A guest's message waits to be sent or dismissed.
    Request,
    /// At work, but the server is out of reach, so this is old news.
    Offline,
    Preparing,
    Working,
    /// The agent waits for other threads or for background work.
    Waiting,
    Failed,
    /// Stopped by the provider's usage limit.
    Limited,
    Ready,
}

impl ThreadStatus {
    /// Whether nothing moves until the user does something.
    pub fn needs_user(self) -> bool {
        matches!(self, Self::Approval | Self::Input | Self::Action | Self::Request)
    }

    pub fn is_busy(self) -> bool {
        matches!(self, Self::Preparing | Self::Working | Self::Waiting)
    }
}

/// What a subagent or side chat wants from the user, raised on the threads above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChildRequest {
    Input,
    /// Only the user may answer, not the agent that runs the child.
    UserOnlyInput,
    Approval,
}

/// A message this recent with no run yet is still on its way to one.
const QUEUED_START_GRACE: i64 = 2 * 60 * 1000;

impl Thread {
    /// Whether it belongs in a list, rather than under the thread it came from.
    pub fn is_listed(&self) -> bool {
        let lineage = &self.lineage;
        lineage.relationship_to_parent != Some(Relationship::Subagent)
            && !lineage.side_chat
            && !lineage.workflow_step
    }

    pub fn is_subagent(&self) -> bool {
        self.lineage.relationship_to_parent == Some(Relationship::Subagent)
    }

    /// A subagent the provider runs itself. It cannot be sent messages.
    pub fn is_provider_subagent(&self) -> bool {
        self.is_subagent() && &*self.creation_source == "provider"
    }

    pub fn is_archived(&self) -> bool {
        self.archived_at.is_some()
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned_at.is_some()
    }

    pub fn is_settled(&self) -> bool {
        self.settled_override.as_deref() == Some("settled")
    }

    /// What it is doing now, background work included. `Idle` means its turn is over but work it
    /// waits for is not. None when it has never run.
    pub fn activity(&self) -> Option<Status> {
        let holds = |kind| matches!(kind, TaskKind::Subagent | TaskKind::BackgroundTask);
        let tasks = &self.pending_background_tasks;
        let parked = self.status != Status::Failed
            && tasks.iter().any(|task| task.awaited == Some(true) || holds(task.kind));
        if parked {
            return Some(Status::Idle);
        }
        if self.latest_run_id.is_none() && self.activity_run_status.is_none() {
            return None;
        }
        Some(self.activity_run_status.unwrap_or(self.status))
    }

    pub fn is_working(&self) -> bool {
        self.activity().is_some_and(Status::is_active)
    }

    /// A failed turn can leave work to stop, but cannot be steered.
    pub fn can_stop(&self) -> bool {
        self.is_working()
            || !self.pending_background_tasks.is_empty()
            || self.background_work_refused
    }

    /// When the current stretch of work began, for elapsed time.
    pub fn working_since(&self) -> Option<Timestamp> {
        let since = self.activity_run_started_at.or(self.latest_run_started_at);
        since.or(self.latest_run_requested_at).filter(|_| self.is_working())
    }

    pub fn wants_approval(&self) -> bool {
        self.pending_runtime_request.as_ref().is_some_and(|request| {
            !matches!(request.kind, RequestKind::UserInput | RequestKind::AuthRefresh)
        })
    }

    fn has_question(&self) -> bool {
        let request = self.pending_runtime_request.as_ref();
        request.is_some_and(|request| request.kind == RequestKind::UserInput)
    }

    fn needs_user_action(&self) -> bool {
        self.pending_background_tasks.iter().any(|task| task.needs_user_action == Some(true))
    }

    pub fn wants_input(&self) -> bool {
        self.has_question() || self.needs_user_action()
    }

    /// When the open question, or the newest thing only the user can do, came up.
    pub fn input_wanted_at(&self) -> Option<Timestamp> {
        let request = self.pending_runtime_request.as_ref().filter(|_| self.has_question());
        let tasks = self.pending_background_tasks.iter();
        let actions = tasks.filter(|task| task.needs_user_action == Some(true));
        actions
            .filter_map(|task| task.needs_user_action_at)
            .chain(request.map(|r| r.created_at))
            .max()
    }

    /// A quiet check leaves the previous report in place. Older servers omit its time.
    pub fn result_at(&self) -> Option<Timestamp> {
        if matches!(self.status, Status::Interrupted | Status::Cancelled) {
            None
        } else if self.latest_run_quiet == Some(true) {
            self.last_result_at
        } else {
            self.latest_run_completed_at
        }
    }

    /// Whether it finished since the user last looked.
    pub fn is_unread(&self) -> bool {
        self.latest_run_id.is_some()
            && self.last_visited_at.is_some()
            && self.result_at() > self.last_visited_at
    }

    /// Whether its latest run failed since the user last looked.
    pub fn has_unseen_failure(&self) -> bool {
        let failed_at = self
            .latest_run_completed_at
            .or(self.latest_run_started_at)
            .or(self.latest_run_requested_at);
        self.status == Status::Failed
            && (self.last_visited_at.is_none()
                || failed_at.is_none()
                || failed_at > self.last_visited_at)
    }

    /// The last time something happened in it, for sorting.
    pub fn active_at(&self) -> Timestamp {
        [
            self.latest_user_message_at,
            self.latest_run_requested_at,
            self.latest_run_started_at,
            self.latest_run_completed_at,
        ]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(self.updated_at)
    }

    pub fn can_archive(&self) -> bool {
        match self.activity() {
            Some(Status::Queued) => self.active_run_id.is_none(),
            Some(Status::Preparing | Status::Starting | Status::Running) => false,
            _ => true,
        }
    }

    /// The linked pull requests to show, without those the user dismissed.
    pub fn shown_pull_requests(&self) -> impl Iterator<Item = &crate::PullRequestLink> {
        let links = self.pull_requests.iter().flatten();
        links.filter(|link| &*link.source != "stack-dismissed")
    }

    fn failed_at(&self) -> Option<Timestamp> {
        let failed = self.activity() == Some(Status::Failed);
        let at = self.latest_run_completed_at.filter(|_| self.status == Status::Failed);
        failed.then(|| at.unwrap_or(self.updated_at))
    }

    fn has_queued_start(&self, now: Timestamp) -> bool {
        if matches!(self.activity(), Some(Status::Preparing | Status::Queued | Status::Starting)) {
            return true;
        }
        // The message may carry another device's clock, so the age is bounded both ways.
        self.latest_user_message_at.is_some_and(|sent| {
            let run = [
                self.latest_run_requested_at,
                self.latest_run_started_at,
                self.latest_run_completed_at,
            ];
            (now.0 - sent.0).abs() <= QUEUED_START_GRACE
                && run.into_iter().flatten().all(|at| at < sent)
        })
    }
}

impl Shell {
    /// What a thread below this one wants from the user.
    pub fn child_request(&self, thread: &str) -> Option<ChildRequest> {
        self.child_requests.get(thread).copied()
    }

    /// What the thread's row shows. A failure the user has already opened counts as ready.
    pub fn status(&self, thread: &Thread) -> ThreadStatus {
        let child = self.child_request(&thread.id);
        if thread.wants_approval() || child == Some(ChildRequest::Approval) {
            return ThreadStatus::Approval;
        }
        if thread.has_question() || child.is_some() {
            return ThreadStatus::Input;
        }
        if thread.needs_user_action() {
            return ThreadStatus::Action;
        }
        if thread.pending_guest_message_count > 0 {
            return ThreadStatus::Request;
        }
        let activity = thread.activity();
        if self.is_stale() && activity.is_some_and(|it| it.is_active() || it == Status::Idle) {
            return ThreadStatus::Offline;
        }
        match activity {
            Some(Status::Running) if thread.blocked_on_thread_wait == Some(true) => {
                ThreadStatus::Waiting
            }
            Some(Status::Preparing) => ThreadStatus::Preparing,
            Some(status) if status.is_active() => ThreadStatus::Working,
            Some(Status::Idle) => ThreadStatus::Waiting,
            Some(Status::Failed) if thread.last_error_class.as_deref() == Some("usage_limit") => {
                ThreadStatus::Limited
            }
            Some(Status::Failed)
                if thread.status != Status::Failed || thread.has_unseen_failure() =>
            {
                ThreadStatus::Failed
            }
            _ => ThreadStatus::Ready,
        }
    }

    /// Whether something came up that should wake the thread before its time.
    fn raised_hand(&self, thread: &Thread) -> bool {
        let since = thread.snoozed_at;
        let request = thread.pending_runtime_request.as_ref();
        request.is_some_and(|request| request.kind != RequestKind::UserInput)
            || thread.wants_input()
                && (since.is_none() || thread.input_wanted_at().is_none_or(|at| Some(at) > since))
            || self.child_request(&thread.id).is_some()
            || thread.pending_guest_message_count > 0
            || thread.failed_at().is_some_and(|at| Some(at) > since)
    }

    /// Whether it should be hidden among the snoozed threads.
    pub fn is_snoozed(&self, thread: &Thread, now: Timestamp) -> bool {
        thread.snoozed_until.is_some_and(|until| until > now) && !self.raised_hand(thread)
    }

    /// When a snoozed thread came back, by the clock or because it needs the user. It counts as
    /// news until the thread is visited after this.
    pub fn woke_at(&self, thread: &Thread, now: Timestamp) -> Option<Timestamp> {
        let until = thread.snoozed_until?;
        if !self.raised_hand(thread) {
            return (until <= now).then_some(until);
        }
        let since = thread.snoozed_at;
        let failure = thread.failed_at().filter(|at| Some(*at) > since);
        let question = thread.input_wanted_at().filter(|at| since.is_some_and(|since| *at > since));
        failure.max(question).or(thread.activity().map(|_| thread.updated_at)).or(since)
    }

    pub fn can_snooze(&self, thread: &Thread, now: Timestamp) -> bool {
        let request = thread.pending_runtime_request.as_ref();
        request.is_none_or(|request| request.kind == RequestKind::UserInput)
            && self.child_request(&thread.id).is_none()
            && thread.pending_guest_message_count == 0
            && !thread.has_queued_start(now)
    }
}

fn has_live_run(thread: &Thread) -> bool {
    thread.activity_run_status.is_some()
}

fn own_request(thread: &Thread) -> Option<ChildRequest> {
    let request = thread.pending_runtime_request.as_ref()?;
    match request.kind {
        RequestKind::AuthRefresh => None,
        RequestKind::UserInput if request.user_only == Some(true) || thread.needs_user_action() => {
            Some(ChildRequest::UserOnlyInput)
        }
        RequestKind::UserInput => Some(ChildRequest::Input),
        _ => Some(ChildRequest::Approval),
    }
}

/// What subagents and side chats ask, by every thread above them that should show it.
pub(crate) fn child_requests<'a>(
    threads: impl Iterator<Item = &'a Arc<Thread>>,
    find: impl Fn(&str) -> Option<&'a Arc<Thread>>,
) -> BTreeMap<Id, ChildRequest> {
    let mut raised = BTreeMap::new();
    let mut raise = |id: &Id, request: ChildRequest| {
        let held = raised.entry(id.clone()).or_insert(request);
        *held = request.max(*held);
    };
    for child in threads {
        let Some(parent_id) = &child.lineage.parent_thread_id else { continue };
        if child.pending_runtime_request.is_none() && !child.needs_user_action() {
            continue;
        }
        let action = child.needs_user_action().then_some(ChildRequest::UserOnlyInput);
        if child.lineage.side_chat {
            if let Some(request) = own_request(child).or(action) {
                raise(parent_id, request);
            }
            continue;
        }
        // A provider's own subagents ask through their parent.
        if !child.is_subagent() || child.is_provider_subagent() {
            continue;
        }
        let outlives_run = child.pending_runtime_request.as_ref().is_some_and(|request| {
            request.user_only == Some(true)
                || request.kind != RequestKind::UserInput
                    && child.running_subagent_count.unwrap_or(0) > 0
        });
        let live = own_request(child).filter(|_| has_live_run(child) || outlives_run);
        let Some(request) = live.or(action) else { continue };
        let asked_at = child.pending_runtime_request.as_ref().map(|request| request.created_at);
        if request == ChildRequest::Input
            && let (Some(parent), Some(asked_at)) = (find(parent_id), asked_at)
            && parent_will_answer(parent, asked_at)
        {
            continue;
        }
        let mut seen = HashSet::from([&child.id]);
        let mut next = Some(parent_id);
        while let Some(id) = next.filter(|id| seen.insert(id)) {
            let parent = find(id);
            // An agent at work can answer its child itself.
            if request == ChildRequest::Input && parent.is_none_or(|it| has_live_run(it)) {
                break;
            }
            raise(id, request);
            next = parent
                .filter(|parent| parent.is_subagent() || parent.lineage.side_chat)
                .and_then(|parent| parent.lineage.parent_thread_id.as_ref());
        }
    }
    raised
}

/// The server wakes an idle parent for its child's question a moment later, unless the user
/// stopped the parent after it was asked.
fn parent_will_answer(parent: &Thread, asked_at: Timestamp) -> bool {
    let after = |at: Option<Timestamp>| at.is_some_and(|at| at >= asked_at);
    let stopped = matches!(parent.status, Status::Interrupted | Status::Cancelled);
    parent.status == Status::Queued
        || !(after(parent.latest_run_requested_at)
            || stopped && after(parent.latest_run_completed_at))
}
