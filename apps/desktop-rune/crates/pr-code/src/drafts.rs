//! What was written and not sent. Kept across restarts, one saved value per pull request.

use rune::TextEdit;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_core::App;
use t3_prefs::ui_state;

use crate::model::{Pending, Verdict};

#[derive(Default)]
pub struct Drafts {
    saved_as: String,
    pub pending: Vec<Pending>,
    pub summary: TextEdit,
    pub comment: TextEdit,
    pub verdict: Verdict,
    /// Saved comments this build cannot read, written back as they were.
    unread: Vec<Value>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    pending: Vec<Value>,
    summary: String,
    comment: String,
}

impl Drafts {
    pub fn load(app: &App, pull_request: &str) -> Self {
        let saved_as = format!("pr-code.drafts.{pull_request}");
        let saved: Saved = ui_state::get(app, &saved_as).unwrap_or_default();
        let (mut pending, mut unread) = (Vec::new(), Vec::new());
        for value in saved.pending {
            match Pending::deserialize(&value) {
                Ok(comment) => pending.push(comment),
                Err(_) => unread.push(value),
            }
        }
        let (summary, comment) = (TextEdit::new(saved.summary), TextEdit::new(saved.comment));
        Self { saved_as, pending, summary, comment, unread, ..Self::default() }
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty() && self.summary.text.trim().is_empty()
    }

    fn to_save(&self) -> Saved {
        let pending = self.pending.iter().filter_map(|c| serde_json::to_value(c).ok());
        Saved {
            pending: pending.chain(self.unread.iter().cloned()).collect(),
            summary: self.summary.text.to_owned(),
            comment: self.comment.text.to_owned(),
        }
    }

    /// The key and value to store, or no value once nothing is left.
    fn entry(&self) -> (String, Option<Saved>) {
        let saved = self.to_save();
        let nothing =
            saved.pending.is_empty() && saved.summary.is_empty() && saved.comment.is_empty();
        (self.saved_as.clone(), (!nothing).then_some(saved))
    }
}

pub fn save(app: &mut App, key: &crate::state::Key) {
    let Some(review) = crate::state::find(app, key) else { return };
    let (name, saved) = review.drafts.entry();
    if name.is_empty() {
        return;
    }
    match saved {
        Some(saved) => ui_state::set(app, &name, &saved),
        None => ui_state::remove(app, &name),
    }
}
