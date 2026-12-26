use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    Actor, Attachment, CheckpointFile, FileTotals, ModelSelection, PlanStep, RemoteChild,
    RequestKind, Status, ThreadReference,
};
use crate::wire::{Id, Timestamp, records, utf16_len};

records! {
    /// One entry of a thread's timeline.
    pub struct Item {
        pub id: Id,
        pub thread_id: Id,
        pub run_id: Option<Id>,
        pub node_id: Option<Id>,
        pub provider_thread_id: Option<Id>,
        pub provider_turn_id: Option<Id>,
        /// The tool call or subagent this happened inside.
        pub parent_item_id: Option<Id>,
        /// Position in its thread.
        pub ordinal: i64,
        pub status: Status,
        pub title: Option<String>,
        pub started_at: Option<Timestamp>,
        pub completed_at: Option<Timestamp>,
        pub updated_at: Timestamp,
        /// Why a tool call never ran.
        pub tool_non_execution_kind: Option<Id>,
        /// `browser` or `computer`.
        pub tool_surface: Option<Id>,
        pub tool_icon: Option<Value>,
        pub tool_source: Option<Value>,
        #[serde(skip)]
        pub body: ItemBody,
        /// Changes whenever anything above does, streamed text included. Unique across the store,
        /// so a row built from it can be kept for as long as the number stays the same.
        #[serde(skip)]
        pub revision: u64,
        #[serde(skip)]
        pub(crate) utf16: usize,
    }

    pub struct UserMessage {
        pub message_id: Id,
        pub created_by: Actor,
        pub creation_source: Id,
        /// `turn_start`, `queued_turn`, `steer` or `promoted_queued_to_steer`.
        pub input_intent: Id,
        pub text: String,
        /// Structured context: `version` and `records`.
        pub context: Option<Value>,
        pub attachments: Vec<Attachment>,
        pub model_switch: Option<ModelSwitch>,
        pub scheduled_task_id: Option<Id>,
        /// Sent by another thread's agent.
        pub sender_thread_id: Option<Id>,
        pub linked_sender: Option<ThreadReference>,
        /// Set on the `/compact` T3 Code sent on its own.
        pub idle_compaction: Option<Id>,
        pub workflow_script: Option<bool>,
        pub fresh_context: Option<bool>,
    }

    pub struct ModelSwitch {
        pub from: ModelSelection,
        pub to: ModelSelection,
    }

    pub struct AssistantMessage {
        pub message_id: Id,
        pub text: String,
        /// `commentary`, `partial_answer` or `final_answer`.
        pub phase: Option<Id>,
        pub delivery: Option<Value>,
        pub attachments: Vec<Attachment>,
        /// Pixel sizes of embedded local images, by markdown destination.
        pub media_sizes: Option<Value>,
        pub streaming: bool,
    }

    pub struct Reasoning {
        pub text: String,
        /// `text` is a preview; [`crate::load_item`] fetches the rest.
        pub text_omitted: bool,
        pub streaming: bool,
    }

    pub struct ProposedPlan {
        pub plan_id: Id,
        pub markdown: String,
        pub streaming: bool,
    }

    pub struct TodoList {
        pub plan_id: Id,
        pub steps: Vec<PlanStep>,
        pub explanation: Option<String>,
    }

    pub struct UserInputRequest {
        pub request_id: Id,
        pub questions: Vec<Question>,
        /// The answers, once given.
        pub question_answer: Option<Value>,
        pub answered_by: Option<ThreadReference>,
        /// `message` when the answer goes to the agent as a message.
        pub response_mode: Option<Id>,
    }

    pub struct Question {
        pub id: Id,
        pub header: String,
        pub question: String,
        pub options: Vec<QuestionOption>,
        pub multi_select: bool,
        pub min_selections: Option<u32>,
        /// None means allowed.
        pub allow_custom_answer: Option<bool>,
        pub initial_answer: Option<String>,
        pub required: Option<bool>,
    }

    pub struct QuestionOption {
        pub label: String,
        pub description: String,
        /// What to answer with. The label, when absent.
        pub value: Option<String>,
        pub preview: Option<String>,
    }

    pub struct FileChange {
        pub file_name: String,
        pub additions: Option<u64>,
        pub deletions: Option<u64>,
        pub diff_str: Option<String>,
        pub old_str: Option<String>,
        pub new_str: Option<String>,
        pub operation: Option<Id>,
        pub changes: Vec<FileChangeDetail>,
    }

    pub struct FileChangeDetail {
        pub operation: Id,
        pub path: String,
        pub old_path: Option<String>,
        pub file_type: Option<String>,
        pub mime_type: Option<String>,
    }

    pub struct CommandExecution {
        pub input: String,
        pub saved_output_path: Option<String>,
        pub description: Option<String>,
        pub output: Option<String>,
        /// The output was held back; [`crate::load_item`] fetches it.
        pub output_omitted: bool,
        pub output_indicates_failure: Option<bool>,
        pub exit_code: Option<i64>,
        pub monitor: bool,
        pub completion_wake: Option<Id>,
    }

    pub struct FileSearch {
        pub pattern: Option<String>,
        pub results: Vec<FileSearchResult>,
    }

    pub struct FileSearchResult {
        pub file_name: String,
        pub line: Option<u32>,
        pub column: Option<u32>,
        pub preview: Option<String>,
    }

    pub struct WebSearch {
        pub patterns: Vec<String>,
        pub results: Vec<WebSearchResult>,
    }

    pub struct WebSearchResult {
        pub title: Option<String>,
        pub url: Option<String>,
        pub snippet: Option<String>,
    }

    pub struct ApprovalRequest {
        pub request_id: Id,
        pub request_kind: RequestKind,
        pub prompt: Option<String>,
        pub reason: Option<String>,
        /// Why it was asked although the thread has full access: `ask_rule` or `provider_check`.
        pub full_access_override: Option<Id>,
        pub app_name: Option<String>,
        pub push_hooks: Option<PushHooks>,
        pub options: Option<Vec<ApprovalOption>>,
    }

    /// The repository's own push hooks, which run only once approved.
    pub struct PushHooks {
        pub branch: String,
        pub files: Vec<String>,
        pub commands: Vec<PushHookCommand>,
    }

    pub struct PushHookCommand {
        pub name: String,
        pub command: String,
    }

    pub struct ApprovalOption {
        pub decision: Id,
        pub label: String,
        pub warning: Option<String>,
        pub scope: Option<Id>,
    }

    pub struct CheckpointItem {
        pub checkpoint_id: Id,
        pub scope_id: Id,
        pub files: Vec<CheckpointFile>,
        pub files_total: Option<FileTotals>,
        /// The files were held back; [`crate::load_item`] fetches them.
        pub files_omitted: bool,
    }

    pub struct InterruptRequest {
        pub message: String,
        pub stopped_by: Option<ThreadReference>,
        /// The provider did not confirm the stop, so offer to force it.
        pub unresponsive_at: Option<Timestamp>,
    }

    pub struct InterruptResult {
        pub message: String,
    }

    pub struct SystemNotice {
        pub message: String,
        pub level: Option<Id>,
        pub mcp_sign_in: Option<Value>,
    }

    pub struct ErrorItem {
        pub failure: Failure,
        pub retry: Option<Retry>,
    }

    pub struct Failure {
        /// `usage_limit`, `provider_error`, `transport_error`, `permission_error`,
        /// `validation_error` or `unknown`.
        pub class: Id,
        pub message: String,
        pub code: Option<Id>,
        pub retryable: Option<bool>,
        pub reset_at: Option<Timestamp>,
        pub verification_url: Option<String>,
    }

    pub struct Retry {
        pub attempt: u32,
        pub max_attempts: Option<u32>,
        pub retry_delay_ms: Option<u64>,
    }

    pub struct Compaction {
        pub driver: Option<Id>,
        pub summary: Option<String>,
        pub before_token_count: Option<u64>,
        pub after_token_count: Option<u64>,
    }

    /// The conversation moved to another provider or model.
    pub struct HandoffItem {
        pub context_handoff_id: Id,
        pub from_provider_instance_id: Option<Id>,
        pub to_provider_instance_id: Option<Id>,
        pub from_model_selections: Vec<ModelSelection>,
        pub to_model: Option<Id>,
        pub strategy: Id,
        pub summary: Option<String>,
    }

    pub struct ForkItem {
        pub source: super::ForkPoint,
        pub target_thread_id: Id,
        pub provider_thread_id: Option<Id>,
    }

    pub struct ThreadCreated {
        pub target_thread_id: Id,
        pub target_run_id: Option<Id>,
        pub target_provider_instance_id: Option<Id>,
        pub target_model: Option<Id>,
    }

    pub struct SecretRequest {
        pub label: String,
        pub reason: String,
        pub url: Option<String>,
        pub placeholder: Option<String>,
        pub delivery: Option<Id>,
        pub fields: Vec<SecretField>,
        /// `pending`, `saved`, `declined` or `cancelled`.
        pub secret_status: Id,
    }

    pub struct SecretField {
        pub name: String,
        pub label: String,
        pub placeholder: Option<String>,
        pub secret: Option<bool>,
        pub optional: Option<bool>,
    }

    pub struct LinkRequest {
        pub url: Option<String>,
        pub reason: String,
        pub environment_id: Option<Id>,
        pub label: Option<String>,
        pub hint: Option<String>,
        pub requested_access: Option<Id>,
        pub link_status: Id,
        pub linked_environment_id: Option<Id>,
        pub linked_label: Option<String>,
        pub linked_access: Option<Id>,
        pub failure: Option<String>,
    }

    pub struct FeedbackRequest {
        pub preview: Value,
        pub conversation_trace: Option<Value>,
        pub feedback_status: Id,
    }

    pub struct HandoffRequest {
        pub environment_id: Option<Id>,
        pub label: Option<String>,
        pub project_id: Option<Id>,
        pub continuation_prompt: Option<String>,
        pub handoff_status: Id,
        pub accepted_environment_id: Option<Id>,
        pub accepted_label: Option<String>,
        pub accepted_handoff_id: Option<Id>,
        pub failure: Option<String>,
    }

    /// A subagent's place in the timeline. [`crate::ThreadDetail::subagent`] has its live record.
    pub struct SubagentItem {
        pub subagent_id: Id,
        pub origin: Id,
        pub driver: Id,
        pub provider_instance_id: Id,
        pub child_thread_id: Option<Id>,
        pub remote_child: Option<RemoteChild>,
        pub prompt: String,
        pub progress: Option<String>,
        pub result: Option<String>,
        pub prompt_omitted: bool,
        pub result_omitted: bool,
    }

    pub struct DynamicTool {
        pub tool_name: Option<String>,
        pub viewed_image_path: Option<String>,
        pub viewed_image_dimensions: Option<Value>,
        pub input: Value,
        pub output: Option<Value>,
        /// The output was held back; [`crate::load_item`] fetches it.
        pub output_omitted: bool,
        pub output_expired: bool,
    }

    /// News about work that ran on its own, such as a finished background command.
    pub struct NotificationItem {
        /// `kind` says what it is about: `subagent`, `command`, `monitor` and so on.
        pub source: Value,
        pub outcome: Id,
        pub summary: String,
        pub detail: Option<String>,
        pub source_run_id: Option<Id>,
        pub threads: Vec<ThreadReference>,
        pub detail_truncated: bool,
    }

}

/// What an [`Item`] is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ItemBody {
    UserMessage(Box<UserMessage>),
    AssistantMessage(AssistantMessage),
    Reasoning(Reasoning),
    ProposedPlan(ProposedPlan),
    TodoList(TodoList),
    UserInputRequest(UserInputRequest),
    ApprovalRequest(ApprovalRequest),
    FileChange(FileChange),
    CommandExecution(CommandExecution),
    FileSearch(FileSearch),
    WebSearch(WebSearch),
    DynamicTool(DynamicTool),
    Subagent(SubagentItem),
    Checkpoint(CheckpointItem),
    Notification(NotificationItem),
    RunInterruptRequest(InterruptRequest),
    RunInterruptResult(InterruptResult),
    SystemNotice(SystemNotice),
    Error(ErrorItem),
    Compaction(Compaction),
    Handoff(HandoffItem),
    Fork(ForkItem),
    ThreadCreated(ThreadCreated),
    SecretRequest(SecretRequest),
    LinkRequest(LinkRequest),
    FeedbackRequest(FeedbackRequest),
    HandoffRequest(HandoffRequest),
    /// A kind this build does not know, or one it could not read: the whole item as sent, with its
    /// kind under `type`.
    #[serde(untagged)]
    Other(Value),
}

impl Default for ItemBody {
    fn default() -> Self {
        Self::Other(Value::Null)
    }
}

impl Item {
    /// Reads an item as sent. None only when it has no id.
    pub fn from_wire(value: Value) -> Option<Self> {
        let mut item = Self::deserialize(&value).ok()?;
        if item.id.is_empty() {
            return None;
        }
        item.body = ItemBody::deserialize(&value).unwrap_or(ItemBody::Other(value));
        item.utf16 = item.streaming_text().map_or(0, utf16_len);
        Some(item)
    }

    /// The text of a message, a thought or a proposed plan.
    pub fn text(&self) -> Option<&str> {
        match &self.body {
            ItemBody::UserMessage(body) => Some(&body.text),
            _ => self.streaming_text(),
        }
    }

    /// Whether more text is still arriving.
    pub fn is_streaming(&self) -> bool {
        match &self.body {
            ItemBody::AssistantMessage(body) => body.streaming,
            ItemBody::Reasoning(body) => body.streaming,
            ItemBody::ProposedPlan(body) => body.streaming,
            _ => false,
        }
    }

    /// Whether the server held some of it back, which [`crate::load_item`] fetches.
    pub fn is_partial(&self) -> bool {
        match &self.body {
            ItemBody::Reasoning(body) => body.text_omitted,
            ItemBody::CommandExecution(body) => body.output_omitted,
            ItemBody::DynamicTool(body) => body.output_omitted,
            ItemBody::Checkpoint(body) => body.files_omitted,
            ItemBody::Subagent(body) => body.prompt_omitted || body.result_omitted,
            _ => false,
        }
    }

    fn streaming_text(&self) -> Option<&str> {
        match &self.body {
            ItemBody::AssistantMessage(body) => Some(&body.text),
            ItemBody::Reasoning(body) => Some(&body.text),
            ItemBody::ProposedPlan(body) => Some(&body.markdown),
            _ => None,
        }
    }

    pub(crate) fn streaming_mut(&mut self) -> Option<(&mut String, &mut bool)> {
        match &mut self.body {
            ItemBody::AssistantMessage(body) => Some((&mut body.text, &mut body.streaming)),
            ItemBody::Reasoning(body) => Some((&mut body.text, &mut body.streaming)),
            ItemBody::ProposedPlan(body) => Some((&mut body.markdown, &mut body.streaming)),
            _ => None,
        }
    }
}
