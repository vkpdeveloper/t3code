//! Which long messages are open, kept while the thread scrolls away and back.

use std::collections::{HashMap, HashSet};

/// A message at least this tall is folded.
pub(crate) const TALL: f32 = 352.0;

#[derive(Default)]
pub(crate) struct Folds {
    open: HashSet<String>,
    touched: HashSet<String>,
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
        self.touched.insert(key.to_owned());
        self.revision += 1;
    }

    /// Whether it was opened before, so it still has something to close.
    pub fn was_opened(&self, key: &str) -> bool {
        self.touched.contains(key)
    }

    pub fn height(&self, key: &str) -> Option<f32> {
        self.heights.get(key).copied()
    }

    /// Keeps a message's height. `drawn_long` is how it was drawn, and the answer is whether that
    /// has to change: most messages scroll in as they were guessed, and must not redraw the page.
    pub fn measured(&mut self, key: &str, height: f32, drawn_long: bool) -> bool {
        self.heights.insert(key.to_owned(), height);
        let changed = (height >= TALL) != drawn_long;
        self.revision += u64::from(changed);
        changed
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }
}
