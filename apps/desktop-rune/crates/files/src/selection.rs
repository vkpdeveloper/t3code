//! Which rows are selected, by path, so it survives rows coming and going.

use std::collections::HashSet;

use crate::path;
use crate::tree::{Path, Row, position};

#[derive(Default)]
pub struct Selection {
    paths: HashSet<Path>,
    /// Where the arrow keys move from.
    cursor: Option<Path>,
    /// Where Shift extends from.
    anchor: Option<Path>,
}

impl Selection {
    pub fn contains(&self, path: &str) -> bool {
        self.paths.contains(path)
    }

    pub fn len(&self) -> usize {
        self.paths.len()
    }

    pub fn cursor(&self) -> Option<&Path> {
        self.cursor.as_ref()
    }

    pub fn only(&mut self, path: Path) {
        self.paths.clear();
        self.paths.insert(path.clone());
        self.anchor = Some(path.clone());
        self.cursor = Some(path);
    }

    pub fn toggle(&mut self, path: Path) {
        if !self.paths.remove(&path) {
            self.paths.insert(path.clone());
        }
        self.anchor = Some(path.clone());
        self.cursor = Some(path);
    }

    /// Selects everything from the anchor to `path`.
    pub fn extend(&mut self, rows: &[Row], path: Path) {
        let find = |path: &str| position(rows, path);
        let to = find(&path);
        let from = self.anchor.as_deref().and_then(find).or(to);
        let (Some(from), Some(to)) = (from, to) else { return };
        let range = &rows[from.min(to)..=from.max(to)];
        self.paths = entries(range).collect();
        self.anchor = Some(rows[from].path.clone());
        self.cursor = Some(path);
    }

    pub fn all(&mut self, rows: &[Row]) {
        self.paths = entries(rows).collect();
        self.cursor = self.cursor.take().or_else(|| entries(rows).next());
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The selected rows in order, leaving out what is inside another selected folder, so an
    /// action never reaches a file twice.
    pub fn roots<'a>(&self, rows: &'a [Row]) -> Vec<&'a Row> {
        let mut roots: Vec<&Row> = Vec::new();
        for row in rows.iter().filter(|row| row.is_entry() && self.paths.contains(&row.path)) {
            if !roots.last().is_some_and(|last| path::is_within(&row.path, &last.path)) {
                roots.push(row);
            }
        }
        roots
    }

    /// Follows the rows after they changed. What went out of sight is let go, so an action cannot
    /// reach something that does not show, and the cursor falls back to the folder it was in.
    pub fn follow(&mut self, rows: &[Row]) {
        if self.cursor.is_none() && self.paths.is_empty() {
            return;
        }
        let here: HashSet<&str> = entry_rows(rows).map(|row| &*row.path).collect();
        let settle = |path: &Path| {
            if here.contains(&**path) {
                return Some(path.clone());
            }
            position(rows, path).map(|at| rows[at].path.clone())
        };
        self.paths = self.paths.iter().filter_map(settle).collect();
        self.anchor = self.anchor.as_ref().and_then(settle);
        self.cursor = self.cursor.take().and_then(|cursor| {
            settle(&cursor).or_else(|| {
                let above: Vec<&str> = path::ancestors(&cursor).collect();
                above.into_iter().rev().find_map(|folder| settle(&folder.into()))
            })
        });
    }
}

fn entry_rows(rows: &[Row]) -> impl Iterator<Item = &Row> {
    rows.iter().filter(|row| row.is_entry())
}

fn entries(rows: &[Row]) -> impl Iterator<Item = Path> {
    entry_rows(rows).map(|row| row.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::tests::tree;

    fn selected(selection: &Selection, rows: &[Row]) -> Vec<String> {
        rows.iter().filter(|r| selection.contains(&r.path)).map(|r| r.path.to_string()).collect()
    }

    #[test]
    fn shift_extends_from_where_it_began() {
        let rows = tree(&[("", &["a", "b", "c", "d"])]).rows(None);
        let mut selection = Selection::default();
        selection.only("b".into());
        selection.extend(&rows, "d".into());
        assert_eq!(selected(&selection, &rows), ["b", "c", "d"]);
        selection.extend(&rows, "a".into());
        assert_eq!(selected(&selection, &rows), ["a", "b"]);
    }

    #[test]
    fn closing_a_folder_lets_go_of_what_is_inside() {
        let mut tree = tree(&[("", &["src/", "z"]), ("src", &["a", "b"])]);
        tree.open.insert("src".into());
        let mut selection = Selection::default();
        selection.all(&tree.rows(None));
        selection.toggle("src/b".into());
        selection.toggle("src/b".into());
        assert_eq!(selection.roots(&tree.rows(None)).len(), 2);
        tree.open.clear();
        let rows = tree.rows(None);
        selection.follow(&rows);
        assert_eq!(selected(&selection, &rows), ["src", "z"]);
        assert_eq!(selection.len(), 2);
        assert_eq!(selection.cursor().map(|path| &**path), Some("src"));
    }

    #[test]
    fn a_selected_folder_stays_so_when_its_row_grows_into_a_chain() {
        let mut selection = Selection::default();
        selection.only("a".into());
        let rows = tree(&[("", &["a/"]), ("a", &["b/"]), ("a/b", &["c", "d"])]).rows(None);
        selection.follow(&rows);
        assert_eq!(selected(&selection, &rows), ["a/b"]);
    }
}
