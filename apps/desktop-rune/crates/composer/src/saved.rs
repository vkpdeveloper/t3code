//! Keeps drafts between launches.

use std::time::Duration;

use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_core::{App, ThreadRef};
use t3_prefs::{client, ui_state};

use crate::Composer;
use crate::draft::Draft;

const PREFIX: &str = "composer.draft.";
const SAVE_DELAY: Duration = Duration::from_millis(400);

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    prompt: String,
    #[serde(default)]
    contexts: Vec<Value>,
}

fn key(thread: &ThreadRef) -> String {
    format!("{PREFIX}{}/{}", thread.environment, thread.thread)
}

pub(crate) fn load(app: &App) -> Vec<(ThreadRef, Draft)> {
    let rich = client::settings(app).composer_rich_text_enabled;
    let read = |key: &str| {
        // Thread ids have no slash; an environment's might.
        let (environment, thread) = key.strip_prefix(PREFIX)?.rsplit_once('/')?;
        let thread = ThreadRef { environment: environment.into(), thread: thread.into() };
        let saved: Saved = ui_state::get(app, key)?;
        Some((thread, Draft::new(&saved.prompt, saved.contexts, rich)))
    };
    ui_state::keys(app, PREFIX).filter_map(read).collect()
}

/// Notes that a draft changed. It is written once typing pauses, so a key press costs nothing.
pub(crate) fn touch(app: &mut App, thread: &ThreadRef) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    if std::mem::replace(&mut draft.unsaved, true) {
        return;
    }
    let thread = thread.clone();
    t3_ui::after(app, SAVE_DELAY, move |app, tx: &mut Tx| {
        save(app, &thread);
        tx.live_only();
    });
}

pub(crate) fn save(app: &mut App, thread: &ThreadRef) {
    let composer = app.get_mut::<Composer>();
    let Some(draft) = composer.drafts.get_mut(thread) else { return };
    // A queued message being edited is not the thread's draft, which was saved before.
    if !std::mem::take(&mut draft.unsaved) || composer.aside.contains_key(thread) {
        return;
    }
    let prompt = draft.keys.for_disk(draft.prompt());
    if prompt.trim().is_empty() {
        ui_state::remove(app, &key(thread));
        return;
    }
    let saved = Saved { prompt, contexts: draft.contexts.clone() };
    ui_state::set(app, &key(thread), &saved);
}

pub(crate) fn forget(app: &mut App, thread: &ThreadRef) {
    ui_state::remove(app, &key(thread));
}

pub(crate) fn save_all(app: &mut App) {
    let unsaved = app.get::<Composer>().drafts.iter().filter(|(_, draft)| draft.unsaved);
    let threads: Vec<ThreadRef> = unsaved.map(|(thread, _)| thread.clone()).collect();
    for thread in threads {
        save(app, &thread);
    }
}
