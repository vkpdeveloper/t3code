//! What is known of a workspace's folders, and the rows that shows. Nothing here draws or loads.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::path;

pub type Path = Arc<str>;

/// A symlink to its own parent lists itself as an only child without end.
const MAX_CHAIN: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: Path,
    pub folder: bool,
    pub ignored: bool,
}

#[derive(Default)]
pub struct Listing {
    /// None until the first reply.
    pub entries: Option<Arc<[Entry]>>,
    /// The server left some out.
    pub truncated: bool,
    /// Worth reading again the next time it is on screen.
    pub stale: bool,
    pub loading: bool,
    pub error: Option<String>,
}

impl Listing {
    pub fn wants_loading(&self) -> bool {
        !self.loading && self.error.is_none() && (self.stale || self.entries.is_none())
    }
}

#[derive(Default)]
pub struct Tree {
    /// By folder path; `""` is the workspace.
    pub folders: HashMap<Path, Listing>,
    pub open: HashSet<Path>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder {
        open: bool,
        /// Nothing is known of it yet and it has been asked for.
        loading: bool,
    },
    /// Why the folder at this row's path could not be read.
    Failed(Arc<str>),
    /// A name being typed for something new in the folder at this row's path.
    Draft {
        folder: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Stays the same while a chain of only children grows, so the row is not replaced.
    pub key: Path,
    pub path: Path,
    /// Where the shown name starts in `path`: `a/b/c` for a chain of only children.
    pub name_at: usize,
    pub depth: usize,
    pub ignored: bool,
    pub kind: Kind,
}

impl Row {
    pub fn name(&self) -> &str {
        &self.path[self.name_at..]
    }

    pub fn is_folder(&self) -> bool {
        matches!(self.kind, Kind::Folder { .. })
    }

    pub fn is_open(&self) -> bool {
        matches!(self.kind, Kind::Folder { open: true, .. })
    }

    /// Whether it stands for something on disk, rather than a message or a field.
    pub fn is_entry(&self) -> bool {
        matches!(self.kind, Kind::File | Kind::Folder { .. })
    }

    /// The folder something dropped or created here belongs in.
    pub fn folder(&self) -> &str {
        if self.kind == Kind::File { path::parent(&self.path) } else { &self.path }
    }
}

/// Folders first, then names in the order people expect.
pub fn sort(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        b.folder
            .cmp(&a.folder)
            .then_with(|| path::compare_names(path::name(&a.path), path::name(&b.path)))
    });
}

impl Tree {
    /// A tree of search results, with the folders they are in, all open.
    pub fn of_results(results: Vec<Entry>) -> Self {
        let mut folders: HashMap<Path, HashMap<Path, Entry>> = HashMap::new();
        for entry in results {
            for above in path::ancestors(&entry.path) {
                let siblings = folders.entry(path::parent(above).into()).or_default();
                siblings.entry(above.into()).or_insert_with(|| Entry {
                    path: above.into(),
                    folder: true,
                    ignored: false,
                });
            }
            let siblings = folders.entry(path::parent(&entry.path).into()).or_default();
            siblings.insert(entry.path.clone(), entry);
        }
        folders.entry("".into()).or_default();
        let listing = |entries: HashMap<Path, Entry>| {
            let mut entries: Vec<Entry> = entries.into_values().collect();
            sort(&mut entries);
            Listing { entries: Some(entries.into()), ..Listing::default() }
        };
        let open = folders.keys().cloned().collect();
        let folders = folders.into_iter().map(|(path, found)| (path, listing(found))).collect();
        Self { folders, open }
    }

    pub fn entries(&self, folder: &str) -> &[Entry] {
        self.folders.get(folder).and_then(|listing| listing.entries.as_deref()).unwrap_or_default()
    }

    pub fn find(&self, path: &str) -> Option<&Entry> {
        self.entries(path::parent(path)).iter().find(|entry| &*entry.path == path)
    }

    /// The only thing in `folder`, when that is a folder which should open along with it.
    /// `ignored` says whether `folder` itself is: `node_modules` opens by hand, but what is in it
    /// then behaves as anywhere else.
    fn only_child(&self, folder: &str, ignored: bool) -> Option<&Entry> {
        match self.entries(folder) {
            [child] if child.folder && (ignored || !child.ignored) => Some(child),
            _ => None,
        }
    }

    /// The folder a chain of only children starting at `folder` ends in.
    pub fn chain_end(&self, folder: &Path, mut ignored: bool) -> Path {
        let mut end = folder;
        for _ in 0..MAX_CHAIN {
            let Some(child) = self.only_child(end, ignored) else { break };
            (end, ignored) = (&child.path, child.ignored);
        }
        end.clone()
    }

    /// Takes a new listing of `folder`. Returns false when it says nothing new.
    pub fn list(&mut self, folder: &Path, entries: Vec<Entry>, truncated: bool) -> bool {
        let listing = self.folders.entry(folder.clone()).or_default();
        let was_failed = listing.error.take().is_some();
        (listing.loading, listing.stale) = (false, false);
        let known = listing.entries.as_deref();
        if known == Some(&*entries) && listing.truncated == truncated {
            return was_failed;
        }
        let still: HashSet<&str> = entries.iter().filter(|e| e.folder).map(|e| &*e.path).collect();
        let gone: Vec<Path> = known
            .unwrap_or_default()
            .iter()
            .filter(|entry| entry.folder && !still.contains(&*entry.path))
            .map(|entry| entry.path.clone())
            .collect();
        listing.entries = Some(entries.into());
        listing.truncated = truncated;
        for folder in gone {
            self.forget(&folder);
        }
        true
    }

    /// Drops all that is known of a folder that is no longer there.
    pub fn forget(&mut self, folder: &str) {
        self.folders.retain(|path, _| !path::is_within(path, folder));
        self.open.retain(|path| !path::is_within(path, folder));
    }

    /// Opens every folder above `path`.
    pub fn open_above(&mut self, path: &str) {
        self.open.extend(path::ancestors(path).map(Path::from));
    }

    /// Every folder that has been listed by its parent, except ignored ones, whose contents run to
    /// thousands.
    pub fn all_folders(&self) -> impl Iterator<Item = &Path> {
        let entries = self.folders.values().filter_map(|listing| listing.entries.as_deref());
        entries.flatten().filter(|entry| entry.folder && !entry.ignored).map(|entry| &entry.path)
    }

    /// Everything in view, top to bottom. `draft` puts a name field first in a folder.
    pub fn rows(&self, draft: Option<(&str, bool)>) -> Vec<Row> {
        let mut rows = Vec::new();
        self.add_rows("", 0, false, draft, &mut rows);
        rows
    }

    fn add_rows(
        &self,
        folder: &str,
        depth: usize,
        ignored: bool,
        draft: Option<(&str, bool)>,
        rows: &mut Vec<Row>,
    ) {
        let note = |name: &str, kind| Row {
            key: format!("{name}:{folder}").into(),
            path: folder.into(),
            name_at: folder.len(),
            depth,
            ignored: false,
            kind,
        };
        if let Some((_, new_folder)) = draft.filter(|(at, _)| *at == folder) {
            rows.push(note("draft", Kind::Draft { folder: new_folder }));
        }
        let listing = self.folders.get(folder);
        // The workspace's own failure fills the panel instead.
        if let Some(error) = listing.and_then(|l| l.error.as_deref()).filter(|_| depth > 0) {
            rows.push(note("failed", Kind::Failed(error.into())));
        }
        for entry in self.entries(folder) {
            let name_at = if folder.is_empty() { 0 } else { folder.len() + 1 };
            if !entry.folder {
                rows.push(Row {
                    key: entry.path.clone(),
                    path: entry.path.clone(),
                    name_at,
                    depth,
                    ignored: ignored || entry.ignored,
                    kind: Kind::File,
                });
                continue;
            }
            let end = self.chain_end(&entry.path, entry.ignored);
            let open = self.open.contains(&end);
            let inside = self.folders.get(&end);
            let loading = open && inside.is_none_or(|l| l.entries.is_none() && l.error.is_none());
            let ignored = ignored || entry.ignored;
            rows.push(Row {
                key: entry.path.clone(),
                path: end.clone(),
                name_at,
                depth,
                ignored,
                kind: Kind::Folder { open, loading },
            });
            if open {
                self.add_rows(&end, depth + 1, ignored, draft, rows);
            }
        }
    }
}

/// The row showing `path`, which may be part of a chain.
pub fn position(rows: &[Row], path: &str) -> Option<usize> {
    let shows = |row: &Row| {
        row.is_entry()
            && (&*row.path == path
                || (row.key != row.path
                    && path::is_within(&row.path, path)
                    && path::is_within(path, &row.key)))
    };
    rows.iter().position(shows)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn entry(path: &str) -> Entry {
        let folder = path.ends_with('/');
        Entry { path: path.trim_end_matches('/').into(), folder, ignored: false }
    }

    /// Lists each folder's contents; a trailing `/` marks a folder.
    pub fn tree(folders: &[(&str, &[&str])]) -> Tree {
        let mut tree = Tree::default();
        for (folder, names) in folders {
            let entries = names.iter().map(|name| entry(&path::join(folder, name))).collect();
            tree.list(&Path::from(*folder), entries, false);
        }
        tree
    }

    pub fn names(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|row| format!("{}{}", "  ".repeat(row.depth), row.name())).collect()
    }

    #[test]
    fn chains_of_only_children_share_a_row() {
        let mut tree = tree(&[("", &["a/", "z.rs"]), ("a", &["b/"]), ("a/b", &["c/", "d.rs"])]);
        assert_eq!(names(&tree.rows(None)), ["a/b", "z.rs"]);
        tree.open.insert("a/b".into());
        let rows = tree.rows(None);
        assert_eq!(names(&rows), ["a/b", "  c", "  d.rs", "z.rs"]);
        assert_eq!((&*rows[0].key, &*rows[0].path), ("a", "a/b"));
        assert_eq!(position(&rows, "a"), Some(0));
        assert_eq!(position(&rows, "a/b/c"), Some(1));
    }

    #[test]
    fn a_folder_that_contains_itself_ends() {
        let mut tree = Tree::default();
        let mut folder = String::new();
        for _ in 0..40 {
            let inside = path::join(&folder, "loop");
            tree.list(&folder.as_str().into(), vec![entry(&format!("{inside}/"))], false);
            folder = inside;
        }
        assert_eq!(tree.rows(None).len(), 1);
        assert_eq!(tree.rows(None)[0].path.split('/').count(), MAX_CHAIN + 1);
    }

    #[test]
    fn a_folder_that_goes_takes_what_was_inside() {
        let mut tree = tree(&[("", &["src/", "src-old/"]), ("src", &["a.rs"]), ("src-old", &[])]);
        tree.open.extend(["src".into(), "src-old".into()]);
        assert!(!tree.list(&"src".into(), vec![entry("src/a.rs")], false));
        assert!(tree.list(&"".into(), vec![entry("src-old/")], false));
        assert!(!tree.folders.contains_key("src") && !tree.open.contains("src"));
        assert!(tree.folders.contains_key("src-old") && tree.open.contains("src-old"));
    }

    #[test]
    fn results_come_with_the_folders_they_are_in() {
        let found = Tree::of_results(vec![entry("src/ui/b.rs"), entry("src/a.rs"), entry("c.rs")]);
        assert_eq!(names(&found.rows(None)), ["src", "  ui", "    b.rs", "  a.rs", "c.rs"]);
    }

    #[test]
    fn a_new_name_goes_first_in_its_folder() {
        let mut tree = tree(&[("", &["src/", "a.rs"]), ("src", &["b.rs"])]);
        tree.open.insert("src".into());
        let rows = tree.rows(Some(("src", true)));
        assert_eq!(rows[1].kind, Kind::Draft { folder: true });
        assert_eq!((rows[1].depth, rows[2].name()), (1, "b.rs"));
    }
}
