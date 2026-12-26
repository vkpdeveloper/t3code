//! When a draft is written, and what it may replace. No clock, network or widgets here, so every
//! order of edits and answers can be tested.

use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

/// Writes wait until typing has stopped for this long.
pub const DEBOUNCE: Duration = Duration::from_millis(500);

/// Names a file's text the way the server does: its length in UTF-16 units and its hash.
pub fn revision(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    let mut name = format!("{}:", text.encode_utf16().count());
    for byte in hash {
        use std::fmt::Write;
        let _ = write!(name, "{byte:02x}");
    }
    name
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    /// Refused: the file no longer holds a text this draft may replace.
    ChangedOnDisk,
    Failed,
    /// No answer came, so the write may have happened.
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Nothing,
    Wait(Duration),
    Write,
}

/// One file's unsaved draft. The text itself stays in the editor.
#[derive(Default)]
pub struct Saves {
    edit: u64,
    saved: u64,
    /// The edit being written, and its text.
    writing: Option<(u64, String)>,
    changed_at: Option<Instant>,
    /// Texts a write may replace. `None` once the person chose to replace whatever is there.
    replaces: Option<Vec<String>>,
    changed_on_disk: bool,
    /// Skip the wait: the editor was left, or the person pressed Save.
    flushing: bool,
    /// One more try if the write now under way fails, because nobody will type again.
    retry: bool,
    /// The newest edit failed to save. Only a new edit or a flush tries again.
    stalled: bool,
}

impl Saves {
    pub fn is_pending(&self) -> bool {
        self.edit != self.saved
    }

    pub fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    /// The file has another text on disk, and the person has not said which one to keep.
    pub fn changed_on_disk(&self) -> bool {
        self.changed_on_disk && self.is_pending()
    }

    pub fn is_overwriting(&self) -> bool {
        self.changed_on_disk() && self.replaces.is_none()
    }

    /// The person typed. `shown` names the text they started from, asked for on the first edit.
    pub fn edited(&mut self, now: Instant, shown: impl FnOnce() -> String) {
        if !self.is_pending() {
            self.replaces = Some(vec![shown()]);
            self.changed_on_disk = false;
        }
        self.edit += 1;
        self.changed_at = Some(now);
        self.flushing = false;
        self.retry = false;
        self.stalled = false;
    }

    pub fn flush(&mut self) {
        self.flushing = true;
        self.retry = self.is_writing();
        self.stalled = false;
    }

    /// Forgets the draft: the person takes the text on disk.
    pub fn discard(&mut self) {
        self.saved = self.edit;
        self.changed_on_disk = false;
        self.flushing = false;
    }

    /// The person's text wins, whatever the file holds by now. The question stays until the answer.
    pub fn overwrite(&mut self) {
        self.replaces = None;
        self.flush();
    }

    pub fn next(&self, now: Instant) -> Next {
        let blocked = self.changed_on_disk && self.replaces.is_some();
        if !self.is_pending() || self.is_writing() || blocked || self.stalled {
            return Next::Nothing;
        }
        let waited = self.changed_at.map_or(DEBOUNCE, |at| now.saturating_duration_since(at));
        if self.flushing || waited >= DEBOUNCE {
            return Next::Write;
        }
        Next::Wait(DEBOUNCE - waited)
    }

    /// Starts writing `contents`, the newest text. Answers what the write may replace.
    pub fn begin(&mut self, contents: String) -> Option<Vec<String>> {
        self.writing = Some((self.edit, contents));
        self.replaces.clone()
    }

    /// The write ended. `is_current` says whether the editor still holds the text it wrote.
    /// Answers the text now on disk.
    pub fn finish(
        &mut self,
        outcome: Outcome,
        is_current: impl FnOnce(&str) -> bool,
    ) -> Option<String> {
        let (edit, contents) = self.writing.take()?;
        // Dropped while it was on its way.
        if !self.is_pending() {
            return (outcome == Outcome::Saved).then_some(contents);
        }
        if outcome == Outcome::Saved {
            // An undo back to the text just saved leaves nothing to send.
            let latest = edit == self.edit || is_current(&contents);
            self.saved = if latest { self.edit } else { edit };
            self.replaces = Some(vec![revision(&contents)]);
            self.changed_on_disk = false;
            if latest {
                self.flushing = false;
                self.retry = false;
            }
            return Some(contents);
        }
        match (&mut self.replaces, outcome) {
            // The person's decision covers one save, so the question is open again.
            (None, _) => self.replaces = Some(Vec::new()),
            (Some(_), Outcome::ChangedOnDisk) => self.changed_on_disk = true,
            // It may have arrived, and must not look like somebody else's change.
            (Some(replaces), Outcome::Unknown) => replaces.push(revision(&contents)),
            (Some(_), _) => {}
        }
        if edit == self.edit {
            let again = std::mem::take(&mut self.retry);
            self.stalled = !again;
            self.flushing = again;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    fn edit(saves: &mut Saves, at: Instant) {
        saves.edited(at, || "base".into());
    }

    #[test]
    fn revisions_count_utf16_units() {
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert_eq!(revision("hello"), format!("5:{hello}"));
        assert!(revision("a😀").starts_with("3:"));
    }

    #[test]
    fn a_pause_in_typing_saves_and_later_edits_replace_what_was_saved() {
        let (start, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, start);
        edit(&mut saves, after(start, 300));
        assert_eq!(saves.next(after(start, 500)), Next::Wait(Duration::from_millis(300)));
        assert_eq!(saves.next(after(start, 800)), Next::Write);
        assert_eq!(saves.begin("one".into()), Some(vec!["base".into()]));
        assert_eq!(saves.next(after(start, 900)), Next::Nothing);

        edit(&mut saves, after(start, 900));
        assert_eq!(saves.finish(Outcome::Saved, |_| false).as_deref(), Some("one"));
        assert!(saves.is_pending());
        assert_eq!(saves.next(after(start, 1000)), Next::Wait(Duration::from_millis(400)));
        assert_eq!(saves.begin("two".into()), Some(vec![revision("one")]));
        saves.finish(Outcome::Saved, |_| false);
        assert!(!saves.is_pending());
    }

    #[test]
    fn flushing_during_a_write_sends_the_last_edit_without_waiting_again() {
        let (now, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, now);
        saves.begin("first".into());
        edit(&mut saves, now);
        saves.flush();
        assert_eq!(saves.next(now), Next::Nothing);
        saves.finish(Outcome::Saved, |_| false);
        assert_eq!(saves.next(now), Next::Write);
        assert_eq!(saves.begin("last".into()), Some(vec![revision("first")]));
        saves.finish(Outcome::Saved, |_| true);
        assert!(!saves.is_pending());
    }

    #[test]
    fn undoing_to_the_saved_text_sends_nothing_more() {
        let (start, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, start);
        saves.begin("one".into());
        edit(&mut saves, start);
        edit(&mut saves, start);
        saves.finish(Outcome::Saved, |saved| saved == "one");
        assert!(!saves.is_pending());
    }

    #[test]
    fn a_change_on_disk_waits_for_a_decision_that_covers_one_save() {
        let (start, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, start);
        saves.begin("mine".into());
        saves.finish(Outcome::ChangedOnDisk, |_| true);
        assert!(saves.changed_on_disk());
        edit(&mut saves, start);
        saves.flush();
        assert_eq!(saves.next(after(start, 9000)), Next::Nothing);

        saves.overwrite();
        assert_eq!(saves.next(start), Next::Write);
        assert_eq!(saves.begin("mine".into()), None);
        assert!(saves.is_overwriting());
        saves.finish(Outcome::Failed, |_| true);
        assert!(saves.changed_on_disk() && !saves.is_overwriting());
        assert_eq!(saves.next(after(start, 9000)), Next::Nothing);

        saves.overwrite();
        saves.begin("mine".into());
        saves.finish(Outcome::Saved, |_| true);
        assert!(!saves.is_pending() && !saves.changed_on_disk());
    }

    #[test]
    fn a_failed_save_keeps_the_draft_and_retries_once_when_leaving() {
        let (start, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, start);
        saves.begin("mine".into());
        saves.flush();
        saves.finish(Outcome::Failed, |_| true);
        assert_eq!(saves.next(start), Next::Write);
        saves.begin("mine".into());
        saves.finish(Outcome::Failed, |_| true);
        assert!(saves.is_pending());
        assert_eq!(saves.next(after(start, 9000)), Next::Nothing);
        saves.flush();
        assert_eq!(saves.next(start), Next::Write);
    }

    #[test]
    fn a_lost_answer_is_not_mistaken_for_a_foreign_change() {
        let (start, mut saves) = (Instant::now(), Saves::default());
        edit(&mut saves, start);
        saves.begin("mine".into());
        saves.finish(Outcome::Unknown, |_| true);
        saves.flush();
        assert_eq!(saves.begin("mine".into()), Some(vec!["base".into(), revision("mine")]));
    }
}
