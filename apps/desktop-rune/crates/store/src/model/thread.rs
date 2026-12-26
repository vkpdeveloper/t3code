use serde_json::{Map, Value};

use super::{ModelSelection, ProjectIcon};
use crate::wire::{Id, Timestamp, names, records};

names! {
    /// What a run, item, task or thread is doing. A thread between runs is `Idle`.
    pub enum Status {
        Idle = "idle", Preparing = "preparing", Queued = "queued", Starting = "starting",
        Pending = "pending", Running = "running", Waiting = "waiting", Completed = "completed",
        Interrupted = "interrupted", Failed = "failed", Cancelled = "cancelled",
        RolledBack = "rolled_back",
    }

    /// How much the agent may do without asking.
    pub enum RuntimeMode {
        FullAccess = "full-access", ApprovalRequired = "approval-required",
        AutoAcceptEdits = "auto-accept-edits", Auto = "auto",
    }

    pub enum InteractionMode { Default = "default", Plan = "plan" }

    pub enum Relationship { Fork = "fork", Subagent = "subagent" }

    /// What a pending request asks for.
    pub enum RequestKind {
        Command = "command", FileRead = "file-read", FileChange = "file-change",
        McpElicitation = "mcp-elicitation", Permission = "permission", UserInput = "user_input",
        AuthRefresh = "auth_refresh", DynamicToolCall = "dynamic_tool_call",
    }

    pub enum TaskKind {
        Subagent = "subagent", Command = "command", Monitor = "monitor",
        BackgroundTask = "background_task",
    }

    pub enum PullRequestState { Open = "open", Closed = "closed", Merged = "merged" }

    pub enum Actor { User = "user", Agent = "agent", System = "system" }
}

impl Status {
    /// Work that has not ended, including work that has not begun.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Preparing
                | Self::Queued
                | Self::Starting
                | Self::Pending
                | Self::Running
                | Self::Waiting
        )
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Interrupted | Self::Failed | Self::Cancelled | Self::RolledBack
        )
    }
}

records! {
    /// A thread as its sidebar row knows it. [`crate::ThreadDetail::thread`] uses the same type,
    /// but there the server leaves the run fields (`status`, `latest_*`, `active_run_id`,
    /// `pending_*`, `activity_*`, `item_count`) out: read those from [`crate::Store::thread`].
    pub struct Thread {
        pub id: Id,
        pub project_id: Id,
        pub title: String,
        pub created_by: Actor,
        /// `web`, `mobile`, `mcp`, `provider`, `scheduled_task` and so on.
        pub creation_source: Id,
        pub provider_instance_id: Id,
        pub model_selection: ModelSelection,
        pub runtime_mode: RuntimeMode,
        pub interaction_mode: InteractionMode,
        pub branch: Option<String>,
        /// Set when the thread works in its own worktree instead of the project folder.
        pub worktree_path: Option<String>,
        pub linked_pull_request: Option<LinkedPullRequest>,
        /// None from a server that has not said; an empty list means there are none.
        pub pull_requests: Option<Vec<PullRequestLink>>,
        /// Found from the branch rather than linked.
        pub branch_pull_request: Option<LinkedPullRequest>,
        pub issues: Vec<IssueLink>,
        pub lineage: Lineage,
        pub forked_from: Option<ForkPoint>,
        pub active_provider_thread_id: Option<Id>,
        pub history_origin: Value,
        pub link_origin: Option<LinkOrigin>,
        pub delegated_from: Option<ThreadReference>,
        pub workflow_run: Option<Value>,
        /// Set while the thread moves to another environment.
        pub handoff: Option<Handoff>,
        pub latest_run_id: Option<Id>,
        pub latest_run_requested_at: Option<Timestamp>,
        pub latest_run_started_at: Option<Timestamp>,
        pub latest_run_completed_at: Option<Timestamp>,
        pub latest_run_stop_requested: Option<bool>,
        pub latest_run_background_wake: Option<bool>,
        /// A scheduled check that had nothing to say, so it does not mark the thread unread.
        pub latest_run_quiet: Option<bool>,
        /// The previous report, when a check finished without a reply.
        pub last_result_at: Option<Timestamp>,
        pub active_run_id: Option<Id>,
        pub activity_run_started_at: Option<Timestamp>,
        pub activity_run_status: Option<Status>,
        pub blocked_on_thread_wait: Option<bool>,
        pub handoff_blocked: Option<bool>,
        /// The latest run's status. Prefer [`Thread::activity`], which also counts background work.
        pub status: Status,
        pub last_error: Option<String>,
        /// `usage_limit`, `provider_error`, `transport_error`, `permission_error` and so on.
        pub last_error_class: Option<Id>,
        /// `t3_workspace_missing` when the worktree is gone.
        pub last_error_code: Option<Id>,
        pub usage_limit_reset_at: Option<Timestamp>,
        pub pending_runtime_request: Option<PendingRequest>,
        pub pending_guest_message_count: u32,
        pub latest_visible_message: Option<VisibleMessage>,
        pub latest_user_message_at: Option<Timestamp>,
        pub latest_user_authored_message_at: Option<Timestamp>,
        pub has_actionable_proposed_plan: bool,
        pub pending_background_tasks: Vec<BackgroundTask>,
        /// A refusal can arrive before the shell lists the work that blocked the command.
        #[serde(skip)]
        pub background_work_refused: bool,
        pub running_subagent_count: Option<u32>,
        pub provider_instance_history: Vec<Id>,
        pub goal: Option<Goal>,
        pub item_count: u64,
        pub visible_item_count: u64,
        pub created_at: Timestamp,
        pub updated_at: Timestamp,
        pub archived_at: Option<Timestamp>,
        /// `settled` or `active`.
        pub settled_override: Option<Id>,
        pub settled_at: Option<Timestamp>,
        pub unsettled_at: Option<Timestamp>,
        pub snoozed_until: Option<Timestamp>,
        pub snoozed_at: Option<Timestamp>,
        pub limit_recovery: Option<LimitRecovery>,
        pub pinned_at: Option<Timestamp>,
        pub auto_settle_disabled_at: Option<Timestamp>,
        /// Sorts pinned threads, as text.
        pub pin_order_key: Option<Id>,
        /// Sorts threads the user dragged in the active list, as text.
        pub active_order_key: Option<Id>,
        pub active_order_at: Option<Timestamp>,
        pub tags: Vec<String>,
        pub group: Option<ThreadGroup>,
        pub tool_overrides: Value,
        pub last_visited_at: Option<Timestamp>,
        /// How often it was opened, for ranking search results.
        pub opens: Option<Opens>,
        pub title_regeneration: Option<TitleRegeneration>,
        pub last_title_regeneration: Value,
        pub deleted_at: Option<Timestamp>,
        /// Only in thread detail.
        pub guest_share: Option<GuestShare>,
        /// Only in thread detail: `requestId` and `message` of a rollback that failed.
        pub rollback_failure: Option<Value>,
        /// Only in thread detail.
        pub rollback_request_id: Option<Id>,
        /// Changes whenever anything above does. Unique across the store.
        #[serde(skip)]
        pub revision: u64,
    }

    pub struct Lineage {
        pub parent_thread_id: Option<Id>,
        pub relationship_to_parent: Option<Relationship>,
        pub root_thread_id: Id,
        pub side_chat: bool,
        pub side_chat_context_thread_id: Option<Id>,
        pub workflow_step: bool,
    }

    /// `run` names a thread and run, `node` a node, `provider_thread` a provider thread.
    pub struct ForkPoint {
        #[serde(rename = "type")]
        pub kind: Id,
        pub thread_id: Option<Id>,
        pub run_id: Option<Id>,
        pub node_id: Option<Id>,
        pub provider_thread_id: Option<Id>,
        pub provider_turn_id: Option<Id>,
    }

    pub struct LinkOrigin {
        pub session_id: Id,
        pub label: String,
        pub access: Option<Id>,
        pub adopted: Option<Value>,
    }

    pub struct ThreadReference {
        pub environment_id: Option<Id>,
        pub thread_id: Id,
        pub title: Option<String>,
    }

    pub struct Handoff {
        /// `pending`, `departing`, `departed` or `failed`.
        pub state: Id,
        pub handoff_id: Id,
        pub environment_id: Id,
        pub label: String,
        #[serde(flatten)]
        pub rest: Map<String, Value>,
    }

    pub struct PendingRequest {
        pub id: Id,
        pub kind: RequestKind,
        pub created_at: Timestamp,
        pub blocking: Option<bool>,
        pub user_only: Option<bool>,
    }

    pub struct VisibleMessage {
        pub id: Id,
        pub role: Id,
        pub text: String,
        pub updated_at: Timestamp,
    }

    /// Work the agent left running after its turn.
    pub struct BackgroundTask {
        pub kind: TaskKind,
        pub task_id: Id,
        pub description: Option<String>,
        pub parent_task_id: Option<Id>,
        pub command: Option<String>,
        pub item_id: Option<Id>,
        pub source_thread_id: Option<Id>,
        pub native_item_id: Option<Id>,
        pub run_id: Option<Id>,
        /// The agent waits for it to end.
        pub awaited: Option<bool>,
        /// Only the user can finish it, such as a sign-in link.
        pub needs_user_action: Option<bool>,
        pub needs_user_action_at: Option<Timestamp>,
        pub child_thread_id: Option<Id>,
        pub provider_instance_id: Option<Id>,
    }

    pub struct Goal {
        pub objective: String,
        pub status: Id,
        pub resume_on_wake: Option<bool>,
        pub tokens_used: Option<u64>,
        pub token_budget: Option<u64>,
        pub time_used_seconds: Option<u64>,
        pub checks: Option<u64>,
        pub last_check: Option<String>,
    }

    pub struct LimitRecovery {
        pub request_id: Option<Id>,
        pub run_id: Id,
        pub reset_at: Timestamp,
        pub auto_resume: bool,
        pub snooze: Option<bool>,
    }

    pub struct ThreadGroup {
        pub id: Id,
        pub name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub icon: Option<ProjectIcon>,
    }

    pub struct Opens {
        pub opened_at: f64,
        pub scored_at: Option<f64>,
        pub score: f64,
        pub picks: Vec<Pick>,
    }

    pub struct Pick {
        pub query: String,
        pub at: f64,
    }

    pub struct TitleRegeneration {
        pub request_id: Id,
        pub started_at: Timestamp,
    }

    pub struct GuestShare {
        pub id: Id,
        pub host: String,
        pub created_at: Timestamp,
        pub expires_at: Timestamp,
        pub guest_name: Option<String>,
        pub messages: Vec<Value>,
    }

    pub struct LinkedPullRequest {
        pub project_id: Id,
        pub repository: String,
        pub number: u64,
        pub url: String,
    }

    pub struct PullRequestLink {
        pub host: String,
        pub repository: String,
        pub number: u64,
        pub url: String,
        pub repository_web_url: Option<String>,
        /// `manual`, `created`, `agent`, `stack`, or `stack-dismissed`, which hides it.
        pub source: Id,
        pub review_target: Option<bool>,
        pub linked_at: Timestamp,
        /// What the host last said about it.
        pub snapshot: Option<PullRequestSnapshot>,
        pub stack: Option<Value>,
        /// Set while the thread wakes for its checks and comments.
        pub watch: Option<Value>,
        pub ended_watch: Option<Value>,
    }

    pub struct PullRequestSnapshot {
        pub state: PullRequestState,
        pub title: String,
        pub head_branch: String,
        pub base_branch: String,
        pub is_draft: bool,
        pub updated_at: Option<Timestamp>,
        pub synced_at: Timestamp,
        pub closed_at: Option<String>,
        pub merged_at: Option<String>,
        pub author: Option<Value>,
        pub additions: Option<u64>,
        pub deletions: Option<u64>,
        pub changed_files: Option<u64>,
        pub review_decision: Option<Id>,
        pub checks_state: Option<Id>,
        pub mergeability: Option<Id>,
        pub rebase_required: Option<bool>,
    }

    pub struct IssueLink {
        pub tracker: Id,
        pub host: String,
        pub scope: String,
        pub key: String,
        pub project_id: Id,
        pub url: String,
        pub source: Id,
        pub linked_at: Timestamp,
        /// As people write it, such as `#12` or `ENG-7`.
        pub display_key: String,
        pub title: String,
    }
}
