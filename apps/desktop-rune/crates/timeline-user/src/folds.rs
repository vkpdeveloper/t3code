//! Which long messages are open, kept while the thread scrolls away and back.

use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct Folds {
    open: HashSet<String>,
    heights: HashMap<String, f32>,
    revision: u64,
}

impl Folds {
    pub fn is_open(&self, key: &str) -> bool {
        self.open.contains(key)
    }

    pub fn toggle(&mut self, key: &str) {
        if !self.open.remove(key) {
            self.open.insert(key.to_owned());
        }
        self.revision += 1;
    }

    pub fn height(&self, key: &str) -> Option<f32> {
        self.heights.get(key).copied()
    }

    /// Returns whether the height is news.
    pub fn measured(&mut self, key: &str, height: f32) -> bool {
        let known = self.heights.insert(key.to_owned(), height);
        let changed = known.is_none_or(|known| (known - height).abs() > 0.5);
        self.revision += u64::from(changed);
        changed
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}
