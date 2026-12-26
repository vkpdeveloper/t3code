//! Prompts set aside for later, from any thread, kept on this device.

use std::collections::HashSet;
use std::path::PathBuf;

use rune::{LiveRegion, Tx};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use t3_core::{App, EnvironmentId, ThreadRef, intent, motion};
use t3_prefs::{now_ms, t, ui_state};
use t3_store::{Attachment, Id, Store, new_id};
use t3_ui::{Toast, toast};

use crate::edit::{self, attachment_records, context_for};
use crate::thumbs::{self, is_image};
use crate::{chips, stash_view};

pub const STASH_LIMIT: usize = 100;
const SAVED: &str = "queue.stash";
/// The server deletes an upload that was never sent after this long.
const UPLOADS_LAST_MS: i64 = 24 * 60 * 60 * 1000;

/// What the composer holds: the text with its links, and what they stand for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    pub prompt: String,
    pub attachments: Vec<Attachment>,
    pub context: Option<Value>,
}

/// How the stash and the queue reach the composer.
#[derive(Clone, Copy)]
pub struct Composer {
    /// The thread or new thread being written in.
    pub current: fn(&App) -> Option<ThreadRef>,
    /// What it holds, or why that cannot be stashed now (such as an upload still running),
    /// translated.
    pub draft: fn(&mut App, &mut Tx, &ThreadRef) -> Result<Draft, String>,
    pub clear: fn(&mut App, &mut Tx, &ThreadRef),
    /// Adds to the draft, after a blank line when there is one, and focuses its end.
    pub restore: fn(&mut App, &mut Tx, &ThreadRef, Draft),
    /// Shows a queued message in place of the draft, which waits aside.
    pub open_edit: fn(&mut App, &mut Tx, &ThreadRef, Draft),
    /// Brings the draft back.
    pub close_edit: fn(&mut App, &mut Tx, &ThreadRef, EndEdit),
    /// Ends the edit of a message that left the queue: it becomes the draft when that is empty.
    /// None when nothing had been changed, else whether it was kept.
    pub leave_edit: fn(&mut App, &mut Tx, &ThreadRef) -> Option<bool>,
    /// Whether the caret is before all text, where the key that opens the last queued message
    /// would not move it.
    pub at_start: fn(&App, &ThreadRef) -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndEdit {
    Saved,
    Cancelled,
}

pub fn connect_composer(app: &mut App, composer: Composer) {
    app.get_mut::<Stash>().composer = Some(composer);
}

pub fn composer(app: &App) -> Option<Composer> {
    app.get::<Stash>().composer
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: Id,
    pub created_at: i64,
    pub prompt: String,
    /// Where its files and mentioned threads are.
    environment: EnvironmentId,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    context: Option<Value>,
}

#[derive(Default)]
pub struct Stash {
    /// Newest first.
    pub entries: Vec<Entry>,
    pub open: Option<Open>,
    composer: Option<Composer>,
}

impl Stash {
    pub fn open_in(&self, thread: &ThreadRef) -> Option<&Open> {
        self.open.as_ref().filter(|open| &open.thread == thread)
    }
}

pub struct Open {
    thread: ThreadRef,
    pub highlighted: usize,
    /// What had the keyboard before.
    focused: Option<String>,
}

pub fn register(app: &mut App) {
    let entries: Vec<Entry> = ui_state::get(app, SAVED).unwrap_or_default();
    let kept: HashSet<_> =
        entries.iter().flat_map(|entry| &entry.attachments).map(copy_folder).collect();
    app.insert(Stash { entries, ..Stash::default() });
    std::thread::spawn(move || {
        let copies = std::fs::read_dir(copies_folder()).into_iter().flatten().flatten();
        for copy in copies.map(|copy| copy.path()).filter(|path| !kept.contains(path)) {
            _ = std::fs::remove_dir_all(copy);
        }
    });
}

/// Stashes the composer's draft. With an empty composer it brings back the only stashed prompt, or
/// opens the list.
pub fn stash_or_open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if tx.key_repeat() {
        return;
    }
    let Some(composer) = app.get::<Stash>().composer.filter(|_| !is_asked(app, thread)) else {
        return toggle_stash(app, tx, thread);
    };
    if !edit::can_stash(app, thread) {
        return;
    }
    let draft = match (composer.draft)(app, tx, thread) {
        Ok(draft) => draft,
        Err(reason) => return toast(app, tx, Toast::warning(reason)),
    };
    let stash = app.get::<Stash>();
    if draft.prompt.trim().is_empty() && draft.attachments.is_empty() {
        match &*stash.entries {
            [only] => restore(app, tx, thread, &only.id.clone()),
            _ => toggle_stash(app, tx, thread),
        }
        return;
    }
    if stash.entries.len() >= STASH_LIMIT {
        let text = "The stash holds {max} prompts. Restore or delete one to make room; the composer was left as-is.";
        let full = Toast::warning(t(app, "Stash is full", &[])).description(t!(
            app,
            text,
            max = STASH_LIMIT
        ));
        return toast(app, tx, full);
    }
    let entry = Entry {
        id: new_id(),
        created_at: now_ms(),
        prompt: draft.prompt,
        environment: thread.environment.clone(),
        attachments: draft.attachments,
        context: draft.context,
    };
    keep_images(app, &entry);
    let id = entry.id.clone();
    app.get_mut::<Stash>().entries.insert(0, entry);
    save(app);
    if !edit::stashed(app, tx, thread, id) {
        (composer.clear)(app, tx, thread);
    }
    settle(tx);
}

/// Opens or closes the list of stashed prompts.
pub fn toggle_stash(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if app.get::<Stash>().open_in(thread).is_some() {
        return close(app, tx, true);
    }
    let focused = tx.focused_path().map(str::to_owned);
    app.get_mut::<Stash>().open = Some(Open { thread: thread.clone(), highlighted: 0, focused });
    for entry in app.get::<Stash>().entries.clone() {
        show_images(app, &entry);
    }
    tx.focus_when_shown(stash_view::LIST, false);
    settle(tx);
}

pub fn close(app: &mut App, tx: &mut Tx, give_back_focus: bool) {
    let Some(open) = app.get_mut::<Stash>().open.take() else { return };
    if let Some(focused) = open.focused.filter(|_| give_back_focus) {
        tx.return_focus(focused, false);
    }
    settle(tx);
}

pub fn highlight(app: &mut App, tx: &mut Tx, index: usize) {
    if let Some(open) = &mut app.get_mut::<Stash>().open
        && open.highlighted != index
    {
        open.highlighted = index;
        tx.animated();
        tx.motion(motion::CONTROL);
    }
}

/// Moves the highlight by `step`, round the ends.
pub fn step(app: &mut App, tx: &mut Tx, step: isize) {
    let stash = app.get::<Stash>();
    let (Some(open), count @ 1..) = (&stash.open, stash.entries.len()) else { return };
    let next = (open.highlighted as isize + step).rem_euclid(count as isize) as usize;
    tx.scroll_into_view(stash_view::row_key(&stash.entries[next].id));
    let snippet = snippet(app, &stash.entries[next]);
    tx.announce(snippet, LiveRegion::Polite);
    highlight(app, tx, next);
}

pub fn delete(app: &mut App, tx: &mut Tx, id: &Id) {
    let Some(entry) = take(app, id) else { return };
    let copies: Vec<_> = entry.attachments.iter().map(copy_folder).collect();
    std::thread::spawn(move || {
        copies.into_iter().for_each(|copy| _ = std::fs::remove_dir_all(copy))
    });
    if app.get::<Stash>().entries.is_empty() {
        close(app, tx, true);
    }
    settle(tx);
}

pub fn restore(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &Id) {
    let Some(entry) = app.get::<Stash>().entries.iter().find(|entry| entry.id == *id) else {
        return;
    };
    let refusal = refusal(entry, &thread.environment);
    if is_asked(app, thread) {
        let reason = t(app, "Restore this prompt after the agent's question is answered.", &[]);
        return toast(app, tx, Toast::warning(reason));
    }
    if let Some((title, description)) = refusal {
        let refused = Toast::warning(t(app, title, &[])).description(t(app, description, &[]));
        return toast(app, tx, refused);
    }
    let Some(entry) = take(app, id) else { return };
    let (draft, lost) = usable(entry, now_ms());
    let (copies, lost): (Vec<_>, Vec<_>) = lost
        .into_iter()
        .map(|file| (is_image(&file).then(|| copy_path(&file)).filter(|path| path.is_file()), file))
        .partition(|(copy, _)| copy.is_some());

    close(app, tx, false);
    settle(tx);
    match app.get::<Stash>().composer {
        Some(composer) => (composer.restore)(app, tx, thread, draft),
        None => app.emit(tx, intent::InsertText { thread: thread.clone(), text: draft.prompt }),
    }
    let paths: Vec<PathBuf> = copies.into_iter().filter_map(|(copy, _)| copy).collect();
    if !paths.is_empty() {
        app.emit(tx, intent::AttachFiles { thread: thread.clone(), paths });
    }
    if !lost.is_empty() {
        let names: Vec<_> = lost.iter().map(|(_, file)| &*file.name).collect();
        let text = "{names}: stashed files are kept for 24 hours and this upload expired. Attach the file again.";
        let text = t!(app, text, names = names.join(", "));
        let title = t(app, "Some attachments were not restored", &[]);
        toast(app, tx, Toast::warning(title).description(text));
    }
}

/// Why this prompt cannot come back in `environment`.
fn refusal(entry: &Entry, environment: &EnvironmentId) -> Option<(&'static str, &'static str)> {
    if entry.environment == *environment {
        None
    } else if !entry.attachments.is_empty() || !t3_store::saved_secrets(&entry.prompt).is_empty() {
        Some((
            "Stashed files belong to another environment",
            "Restore this prompt in the environment that received its files.",
        ))
    } else if entry.prompt.contains("(t3-context://v1/thread/") {
        Some((
            "Stashed thread mentions belong to another environment",
            "Restore this prompt in an environment that can read those threads.",
        ))
    } else {
        None
    }
}

/// The draft with the files the server still has, and the files it has deleted since.
fn usable(entry: Entry, now: i64) -> (Draft, Vec<Attachment>) {
    let Entry { prompt, attachments, context, created_at, .. } = entry;
    if now - created_at < UPLOADS_LAST_MS {
        return (Draft { prompt, attachments, context }, Vec::new());
    }
    let gone = |file: &Attachment| attachment_records(context.as_ref(), &file.id);
    let records: Vec<String> = attachments.iter().flat_map(gone).collect();
    let prompt = chips::without_context(&prompt, &records);
    let context = context_for(context.as_ref(), &prompt);
    (Draft { prompt, attachments: Vec::new(), context }, attachments)
}

fn is_asked(app: &App, thread: &ThreadRef) -> bool {
    let detail = app.get::<Store>().detail(thread);
    detail.is_some_and(|detail| detail.pending_questions().into_iter().next().is_some())
}

pub fn take(app: &mut App, id: &Id) -> Option<Entry> {
    let stash = app.get_mut::<Stash>();
    let index = stash.entries.iter().position(|entry| entry.id == *id)?;
    let entry = stash.entries.remove(index);
    let last = stash.entries.len().saturating_sub(1);
    if let Some(open) = &mut stash.open {
        let moves_up = open.highlighted > index;
        open.highlighted = (open.highlighted - usize::from(moves_up)).min(last);
    }
    save(app);
    Some(entry)
}

fn save(app: &mut App) {
    let entries = app.get::<Stash>().entries.clone();
    ui_state::set(app, SAVED, &entries);
}

fn settle(tx: &mut Tx) {
    tx.animated();
    tx.motion(motion::LAYOUT);
}

fn copies_folder() -> PathBuf {
    t3_prefs::state_dir().join("prompt-stash")
}

fn copy_folder(file: &Attachment) -> PathBuf {
    copies_folder().join(plain_name(&file.id))
}

fn copy_path(file: &Attachment) -> PathBuf {
    copy_folder(file).join(plain_name(&file.name))
}

/// Ids and names come from a server, so they must not reach outside the folder.
fn plain_name(name: &str) -> String {
    let safe = name.replace(['/', '\\', ':', '\0'], "_");
    if safe.trim_matches('.').is_empty() { "file".into() } else { safe }
}

/// Copies an entry's pictures to this device, where they outlast the server's.
fn keep_images(app: &mut App, entry: &Entry) {
    for file in entry.attachments.iter().filter(|file| is_image(file)) {
        let (path, id) = (copy_path(file), file.id.clone());
        thumbs::fetch(app, &entry.environment, &file.id, move |app, bytes| {
            let Some(bytes) = bytes else { return };
            thumbs::show_image(app, id, &bytes);
            std::thread::spawn(move || {
                if let Some(folder) = path.parent() {
                    _ = std::fs::create_dir_all(folder);
                }
                _ = std::fs::write(path, bytes);
            });
        });
    }
}

fn show_images(app: &mut App, entry: &Entry) {
    for file in entry.attachments.iter().filter(|file| is_image(file)) {
        let copy = copy_path(file);
        if copy.is_file() {
            thumbs::show_file(app, file, copy);
        } else {
            thumbs::want(app, &entry.environment, std::slice::from_ref(file));
        }
    }
}

/// The start of a prompt on one line, or what it holds instead of text.
pub fn snippet(app: &App, entry: &Entry) -> String {
    const LONGEST: usize = 90;
    let words = chips::plain(&entry.prompt).split_whitespace().collect::<Vec<_>>().join(" ");
    if !words.is_empty() {
        return match words.char_indices().nth(LONGEST) {
            Some((end, _)) => format!("{}\u{2026}", words[..end].trim_end()),
            None => words,
        };
    }
    let count = entry.attachments.len();
    let images = entry.attachments.iter().filter(|file| is_image(file)).count();
    let label = match images {
        _ if count == 0 => "(empty)",
        0 => "{count, plural, one {({count} file)} other {({count} files)}}",
        images if images == count => {
            "{count, plural, one {({count} image)} other {({count} images)}}"
        }
        _ => "{count, plural, one {({count} attachment)} other {({count} attachments)}}",
    };
    t!(app, label, count = count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry() -> Entry {
        serde_json::from_value(json!({
            "id": "e", "createdAt": 0, "environment": "home",
            "prompt": "look ![a.png](t3-context://v1/image/c1) at [T](t3-context://v1/thread/c2)",
            "attachments": [{ "type": "image", "id": "f1", "name": "a.png", "mimeType": "image/png", "sizeBytes": 4 }],
            "context": { "version": 1, "records": [
                { "contextId": "c1", "kind": "image", "attachmentId": "f1" },
                { "contextId": "c2", "kind": "thread" },
            ] },
        }))
        .unwrap()
    }

    #[test]
    fn a_day_later_the_files_are_gone_and_the_rest_stays() {
        let (draft, lost) = usable(entry(), UPLOADS_LAST_MS - 1);
        assert_eq!((draft.attachments.len(), lost.len()), (1, 0));
        let (draft, lost) = usable(entry(), UPLOADS_LAST_MS);
        assert_eq!(draft.prompt, "look  at [T](t3-context://v1/thread/c2)");
        assert_eq!(draft.context.unwrap()["records"].as_array().unwrap().len(), 1);
        assert_eq!((draft.attachments.len(), lost.len()), (0, 1));
    }

    #[test]
    fn files_and_thread_mentions_stay_in_their_environment() {
        let mut entry = entry();
        assert!(refusal(&entry, &"home".into()).is_none());
        assert!(refusal(&entry, &"away".into()).unwrap().0.contains("files"));
        entry.attachments.clear();
        assert!(refusal(&entry, &"away".into()).unwrap().0.contains("thread mentions"));
        entry.prompt = t3_store::saved_secret_text(
            "API_KEY",
            "/secrets/files/0123456789abcdef0123456789abcdef",
        );
        assert!(refusal(&entry, &"home".into()).is_none());
        assert!(refusal(&entry, &"away".into()).is_some());
        entry.prompt = "plain".into();
        assert!(refusal(&entry, &"away".into()).is_none());
    }

    #[test]
    fn copies_stay_in_their_folder() {
        assert_eq!(plain_name("../../a.png"), ".._.._a.png");
        assert_eq!(plain_name(".."), "file");
    }
}
