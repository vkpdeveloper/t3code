//! The wire shapes of `packages/contracts/src/issue.ts` and `issueTracker.ts`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Where a page of one tracker's list continues, by `"{host} {scope}"`.
pub type Cursors = BTreeMap<String, String>;

/// Names one issue to the server. The project lends its credentials.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueRef {
    pub project_id: Arc<str>,
    pub tracker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub scope: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

impl Actor {
    pub fn shown(&self) -> &str {
        self.name.as_deref().filter(|name| !name.trim().is_empty()).unwrap_or(&self.login)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Open,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IssueState {
    pub category: Category,
    pub name: String,
    #[serde(default)]
    pub close_reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Label {
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Urgent,
    High,
    Medium,
    Low,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub tracker: String,
    pub host: String,
    pub scope: String,
    pub key: String,
    pub display_key: String,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub author: Option<Actor>,
    pub state: IssueState,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub closed_at: Option<String>,
    #[serde(default)]
    pub assignees: Vec<Actor>,
    #[serde(default)]
    pub labels: Vec<Label>,
    #[serde(default)]
    pub comment_count: i64,
    #[serde(default)]
    pub priority: Option<Priority>,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub due_date: Option<String>,
    #[serde(default)]
    pub account_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[serde(flatten)]
    pub issue: Summary,
    pub project_id: Arc<str>,
    pub project_title: String,
}

impl Entry {
    pub fn reference(&self) -> IssueRef {
        IssueRef {
            project_id: self.project_id.clone(),
            tracker: self.issue.tracker.clone(),
            host: Some(self.issue.host.clone()),
            scope: self.issue.scope.clone(),
            key: self.issue.key.clone(),
            account_id: self.issue.account_id.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub create: bool,
    pub edit: bool,
    pub comment: bool,
    pub labels: bool,
    pub assignees: bool,
    pub reactions: bool,
    pub templates: bool,
    pub search: bool,
    pub comment_replies: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerSummary {
    pub tracker: String,
    pub host: String,
    #[serde(default)]
    pub project_count: usize,
    #[serde(default)]
    pub capabilities: Option<Capabilities>,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectError {
    pub project_id: Arc<str>,
    pub project_title: String,
    pub message: String,
}

/// One place issues live in: a repository, or a project of a separate tracker.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScopeRef {
    pub project_id: Arc<str>,
    pub tracker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ListResult {
    pub trackers: Vec<TrackerSummary>,
    pub entries: Vec<Entry>,
    pub errors: Vec<ProjectError>,
    pub next_cursors: Cursors,
    pub scopes: Option<Vec<ScopeRef>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Permissions {
    pub set_state: bool,
    pub comment: bool,
    pub edit: bool,
    pub labels: bool,
    pub assignees: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    pub content: String,
    pub count: i64,
    #[serde(default)]
    pub actors: Vec<String>,
    #[serde(default)]
    pub viewer_has_reacted: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    #[serde(default)]
    pub author: Option<Actor>,
    pub body: String,
    pub created_at: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub reactions: Option<Vec<Reaction>>,
    #[serde(default)]
    pub internal: bool,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub edited_at: Option<String>,
    #[serde(default)]
    pub viewer_can_edit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct EventReference {
    pub repository: String,
    pub number: u64,
    pub kind: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub kind: String,
    #[serde(default)]
    pub actor: Option<Actor>,
    pub created_at: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub reference: Option<EventReference>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedPullRequest {
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: String,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub closes_issue: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    #[serde(flatten)]
    pub issue: Summary,
    pub project_id: Arc<str>,
    pub project_title: String,
    #[serde(default)]
    pub writable: bool,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub viewer_permissions: Permissions,
    #[serde(default)]
    pub states: Vec<IssueState>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub reactions: Option<Vec<Reaction>>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub comment_audiences: bool,
    #[serde(default)]
    pub comments_cursor: Option<String>,
    #[serde(default)]
    pub comments_unavailable: bool,
    #[serde(default)]
    pub events: Vec<Event>,
    #[serde(default)]
    pub linked_pull_requests: Vec<LinkedPullRequest>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentsPage {
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub login: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    /// What the tracker wants back when it is not the login.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Candidates {
    pub labels: Vec<Label>,
    pub assignees: Vec<Person>,
    /// The people listed are only the first; the server searches the rest.
    pub assignee_search: bool,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub about: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub assignees: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ExternalTemplate {
    pub name: String,
    #[serde(default)]
    pub about: Option<String>,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Templates {
    #[serde(default)]
    pub templates: Vec<Template>,
    #[serde(default)]
    pub external_templates: Vec<ExternalTemplate>,
    #[serde(default = "yes")]
    pub blank_issues_enabled: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedThread {
    pub id: Arc<str>,
    pub title: String,
    #[serde(default)]
    pub archived_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Trackers {
    pub trackers: Vec<TrackerAccount>,
    /// Accounts beside each tracker's first. Older servers leave these and their projects out.
    pub accounts: Vec<TrackerAccount>,
    pub bindings: BTreeMap<String, TrackerBinding>,
    pub account_bindings: BTreeMap<String, TrackerBinding>,
}

/// One workspace of a tracker that is not a Git host.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerAccount {
    pub tracker: String,
    #[serde(default)]
    pub account_id: Option<String>,
    #[serde(default)]
    pub workspace: Option<String>,
    /// Who it signs in as. None when it does not work.
    #[serde(default)]
    pub account: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackerBinding {
    pub tracker: String,
    #[serde(default)]
    pub account_id: Option<String>,
    pub scope: String,
    #[serde(default)]
    pub additional_scopes: Vec<String>,
}
