use serde_json::Value;

use crate::wire::{Id, Timestamp, names, records};

records! {
    /// Which model runs, on which configured provider.
    #[derive(Eq)]
    pub struct ModelSelection {
        pub instance_id: Id,
        pub model: Id,
        /// Traits such as reasoning effort. Null when the model runs with its defaults.
        #[serde(skip_serializing_if = "Value::is_null")]
        pub options: Value,
    }

    pub struct Project {
        pub id: Id,
        pub title: String,
        /// Someone renamed the project, so its title is not the folder's name.
        pub has_custom_title: Option<bool>,
        pub workspace_root: String,
        /// Absent until the server has looked at the folder's Git remotes.
        pub repository_identity: Option<RepositoryIdentity>,
        pub default_model_selection: Option<ModelSelection>,
        /// `local` or `worktree`.
        pub default_thread_env_mode: Option<Id>,
        pub auto_pull: Option<bool>,
        pub favicon_path: Option<String>,
        pub project_icon: Option<ProjectIcon>,
        pub scripts: Vec<ProjectScript>,
        pub tracked_folders: Vec<TrackedFolder>,
        pub pinned_at: Option<Timestamp>,
        pub archived_at: Option<Timestamp>,
        pub created_at: Timestamp,
        pub updated_at: Timestamp,
        /// Changes whenever anything above does. Unique across the store.
        #[serde(skip)]
        pub revision: u64,
    }

    pub struct RepositoryIdentity {
        /// Projects that share it are checkouts of one repository.
        pub canonical_key: Id,
        pub web_url: Option<String>,
        pub root_path: Option<String>,
        pub display_name: Option<String>,
        /// `github`, `gitlab` and so on.
        pub provider: Option<Id>,
        pub owner: Option<String>,
        pub name: Option<String>,
        /// The repository a fork came from.
        pub origin: Option<Value>,
        pub locator: Value,
    }

    /// `emoji` has `emoji`; `lucide` has `name` and `color`; `monogram` has `text` and `color`.
    pub struct ProjectIcon {
        pub kind: Id,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub emoji: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub color: Option<Id>,
    }

    pub struct ProjectScript {
        pub id: Id,
        pub name: String,
        pub command: String,
        pub icon: ScriptIcon,
        pub run_on_worktree_create: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub run_on_settle: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub stop_on_settle: Option<bool>,
        #[serde(rename = "async", skip_serializing_if = "Option::is_none")]
        pub in_background: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub preview_url: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub auto_open_preview: Option<bool>,
    }

    /// A folder the project works in besides its own.
    pub struct TrackedFolder {
        pub path: String,
        pub name: String,
        /// The server found this repository itself. Never sent back.
        #[serde(skip_serializing)]
        pub discovered: bool,
    }
}

names! {
    pub enum ScriptIcon {
        Play = "play", Test = "test", Lint = "lint", Configure = "configure", Build = "build",
        Debug = "debug",
    }
}
