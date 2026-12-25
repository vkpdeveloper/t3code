//! What the server says about a checkout, and the stream that keeps it current.

use serde::Deserialize;
use serde_json::Value;

/// The branch, its remote and the uncommitted changes of one checkout.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    #[serde(flatten)]
    pub local: Local,
    #[serde(flatten)]
    pub remote: Remote,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Local {
    pub is_repo: bool,
    pub source_control_provider: Option<Provider>,
    #[serde(default)]
    pub has_primary_remote: bool,
    #[serde(default)]
    pub is_default_ref: bool,
    /// None while HEAD is detached.
    pub ref_name: Option<String>,
    #[serde(default)]
    pub has_working_tree_changes: bool,
    #[serde(default)]
    pub working_tree: WorkingTree,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    #[serde(default)]
    pub has_upstream: bool,
    #[serde(default)]
    pub ahead_count: u32,
    #[serde(default)]
    pub behind_count: u32,
    /// Commits the default branch does not have, pushed or not. Older servers leave it out.
    pub ahead_of_default_count: Option<u32>,
    pub pr: Option<PullRequest>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Provider {
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkingTree {
    #[serde(default)]
    pub files: Vec<ChangedFile>,
    #[serde(default)]
    pub files_omitted: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    #[serde(default)]
    pub insertions: u32,
    #[serde(default)]
    pub deletions: u32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct PullRequest {
    pub number: u32,
    pub title: String,
    pub url: String,
    /// `open`, `closed` or `merged`.
    pub state: String,
}

#[derive(Deserialize)]
#[serde(tag = "_tag", rename_all = "camelCase")]
enum Event {
    Snapshot { local: Local, remote: Option<Remote> },
    LocalUpdated { local: Local },
    RemoteUpdated { remote: Option<Remote> },
}

impl Status {
    /// The status after one event of the stream. An event this version does not know changes
    /// nothing.
    pub(crate) fn after(before: Option<&Status>, event: Value) -> Option<Status> {
        let before = before.cloned();
        match serde_json::from_value(event) {
            Ok(Event::Snapshot { local, remote }) => {
                Some(Status { local, remote: remote.unwrap_or_default() })
            }
            Ok(Event::LocalUpdated { local }) => {
                Some(Status { local, remote: before.map(|it| it.remote).unwrap_or_default() })
            }
            Ok(Event::RemoteUpdated { remote }) => {
                let local = before
                    .map_or_else(|| Local { is_repo: true, ..Local::default() }, |it| it.local);
                Some(Status { local, remote: remote.unwrap_or_default() })
            }
            Err(_) => before,
        }
    }

    pub fn open_pr(&self) -> Option<&PullRequest> {
        self.remote.pr.as_ref().filter(|pr| pr.state == "open")
    }

    pub(crate) fn provider(&self) -> Option<&str> {
        self.local.source_control_provider.as_ref().map(|it| it.kind.as_str())
    }

    /// Commits a pull request would contain.
    pub(crate) fn ahead_of_default(&self) -> u32 {
        self.remote.ahead_of_default_count.unwrap_or(self.remote.ahead_count)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn local_and_remote_news_keep_each_other() {
        let snapshot = json!({
            "_tag": "snapshot",
            "local": { "isRepo": true, "refName": "main", "hasPrimaryRemote": true,
                "sourceControlProvider": { "kind": "github", "name": "GitHub", "baseUrl": "x" } },
            "remote": { "hasUpstream": true, "aheadCount": 2, "behindCount": 0, "pr": null },
        });
        let first = Status::after(None, snapshot).unwrap();
        assert_eq!(first.provider(), Some("github"));
        let local = json!({ "_tag": "localUpdated",
            "local": { "isRepo": true, "refName": "topic", "hasWorkingTreeChanges": true } });
        let second = Status::after(Some(&first), local).unwrap();
        assert_eq!(
            (second.remote.ahead_count, second.local.ref_name.as_deref()),
            (2, Some("topic"))
        );

        let gone = json!({ "_tag": "remoteUpdated", "remote": null });
        let third = Status::after(Some(&second), gone).unwrap();
        assert!(!third.remote.has_upstream && third.local.has_working_tree_changes);

        let unknown = json!({ "_tag": "somethingNew" });
        assert_eq!(Status::after(Some(&third), unknown), Some(third));
    }

    #[test]
    fn a_remote_that_arrives_first_is_a_repository() {
        let event = json!({ "_tag": "remoteUpdated", "remote": { "aheadCount": 1 } });
        let status = Status::after(None, event).unwrap();
        assert!(status.local.is_repo && status.remote.ahead_count == 1);
    }
}
