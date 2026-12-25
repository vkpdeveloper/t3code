//! What an edit recorded. Providers send a whole patch, bare hunks, a new file's contents, the
//! text before and after, or, when the edit failed, the error.

use rune_kit::diff::FileDiff;
use t3_diff::InlineDiff;
use t3_store::{FileChange, Item, Status};

const CUT: &str = "\n… output truncated for transport";

pub struct Edit {
    pub diff: InlineDiff,
    /// Words in place of a diff.
    pub words: Option<String>,
}

pub fn of(item: &Item, body: &FileChange) -> Edit {
    let whole = |text: &str| text.strip_suffix(CUT).unwrap_or(text).to_owned();
    let patch = body.diff_str.as_deref().map(whole).filter(|patch| !patch.trim().is_empty());
    let none = || InlineDiff::new(Vec::new());
    let Some(patch) = patch else {
        if body.old_str.is_none() && body.new_str.is_none() {
            return Edit { diff: none(), words: None };
        }
        let side = |text: &Option<String>| text.as_deref().map(whole).unwrap_or_default();
        let diff = InlineDiff::between(path(body), &side(&body.old_str), &side(&body.new_str));
        return Edit { diff, words: None };
    };
    let files = if item.status == Status::Failed { Vec::new() } else { files(body, &patch) };
    let words = files.is_empty().then_some(patch);
    Edit { diff: InlineDiff::new(files), words }
}

fn path(body: &FileChange) -> &str {
    body.changes.first().map_or(&body.file_name, |change| &change.path)
}

fn files(body: &FileChange, patch: &str) -> Vec<FileDiff> {
    let is_whole = ["diff --git ", "--- ", "Index: "].iter().any(|start| patch.starts_with(start));
    if is_whole {
        let files: Vec<_> = rune_kit::diff::parse(patch);
        if files.iter().any(|file| !file.hunks.is_empty()) {
            return files;
        }
    }
    let path = path(body);
    match body.changes.first().map(|change| &*change.operation) {
        Some("add") => return vec![FileDiff::from_texts(path, "", patch)],
        Some("delete") => return vec![FileDiff::from_texts(path, patch, "")],
        _ => {}
    }
    let hunks = patch.trim_start();
    if !hunks.starts_with("@@ ") {
        return Vec::new();
    }
    rune_kit::diff::parse(&format!("--- a/{path}\n+++ b/{path}\n{hunks}"))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use t3_store::ItemBody;

    use super::*;

    fn edit(status: &str, operation: &str, patch: &str) -> (usize, usize, Option<String>) {
        let changes: Value = match operation {
            "" => json!([]),
            operation => json!([{ "operation": operation, "path": "a.ts" }]),
        };
        let item = Item::from_wire(json!({
            "id": "1", "threadId": "t", "type": "file_change", "status": status, "ordinal": 0,
            "updatedAt": "2026-12-25T09:41:05.215Z", "fileName": "a.ts",
            "changes": changes, "diffStr": patch,
        }));
        let item = item.expect("an item");
        let ItemBody::FileChange(body) = &item.body else { panic!("not an edit") };
        let edit = of(&item, body);
        (edit.diff.additions(), edit.diff.deletions(), edit.words)
    }

    #[test]
    fn every_way_of_recording_an_edit_reads_as_a_diff() {
        let hunk = "@@ -1,2 +1,2 @@\n-old\n+new\n same\n";
        assert_eq!(edit("completed", "update", hunk), (1, 1, None));
        let whole = format!("--- a/a.ts\n+++ b/a.ts\n{hunk}{}", &CUT[..]);
        assert_eq!(edit("completed", "", &whole), (1, 1, None));
        assert_eq!(edit("completed", "add", "--- one\ntwo\n"), (2, 0, None));
        assert_eq!(edit("completed", "delete", "one\ntwo\n"), (0, 2, None));
        assert_eq!(edit("completed", "", "Updated a.ts"), (0, 0, Some("Updated a.ts".into())));
        assert_eq!(edit("failed", "update", hunk).2.as_deref(), Some(hunk));
    }
}
