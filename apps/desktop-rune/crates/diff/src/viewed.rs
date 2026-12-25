//! Marks on files that were read, kept across restarts.

use t3_core::{App, ThreadRef};
use t3_prefs::ui_state;

use crate::model::Diffs;

fn key(thread: &ThreadRef) -> String {
    format!("diff.viewed.{}.{}", thread.environment, thread.thread)
}

pub fn restore(app: &mut App, thread: &ThreadRef) {
    let saved: Vec<String> = ui_state::get(app, &key(thread)).unwrap_or_default();
    let marks = saved.iter().filter_map(|mark| u64::from_str_radix(mark, 16).ok()).collect();
    app.get_mut::<Diffs>().panel_mut(thread).viewed = marks;
}

/// Marks a file as read, which also folds it away. The mark lapses when the file changes.
pub fn set(app: &mut App, thread: &ThreadRef, file: usize, viewed: bool) {
    let panel = app.get_mut::<Diffs>().panel_mut(thread);
    let Some(digest) = panel.entry(file).map(|entry| entry.digest) else { return };
    if viewed {
        panel.viewed.insert(digest);
    } else {
        panel.viewed.remove(&digest);
    }
    panel.set_folded(file, viewed);
    // Hex text, as a JSON number would lose the low bits elsewhere.
    let marks: Vec<String> = panel.viewed.iter().map(|mark| format!("{mark:x}")).collect();
    if marks.is_empty() {
        ui_state::remove(app, &key(thread));
    } else {
        ui_state::set(app, &key(thread), &marks);
    }
}
