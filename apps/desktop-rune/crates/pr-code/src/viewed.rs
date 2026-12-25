//! Files marked as read. A press shows at once and is sent a moment later with its neighbours.

use std::collections::{HashMap, HashSet};

use crate::model::{FilesViewed, ViewedState};

#[derive(Default)]
pub struct Viewed {
    host: HashMap<String, ViewedState>,
    /// The host has more files than it reports marks for.
    pub truncated: bool,
    pub loaded: bool,
    pub error: Option<String>,
    pressed: HashMap<String, Press>,
    /// Counts presses, so an answer can tell whether it is still about the latest.
    clock: u64,
}

struct Press {
    viewed: bool,
    revision: Option<String>,
    at: u64,
    sent: bool,
    /// The host took it. The next full read decides from then on.
    saved: bool,
}

/// One write: what to send, and the press each path had then.
pub struct Batch {
    pub files: Vec<(String, bool, Option<String>)>,
    at: u64,
}

impl Viewed {
    pub fn state(&self, path: &str) -> ViewedState {
        match self.pressed.get(path) {
            Some(press) if press.viewed => ViewedState::Viewed,
            Some(_) => ViewedState::Unviewed,
            None => self.host.get(path).copied().unwrap_or_default(),
        }
    }

    pub fn is_viewed(&self, path: &str) -> bool {
        self.state(path) == ViewedState::Viewed
    }

    /// Across the whole change, loaded in the diff or not.
    pub fn count(&self) -> usize {
        let paths: HashSet<&String> = self.host.keys().chain(self.pressed.keys()).collect();
        paths.into_iter().filter(|path| self.is_viewed(path)).count()
    }

    pub fn press(&mut self, path: &str, viewed: bool, revision: Option<String>) {
        self.clock += 1;
        let press = Press { viewed, revision, at: self.clock, sent: false, saved: false };
        self.pressed.insert(path.to_owned(), press);
    }

    pub fn take_unsent(&mut self) -> Option<Batch> {
        let mut files: Vec<_> = self
            .pressed
            .iter_mut()
            .filter(|(_, press)| !press.sent)
            .map(|(path, press)| {
                press.sent = true;
                (path.clone(), press.viewed, press.revision.clone())
            })
            .collect();
        files.sort();
        (!files.is_empty()).then_some(Batch { files, at: self.clock })
    }

    /// Marks a write as taken, or puts its files back as they were. A file pressed again since
    /// keeps the later press.
    pub fn settle(&mut self, batch: &Batch, saved: bool) {
        for (path, ..) in &batch.files {
            let Some(press) = self.pressed.get_mut(path).filter(|press| press.at <= batch.at)
            else {
                continue;
            };
            if saved {
                press.saved = true;
            } else {
                self.pressed.remove(path);
            }
        }
    }

    /// The point in time a read starts. Presses saved before it are in its answer.
    pub fn read_started(&self) -> HashSet<String> {
        let saved = self.pressed.iter().filter(|(_, press)| press.saved);
        saved.map(|(path, _)| path.clone()).collect()
    }

    pub fn read_finished(&mut self, started: &HashSet<String>, answer: FilesViewed) {
        self.host = answer.files.into_iter().map(|file| (file.path, file.state)).collect();
        self.truncated = answer.truncated;
        self.loaded = true;
        self.error = None;
        let host = &self.host;
        self.pressed.retain(|path, press| {
            let state = host.get(path).copied().unwrap_or_default();
            let agrees = (state == ViewedState::Viewed) == press.viewed;
            !(press.saved && (agrees || started.contains(path)))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FileViewed;

    fn answer(files: &[(&str, ViewedState)]) -> FilesViewed {
        let file = |(path, state): &(&str, ViewedState)| FileViewed {
            path: (*path).to_owned(),
            state: *state,
        };
        FilesViewed { files: files.iter().map(file).collect(), truncated: false }
    }

    #[test]
    fn a_stale_read_does_not_undo_a_press() {
        let mut viewed = Viewed::default();
        let started = viewed.read_started();
        viewed.press("a", true, None);
        let batch = viewed.take_unsent().unwrap();
        viewed.settle(&batch, true);
        // This read began before the write, so it still has the old mark.
        viewed.read_finished(&started, answer(&[("a", ViewedState::Unviewed)]));
        assert!(viewed.is_viewed("a"));
        let started = viewed.read_started();
        viewed.read_finished(&started, answer(&[("a", ViewedState::Dismissed)]));
        assert_eq!(viewed.state("a"), ViewedState::Dismissed);
    }

    #[test]
    fn a_failed_write_keeps_what_was_pressed_since() {
        let mut viewed = Viewed::default();
        viewed.press("a", true, None);
        viewed.press("b", true, None);
        let batch = viewed.take_unsent().unwrap();
        viewed.press("b", false, None);
        viewed.press("c", true, None);
        viewed.settle(&batch, false);
        assert!(!viewed.is_viewed("a") && !viewed.is_viewed("b") && viewed.is_viewed("c"));
        let next: Vec<_> = viewed.take_unsent().unwrap().files.into_iter().map(|f| f.0).collect();
        assert_eq!(next, ["b", "c"]);
        assert_eq!(viewed.count(), 1);
    }
}
