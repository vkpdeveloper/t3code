//! What the card reads from the server beside the thread itself, as the server sends it. Only the
//! fields it draws are here, and an older server may leave any of them out.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

macro_rules! wire {
    ($(pub struct $name:ident { $($(#[$meta:meta])* pub $field:ident: $type:ty,)* })+) => {$(
        #[derive(Clone, Debug, Default, PartialEq, Deserialize)]
        #[serde(default, rename_all = "camelCase")]
        pub(crate) struct $name { $($(#[$meta])* pub $field: $type,)* }
    )+};
}

wire! {
    pub struct VcsLocal {
        pub is_repo: bool,
        pub ref_name: Option<String>,
        pub working_tree: Lines,
        pub branch_changes: Option<Lines>,
    }

    pub struct Lines {
        pub base_ref: Option<String>,
        pub insertions: u64,
        pub deletions: u64,
        pub file_count: Option<u64>,
        pub files: Vec<Value>,
    }

    pub struct VcsRemote {
        pub pr: Option<BranchPull>,
    }

    pub struct BranchPull {
        pub number: u64,
        pub title: String,
        pub url: String,
        pub base_ref: String,
        pub head_ref: String,
        pub state: String,
        pub is_draft: Option<bool>,
    }

    pub struct TaskFolder {
        pub root: String,
        pub project_root: String,
        pub repositories: Vec<TaskRepository>,
    }

    pub struct TaskRepository {
        pub repository_path: String,
        pub worktree_path: String,
        pub name: String,
    }

    pub struct Folder {
        pub path: String,
        pub name: String,
        pub state: String,
    }

    pub struct LocalServer {
        pub host: String,
        pub port: u16,
        pub url: String,
        pub process_name: Option<String>,
        pub pid: Option<u32>,
        pub terminal: Option<Owner>,
        pub agent: Option<Owner>,
    }

    pub struct Owner {
        pub thread_id: String,
    }

    pub struct Task {
        pub id: String,
        pub title: String,
        pub enabled: bool,
        pub schedule: Schedule,
        pub thread_id: Option<String>,
        pub next_run_at: Option<String>,
        pub last_run_status: String,
        pub last_run_queued: Option<bool>,
        pub last_run_in_progress: Option<bool>,
        pub blocked_by_policy: Option<String>,
    }

    pub struct Schedule {
        #[serde(rename = "type")]
        pub kind: String,
        pub every_ms: Option<i64>,
        pub time_of_day: Option<String>,
        /// 0 is Sunday.
        pub weekdays: Option<Vec<u8>>,
        pub run_at: Option<String>,
    }

    pub struct PullDetail {
        pub title: String,
        pub state: String,
        pub is_draft: bool,
        pub mergeability: String,
        pub additions: u64,
        pub deletions: u64,
        pub changed_files: u64,
        pub head_branch: String,
        pub base_branch: String,
        pub head_sha: Option<String>,
        pub checks: Vec<Check>,
        pub capabilities: PullCapabilities,
        pub viewer_permissions: PullPermissions,
        /// Absent means the host did not say, which allows every method.
        pub merge_capabilities: Option<BTreeMap<String, bool>>,
    }

    pub struct PullCapabilities {
        pub actions: Vec<String>,
        pub merge_methods: Vec<String>,
    }

    pub struct PullPermissions {
        pub actions: Vec<String>,
    }

    pub struct Checks {
        pub state: String,
        pub checks: Vec<Check>,
    }

    pub struct Check {
        pub name: String,
        pub status: String,
        pub description: Option<String>,
        pub url: Option<String>,
        /// Stands for checks the host could not list, so nothing waits on it.
        pub placeholder: Option<bool>,
    }

    pub struct IssueDetail {
        pub title: String,
        pub state: IssueState,
        pub assignees: Vec<Actor>,
        pub comment_count: u64,
    }

    pub struct IssueState {
        pub category: String,
        pub name: String,
        pub close_reason: Option<String>,
    }

    pub struct Actor {
        pub login: String,
        pub name: Option<String>,
        pub avatar_url: Option<String>,
    }

    pub struct Host {
        pub cpu_utilization: Option<f64>,
        pub cpu_count: u64,
        pub available_memory_bytes: u64,
        pub total_memory_bytes: u64,
        pub disk_free_bytes: Option<u64>,
        pub disk_total_bytes: Option<u64>,
    }

    pub struct Limits {
        pub windows: Vec<LimitWindow>,
        pub needs_usage_access: Option<bool>,
        pub unavailable: Option<Unavailable>,
    }

    pub struct LimitWindow {
        pub id: String,
        pub kind: String,
        pub label: String,
        pub used_percent: f64,
        pub resets_at: Option<String>,
        pub window_duration_mins: Option<f64>,
    }

    pub struct Unavailable {
        pub reason: String,
        pub message: Option<String>,
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Vcs {
    pub local: VcsLocal,
    pub remote: Option<VcsRemote>,
}

impl Vcs {
    /// Folds one `subscribeVcsStatus` event into what is known.
    pub fn apply(&mut self, event: &Value) {
        if let Some(local) = event.get("local") {
            self.local = read(local).unwrap_or_default();
        }
        if let Some(remote) = event.get("remote") {
            self.remote = read(remote);
        }
    }

    /// The lines to report and what they are measured against: the whole branch once it has
    /// commits of its own, else what is not committed.
    pub fn changes(&self) -> &Lines {
        let has_lines = |lines: &&Lines| lines.insertions > 0 || lines.deletions > 0;
        let (branch, tree) = (self.local.branch_changes.as_ref(), &self.local.working_tree);
        branch.filter(has_lines).or(Some(tree).filter(has_lines)).or(branch).unwrap_or(tree)
    }
}

impl Lines {
    pub fn count(&self) -> u64 {
        self.file_count.unwrap_or(self.files.len() as u64)
    }
}

pub(crate) fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    T::deserialize(value).ok()
}

/// Reads a list and leaves out what this version cannot read.
pub(crate) fn read_list<T: DeserializeOwned>(from: &Value, key: &str) -> Vec<T> {
    from.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(read).collect()
}
