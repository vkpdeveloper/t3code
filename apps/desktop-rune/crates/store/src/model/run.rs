use serde_json::Value;

use super::{Actor, Goal, ModelSelection, RequestKind, Status, ThreadReference};
use crate::wire::{Id, Timestamp, records};

records! {
    /// One turn: a message to the agent and everything it did about it.
    pub struct Run {
        pub id: Id,
        pub thread_id: Id,
        pub ordinal: i64,
        pub provider_instance_id: Id,
        pub model_selection: ModelSelection,
        pub provider_thread_id: Option<Id>,
        pub user_message_id: Option<Id>,
        pub root_node_id: Option<Id>,
        pub active_attempt_id: Option<Id>,
        pub status: Status,
        pub queue_position: Option<i64>,
        /// Queued behind a stop: it waits until the user resumes the queue.
        pub queue_held: Option<bool>,
        pub explicit_queue: Option<bool>,
        pub steer_when_ready_run_id: Option<Id>,
        pub requested_at: Timestamp,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
        pub work_started_at: Option<Timestamp>,
        pub checkpoint_id: Option<Id>,
        pub context_handoff_id: Option<Id>,
        pub manual_continuation_of_run_id: Option<Id>,
        pub delegated_task_id: Option<Id>,
        pub source_plan_ref: Option<Value>,
        /// The worktree being set up, or what went wrong with it.
        pub workspace_preparation: Option<Value>,
        pub fresh_context: Option<bool>,
        pub side_conversation: Option<bool>,
        pub output: Option<Value>,
    }

    pub struct Attempt {
        pub id: Id,
        pub run_id: Id,
        pub attempt_ordinal: i64,
        pub root_node_id: Id,
        pub provider_thread_id: Option<Id>,
        pub provider_turn_id: Option<Id>,
        pub reason: Id,
        /// The run statuses plus `superseded`.
        pub status: Id,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
    }

    /// One step of a run's execution tree.
    pub struct Node {
        pub id: Id,
        pub run_id: Option<Id>,
        pub parent_node_id: Option<Id>,
        pub root_node_id: Id,
        pub kind: Id,
        pub status: Status,
        pub counts_for_run: bool,
        pub runtime_request_id: Option<Id>,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
    }

    pub struct Subagent {
        pub id: Id,
        pub thread_id: Id,
        pub run_id: Option<Id>,
        pub parent_node_id: Option<Id>,
        /// `app_owned` or `provider_native`.
        pub origin: Id,
        pub native_task_ref: Option<ProviderRef>,
        pub driver: Id,
        pub provider_instance_id: Id,
        pub provider_thread_id: Option<Id>,
        /// The subagent's own thread, when it has one here.
        pub child_thread_id: Option<Id>,
        /// Its thread on another environment.
        pub remote_child: Option<RemoteChild>,
        pub prompt: String,
        pub title: Option<String>,
        pub model: Option<Id>,
        pub model_selection: Option<ModelSelection>,
        pub executed_model: Option<Id>,
        pub status: Status,
        pub parked: Option<bool>,
        pub progress: Option<String>,
        pub workflow: Option<Workflow>,
        pub result: Option<String>,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
        pub updated_at: Timestamp,
        /// The text here is a preview.
        pub prompt_omitted: bool,
        pub result_omitted: bool,
    }

    pub struct RemoteChild {
        pub environment_id: Id,
        pub thread_id: Id,
        pub label: String,
        pub title: Option<String>,
        pub run_id: Option<Id>,
    }

    /// The members of a workflow a provider runs as one subagent.
    pub struct Workflow {
        pub name: Option<String>,
        pub run_handles: Option<Value>,
        pub phases: Vec<WorkflowPhase>,
        pub agents: Vec<WorkflowAgent>,
        pub total_tokens: Option<u64>,
        pub tool_calls: Option<u64>,
        pub duration_ms: Option<u64>,
    }

    pub struct WorkflowPhase {
        pub index: u32,
        pub title: String,
    }

    /// Times are milliseconds since 1970.
    pub struct WorkflowAgent {
        pub index: u32,
        pub label: String,
        pub agent_id: Option<Id>,
        pub child_thread_id: Option<Id>,
        pub state: Status,
        pub stopped: Option<bool>,
        pub cached: Option<bool>,
        pub phase_index: Option<u32>,
        pub phase_title: Option<String>,
        pub model: Option<Id>,
        pub effort: Option<Id>,
        pub total_tokens: Option<u64>,
        pub tool_calls: Option<u64>,
        pub duration_ms: Option<u64>,
        pub queued_at: Option<i64>,
        pub started_at: Option<i64>,
        pub completed_at: Option<i64>,
        pub prompt: Option<String>,
        pub result: Option<String>,
    }

    /// A provider process serving the thread.
    pub struct ProviderSession {
        pub id: Id,
        pub driver: Id,
        pub provider_instance_id: Id,
        pub status: Id,
        pub cwd: Option<String>,
        pub model: Option<Id>,
        pub capabilities: Value,
        pub extension_statuses: Option<Value>,
        pub startup_phase: Option<Id>,
        pub startup_phase_thread_id: Option<Id>,
    }

    pub struct ProviderThread {
        pub id: Id,
        pub driver: Id,
        pub provider_instance_id: Id,
        pub app_thread_id: Option<Id>,
        pub provider_session_id: Option<Id>,
        pub native_thread_ref: Option<Value>,
        pub first_run_ordinal: Option<i64>,
        /// `not_loaded`, `idle`, `active`, `archived`, `closed` or `error`.
        pub status: Id,
        pub context_usage: Option<ContextUsage>,
        pub goal: Option<Goal>,
    }

    pub struct ContextUsage {
        pub used_tokens: u64,
        pub max_tokens: Option<u64>,
        pub total_processed_tokens: Option<u64>,
        pub input_tokens: Option<u64>,
        pub cached_input_tokens: Option<u64>,
        pub output_tokens: Option<u64>,
        pub reasoning_output_tokens: Option<u64>,
        pub compacts_automatically: Option<bool>,
        pub auto_compact_threshold: Option<u64>,
        pub cost: Option<Cost>,
        pub updated_at: Option<Timestamp>,
    }

    pub struct Cost {
        pub amount: f64,
        pub currency: String,
    }

    pub struct ProviderTurn {
        pub node_id: Id,
        pub id: Id,
        pub provider_thread_id: Id,
        pub run_attempt_id: Option<Id>,
        pub ordinal: i64,
        pub status: Id,
        pub native_turn_ref: Option<ProviderRef>,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
        pub token_usage: Option<ContextUsage>,
        /// What the turn spent: `inputTokens`, `outputTokens`, `cachedInputTokens` and so on.
        pub turn_token_usage: Option<Value>,
        pub model: Option<Id>,
    }

    pub struct ProviderRef {
        pub driver: Id,
        pub strength: Id,
        pub native_id: Option<Id>,
    }

    /// Something the agent asked the user. Its words are in the matching timeline item.
    pub struct RuntimeRequest {
        pub id: Id,
        pub node_id: Id,
        pub provider_turn_id: Option<Id>,
        pub kind: RequestKind,
        /// `pending`, `resolved`, `expired` or `cancelled`.
        pub status: Id,
        pub response_capability: ResponseCapability,
        pub created_at: Timestamp,
        pub resolved_at: Option<Timestamp>,
        pub decision: Option<Id>,
        pub feedback: Option<String>,
        pub answers: Option<Value>,
    }

    pub struct ResponseCapability {
        /// `live`, `message` (the answer goes as a message) or `not_resumable`.
        #[serde(rename = "type")]
        pub kind: Id,
        pub supports_feedback: Option<bool>,
    }

    /// A file on a message. `kind` is `image` or `file`; the server stores the bytes under `id`.
    pub struct Attachment {
        #[serde(rename = "type")]
        pub kind: Id,
        pub id: Id,
        pub name: String,
        pub mime_type: String,
        pub size_bytes: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub full_size_bytes: Option<u64>,
        /// Where it came from, such as a screenshot or pasted text.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub source: Option<Value>,
    }

    pub struct Message {
        pub id: Id,
        pub thread_id: Id,
        pub run_id: Option<Id>,
        pub node_id: Option<Id>,
        /// `user`, `assistant` or `system`.
        pub role: Id,
        pub text: String,
        pub context: Option<Value>,
        pub attachments: Vec<Attachment>,
        pub streaming: bool,
        pub notification: Option<Value>,
        pub created_by: Actor,
        pub creation_source: Id,
        pub sender_thread_id: Option<Id>,
        pub linked_sender: Option<ThreadReference>,
        pub scheduled_task_id: Option<Id>,
        pub created_at: Timestamp,
        pub updated_at: Timestamp,
        #[serde(skip)]
        pub(crate) utf16: usize,
    }

    pub struct Plan {
        pub id: Id,
        /// `proposed_plan`, which has `markdown`, or `todo_list`, which has `steps`.
        pub kind: Id,
        pub run_id: Option<Id>,
        pub node_id: Option<Id>,
        /// `draft`, `active`, `completed` or `superseded`.
        pub status: Id,
        pub markdown: String,
        pub steps: Vec<PlanStep>,
        pub explanation: Option<String>,
        pub reported_by_run_id: Option<Id>,
        #[serde(skip)]
        pub(crate) utf16: usize,
    }

    pub struct PlanStep {
        pub id: Id,
        pub text: String,
        pub status: Status,
        pub duration_anchor_at: Option<Timestamp>,
        pub duration_ms: Option<u64>,
    }

    pub struct CheckpointScope {
        pub id: Id,
        pub run_id: Option<Id>,
        pub parent_scope_id: Option<Id>,
        /// `root_run`, `subagent`, `tool`, `provider_thread` or `manual`.
        pub kind: Id,
        pub cwd: String,
        /// Set for one tracked repository's scope, with its display name in `label`.
        pub repository_path: Option<String>,
        pub label: Option<String>,
    }

    /// The workspace as a run left it.
    pub struct Checkpoint {
        pub id: Id,
        pub scope_id: Id,
        pub run_id: Option<Id>,
        pub ordinal_within_scope: i64,
        pub app_run_ordinal: Option<i64>,
        /// `ready`, `missing`, `error` or `stale`.
        pub status: Id,
        /// A prefix of long lists; `files_total` has the real count.
        pub files: Vec<CheckpointFile>,
        pub files_total: Option<FileTotals>,
        pub captured_at: Timestamp,
    }

    pub struct CheckpointFile {
        pub path: String,
        pub kind: Id,
        pub additions: u64,
        pub deletions: u64,
    }

    pub struct FileTotals {
        pub count: u64,
        pub additions: u64,
        pub deletions: u64,
    }

    /// History carried between threads by a fork or merge.
    pub struct ContextTransfer {
        pub id: Id,
        #[serde(rename = "type")]
        pub kind: Id,
        pub source_thread_id: Id,
        pub target_thread_id: Id,
        pub target_run_id: Option<Id>,
        /// `pending`, `resolved_native`, `resolved_portable`, `failed`, `consumed`, `superseded`.
        pub status: Id,
        pub error: Option<String>,
    }
}

impl Run {
    /// When the agent began, for elapsed time.
    pub fn work_start(&self) -> Timestamp {
        self.work_started_at.or(self.started_at).unwrap_or(self.requested_at)
    }
}

impl Subagent {
    pub fn can_stop_workflow(&self) -> bool {
        self.status == Status::Running
            && &*self.origin == "provider_native"
            && &*self.driver == "claudeAgent"
            && self.native_task_ref.as_ref().is_some_and(|task| task.native_id.is_some())
    }

    pub fn can_stop_native(&self) -> bool {
        &*self.origin == "provider_native"
            && matches!(&*self.driver, "claudeAgent" | "githubCopilot")
            && self.run_id.is_some()
            && self
                .native_task_ref
                .as_ref()
                .is_some_and(|task| &*task.strength == "strong" && task.native_id.is_some())
    }

    /// The status to show: one that parked between tasks is waiting, not idle.
    pub fn display_status(&self) -> Status {
        match self.status {
            Status::Idle if self.parked == Some(true) => Status::Waiting,
            status => status,
        }
    }
}
