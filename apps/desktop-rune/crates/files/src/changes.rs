//! Which files differ from the last commit, from the server's `subscribeVcsStatus`.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Git does not track it yet.
    Added,
    Edited,
}

#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    files: HashMap<Box<str>, Change>,
    folders: HashSet<Box<str>>,
}

impl Changes {
    /// Reads a status event. None when it says nothing about the working tree. The paths in it are
    /// relative to the repository, which `cwd` may be a folder of.
    pub fn from_event(event: &Value, cwd: &str) -> Option<Self> {
        let tree = event.get("local")?.get("workingTree")?;
        let root = tree.get("rootPath").and_then(Value::as_str).unwrap_or(cwd);
        let (root, cwd) = (root.replace('\\', "/"), cwd.replace('\\', "/"));
        let (root, cwd) = (root.trim_end_matches('/'), cwd.trim_end_matches('/'));
        let inside = cwd.strip_prefix(root).unwrap_or_default().trim_start_matches('/');
        let mut changes = Self::default();
        for file in tree.get("files").and_then(Value::as_array).into_iter().flatten() {
            let Some(full) = file.get("path").and_then(Value::as_str) else { continue };
            if !path::is_within(full, inside) {
                continue;
            }
            let shown = full[inside.len()..].trim_start_matches('/');
            // The server does not say which files are new, but counts lines in all the others.
            let has_lines = ["insertions", "deletions"]
                .iter()
                .any(|side| file.get(side).and_then(Value::as_u64).unwrap_or(0) > 0);
            let change = if has_lines { Change::Edited } else { Change::Added };
            changes.folders.extend(path::ancestors(shown).map(Box::from));
            changes.files.insert(shown.into(), change);
        }
        Some(changes)
    }

    pub fn file(&self, path: &str) -> Option<Change> {
        self.files.get(path).copied()
    }

    /// Whether anything inside `folder` changed.
    pub fn is_inside(&self, folder: &str) -> bool {
        self.folders.contains(folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event(root: &str) -> Value {
        json!({ "_tag": "localUpdated", "local": { "workingTree": { "rootPath": root, "files": [
            { "path": "web/src/longer.ts", "insertions": 4, "deletions": 0 },
            { "path": "web/old.ts", "insertions": 1, "deletions": 9 },
            { "path": "webby/other.ts", "insertions": 1, "deletions": 0 },
            { "path": "web/untracked.ts", "insertions": 0, "deletions": 0 },
        ] } } })
    }

    #[test]
    fn paths_are_relative_to_the_workspace() {
        let changes = Changes::from_event(&event("/code"), "/code/web").unwrap();
        assert_eq!(changes.file("src/longer.ts"), Some(Change::Edited));
        assert_eq!(changes.file("old.ts"), Some(Change::Edited));
        assert_eq!(changes.file("untracked.ts"), Some(Change::Added));
        assert_eq!(changes.files.len(), 3);
        assert!(changes.is_inside("src") && !changes.is_inside("old.ts"));
    }

    #[test]
    fn an_event_about_the_remote_leaves_things_be() {
        assert_eq!(Changes::from_event(&json!({ "_tag": "remoteUpdated" }), "/code"), None);
    }
}
