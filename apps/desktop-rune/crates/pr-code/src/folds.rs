//! Which files are folded: what was pressed, else "fold all", else whether the file was read.

use std::collections::HashMap;

/// One set for code and one for tests, so folding all tests leaves the code alone.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folds {
    /// Set by "fold all" and "unfold all".
    all: Option<bool>,
    files: HashMap<String, bool>,
}

impl Folds {
    pub fn all(folded: bool) -> Self {
        Self { all: Some(folded), files: HashMap::new() }
    }

    /// `read` is whether the file is marked viewed and has not changed since.
    pub fn is_folded(&self, path: &str, read: bool) -> bool {
        self.files.get(path).copied().or(self.all).unwrap_or(read)
    }

    pub fn set(&mut self, path: &str, folded: bool) {
        self.files.insert(path.to_owned(), folded);
    }

    /// Marking a file folds it and unmarking opens it, over whatever was pressed before.
    pub fn follow_viewed(&mut self, path: &str, viewed: bool) {
        if self.all.is_some() {
            self.set(path, viewed);
        } else {
            self.files.remove(path);
        }
    }

    pub fn set_all(&mut self, folded: bool) {
        *self = Self::all(folded);
    }
}

#[cfg(test)]
mod tests {
    use super::Folds;

    #[test]
    fn a_press_beats_fold_all_and_viewed_beats_a_press() {
        let mut folds = Folds::default();
        assert!(folds.is_folded("a", true));
        folds.set("a", false);
        assert!(!folds.is_folded("a", true));
        folds.follow_viewed("a", true);
        assert!(folds.is_folded("a", true));

        folds.set_all(false);
        assert!(!folds.is_folded("a", true));
        folds.follow_viewed("a", true);
        assert!(folds.is_folded("a", true) && !folds.is_folded("b", true));
    }
}
