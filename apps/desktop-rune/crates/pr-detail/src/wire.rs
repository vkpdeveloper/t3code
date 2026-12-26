//! What the server says about a pull request, as `packages/contracts/src/pullRequest.ts` has it.

use serde::{Deserialize, Serialize};
use t3_prefs::parse_time;

/// Named values. A newer server may send ones this app does not know.
macro_rules! named {
    ($($name:ident { $($variant:ident = $text:literal,)+ })+) => {$(
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant,)+
            #[default]
            #[serde(other)]
            Unknown,
        }

        impl $name {
            #[allow(dead_code)]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)+
                    Self::Unknown => "",
                }
            }
        }
    )+};
}

/// Structs whose missing fields read as empty.
macro_rules! records {
    ($($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident: $type:ty,)* })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(rename_all = "camelCase", default)]
        pub struct $name {
            $($(#[$field_meta])* pub $field: $type,)*
        }
    )+};
}

named! {
    State { Open = "open", Closed = "closed", Merged = "merged", }
    Mergeability { Mergeable = "mergeable", Conflicting = "conflicting", }
    MergeMethod {
        Merge = "merge",
        Squash = "squash",
        Rebase = "rebase",
        FastForward = "fast-forward",
    }
    UpdateMethod { Merge = "merge", Rebase = "rebase", }
    Action {
        Merge = "merge",
        Ready = "ready",
        Draft = "draft",
        Close = "close",
        Reopen = "reopen",
        DeleteBranch = "delete-branch",
        UpdateBranch = "update-branch",
        EnableAutoMerge = "enable-auto-merge",
        DisableAutoMerge = "disable-auto-merge",
        Revert = "revert",
        ApproveWorkflows = "approve-workflows",
    }
    BaseComparison { UpToDate = "up-to-date", Behind = "behind", }
    ReviewDecision {
        Approved = "approved",
        ChangesRequested = "changes-requested",
        ReviewRequired = "review-required",
    }
    CheckStatus {
        Pending = "pending",
        ActionRequired = "action-required",
        Success = "success",
        Failure = "failure",
        Skipped = "skipped",
        Neutral = "neutral",
        Cancelled = "cancelled",
    }
    Emoji {
        ThumbsUp = "thumbs-up",
        ThumbsDown = "thumbs-down",
        Laugh = "laugh",
        Hooray = "hooray",
        Confused = "confused",
        Heart = "heart",
        Rocket = "rocket",
        Eyes = "eyes",
    }
    CommentKind {
        Issue = "issue-comment",
        Line = "review-comment",
        Review = "review",
    }
    Verdict {
        Comment = "comment",
        Approve = "approve",
        RequestChanges = "request-changes",
    }
    QueueState {
        Queued = "queued",
        AwaitingChecks = "awaiting-checks",
        Mergeable = "mergeable",
        Unmergeable = "unmergeable",
        Locked = "locked",
    }
    Visibility { Public = "public", Private = "private", }
}

records! {
    Actor {
        is_bot: Option<bool>,
        login: String,
        name: Option<String>,
        avatar_url: Option<String>,
    }
    Label { name: String, color: Option<String>, }
    Check {
        name: String,
        status: CheckStatus,
        description: Option<String>,
        url: Option<String>,
    }
    Reaction { content: Emoji, count: u32, actors: Vec<Actor>, viewer_has_reacted: bool, }
    Comment {
        id: String,
        kind: CommentKind,
        author: Option<Actor>,
        body: String,
        created_at: String,
        edited_at: Option<String>,
        url: Option<String>,
        path: Option<String>,
        review_state: Option<String>,
        approval_confirmed: Option<bool>,
        reactions: Vec<Reaction>,
        can_edit: Option<bool>,
    }
    Thread {
        id: String,
        path: Option<String>,
        line: Option<u32>,
        is_resolved: bool,
        is_outdated: bool,
        comments: Vec<Comment>,
        comment_count: Option<usize>,
        next_comments_cursor: Option<String>,
        can_resolve: Option<bool>,
    }
    Commit {
        oid: String,
        message_headline: String,
        committed_date: String,
        additions: Option<u32>,
        deletions: Option<u32>,
    }
    ReviewCapabilities { inline_comment: bool, reply: bool, resolve: bool, verdicts: Vec<Verdict>, }
    ReviewerCapabilities { request: bool, list_candidates: bool, search_candidates: bool, }
    EditCapabilities { change_request: bool, comment: bool, maintainer_edits: bool, }
    Capabilities {
        diff: bool,
        comment: bool,
        actions: Vec<Action>,
        merge_methods: Vec<MergeMethod>,
        delete_branch: bool,
        update_methods: Vec<UpdateMethod>,
        reactions: bool,
        review: ReviewCapabilities,
        reviewers: ReviewerCapabilities,
        edit: EditCapabilities,
        stacks: bool,
        stack_actions: bool,
        stack_auto_merge: bool,
        labels: bool,
        artifacts: bool,
    }
    Permissions {
        stack_rebase: bool,
        actions: Vec<Action>,
        comment: bool,
        resolve: bool,
        verdicts: Vec<Verdict>,
        request_reviewers: bool,
        update_methods: Vec<UpdateMethod>,
        labels: bool,
        edit_change_request: Option<bool>,
        maintainer_edits: bool,
        approval_advisory: bool,
    }
    /// The methods the repository allows.
    MergeCapabilities {
        merge: bool,
        squash: bool,
        rebase: bool,
        #[serde(rename = "fast-forward")]
        fast_forward: bool,
    }
    MergeQueue { state: QueueState, position: Option<u32>, }
    QueueRemoval { id: String, removed_at: String, reason: Option<String>, }
    Detail {
        provider: String,
        capabilities: Capabilities,
        viewer_permissions: Permissions,
        project_id: String,
        workspace_root: String,
        repository: String,
        number: u64,
        title: String,
        body: String,
        url: String,
        author: Option<Actor>,
        state: State,
        is_draft: bool,
        mergeability: Mergeability,
        additions: u32,
        deletions: u32,
        changed_files: u32,
        head_branch: String,
        head_repository_name_with_owner: Option<String>,
        head_sha: Option<String>,
        base_branch: String,
        created_at: String,
        updated_at: String,
        /// When the server asked the host, in milliseconds.
        observed_at: Option<i64>,
        merged_at: Option<String>,
        merged_by: Option<Actor>,
        closed_at: Option<String>,
        reviewers: Vec<Actor>,
        labels: Vec<Label>,
        checks: Vec<Check>,
        merge_capabilities: MergeCapabilities,
        viewer: Option<String>,
        base_comparison: BaseComparison,
        behind_by: Option<u32>,
        auto_merge_enabled: Option<bool>,
        auto_merge_method: Option<MergeMethod>,
        /// The host merges nothing at once until every thread is resolved. Auto-merge can still wait.
        unresolved_threads_block_merge: bool,
        merge_queue: Option<MergeQueue>,
        workflow_approvals_required: Option<u32>,
        review_decision: Option<ReviewDecision>,
        merge_queue_removal: Option<QueueRemoval>,
        maintainer_can_modify: Option<bool>,
        visibility: Visibility,
    }
    ChecksReply {
        observed_at: Option<i64>,
        checks: Vec<Check>,
        workflow_approvals_required: Option<u32>,
    }
    Activity {
        current_approvers: Option<Vec<Actor>>,
        author: Option<Actor>,
        reviewers: Option<Vec<Actor>>,
        comments: Vec<Comment>,
        comment_count: usize,
        comments_truncated: bool,
        review_threads: Vec<Thread>,
        overview_threads: Vec<Thread>,
        commits: Vec<Commit>,
        reactions: Vec<Reaction>,
    }
    Layer {
        number: u64,
        title: Option<String>,
        is_draft: bool,
        head_sha: Option<String>,
        head_branch: String,
        state: State,
    }
    /// Pull requests built on one another, the bottom one first.
    Stack { number: u64, url: String, base: String, layers: Vec<Layer>, }
    /// Someone or some label that can be put on the pull request.
    Candidate {
        id: String,
        kind: String,
        login: String,
        name: Option<String>,
        avatar_url: Option<String>,
        color: Option<String>,
        description: Option<String>,
        is_requested: bool,
        is_applied: bool,
    }
    Candidates { candidates: Vec<Candidate>, truncated: bool, }
    Artifact {
        number: u64,
        name: String,
        author: Option<String>,
        commit_sha: Option<String>,
        markdown: Option<String>,
        html_updated_at: Option<String>,
    }
    /// One page of them. `html` is there when one of them was asked for.
    Artifacts { items: Vec<Artifact>, has_next_page: bool, html: Option<String>, }
    LinkedThread { id: String, title: String, archived_at: Option<String>, }
    LinkedThreads { threads: Vec<LinkedThread>, }
}

impl MergeCapabilities {
    pub fn allows(&self, method: MergeMethod) -> bool {
        match method {
            MergeMethod::Merge => self.merge,
            MergeMethod::Squash => self.squash,
            MergeMethod::Rebase => self.rebase,
            MergeMethod::FastForward => self.fast_forward,
            MergeMethod::Unknown => false,
        }
    }
}

impl Comment {
    pub fn at(&self) -> i64 {
        parse_time(&self.created_at).unwrap_or_default()
    }

    pub fn login(&self) -> &str {
        self.author.as_ref().map_or("ghost", |author| &author.login)
    }
}
