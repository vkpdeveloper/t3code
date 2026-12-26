//! Everything that changes what is written: typing, keys, pastes and what other features insert.

use std::ops::Range;

use rune::{Block, ClipboardContent, InputCause, Key, KeyEvent, Mark, MarkRange, Tx};
use serde_json::{Value, json};
use t3_composer_menus::{Accepted, Action, Kind, SideChat};
use t3_core::{App, EnvironmentId, ThreadRef, intent};
use t3_model_picker::StripUltrathink;
use t3_prefs::client::{self, SendShortcut};
use t3_prefs::keys;
use t3_prefs::server::capability;
use t3_store::{Store, new_id};

use crate::Composer;
use crate::draft::splice;
use crate::markdown::Doc;
use crate::send::{self, How};
use crate::typing::{self, Return};
use crate::{dictation, history, limits, saved, suggestion, tokens, view};

pub(crate) fn register(app: &mut App) {
    app.on::<Accepted>(accepted);
    app.on::<StripUltrathink>(|app, tx, StripUltrathink(thread)| {
        let prompt = crate::text(app, thread);
        let rest = t3_model_picker::without_ultrathink(&prompt).to_owned();
        if rest != prompt {
            crate::set_text(app, tx, thread, &rest);
        }
    });
}

/// Puts a prompt in place of `range`, as one step to undo.
pub(crate) fn replace(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    range: Range<usize>,
    prompt: &str,
) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    let doc = draft.read(prompt, &range);
    splice(&mut draft.edit, range, doc);
    changed(app, tx, thread);
    tx.animated();
}

pub(crate) fn add_context(app: &mut App, tx: &mut Tx, thread: &ThreadRef, label: &str, body: &str) {
    let id = format!("note_{}", new_id());
    let record = json!({
        "version": 1,
        "kind": "note",
        "contextId": id,
        "label": label,
        "payload": { "text": body },
    });
    let link = tokens::context_link(label, "note", &id);
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    draft.add_context(record);
    let (start, end) = draft.edit.range();
    let joined = start > 0 && !draft.edit.text[..start].ends_with(char::is_whitespace);
    let space = if joined { " " } else { "" };
    replace(app, tx, thread, start..end, &format!("{space}{link} "));
}

/// Runs after every change of the text, whoever made it.
pub(crate) fn changed(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let composer = app.get_mut::<Composer>();
    composer.held.remove(thread);
    composer.finding.remove(thread);
    let draft = composer.draft_mut(thread);
    draft.error = None;
    let text = draft.edit.text.to_string();
    let caret = draft.edit.range().1;
    saved::touch(app, thread);
    prepare_worktree(app, thread);
    t3_model_picker::note_prompt(app, thread, &text);
    // Only a list that is about to show needs to know the thread.
    if t3_composer_menus::active_kind(app, thread).is_some()
        || t3_composer_menus::detect(&text, caret).is_some()
    {
        let context = menu_context(app, thread);
        t3_composer_menus::set_context(app, thread, context);
    }
    t3_composer_menus::update(app, tx, thread, &text, caret, true);
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Worktree {
    environment: EnvironmentId,
    cwd: String,
    branch: String,
    from_origin: bool,
}

fn prepare_worktree(app: &mut App, thread: &ThreadRef) {
    let Some(draft) = t3_branch::draft(app, thread) else { return };
    let environment = &thread.environment;
    if draft.mode != t3_branch::Mode::Worktree
        || draft.worktree_path.is_some()
        || !capability(app, environment, "createWorktreeAhead")
        || !t3_prefs::server::settings(app, environment).fast_worktree_checkout
    {
        return;
    }
    let store = app.get::<Store>();
    let Some(branch) = draft.branch.as_ref().filter(|name| !name.is_empty()) else { return };
    let Some(project) = store.project(environment, &draft.project) else { return };
    if store.thread(thread).is_some() {
        return;
    }
    let target = Worktree {
        environment: environment.clone(),
        cwd: project.workspace_root.clone(),
        branch: branch.clone(),
        from_origin: draft.start_from_origin,
    };
    // The server holds this call until launch claims the matching commit, disconnect or expiry.
    // Only the next edit after it ends should prepare another checkout.
    if app.get::<Composer>().preparing.contains(&target)
        || !matches!(t3_branch::workspace(app, thread), Ok(t3_store::Workspace::Worktree { .. }))
    {
        return;
    }
    app.get_mut::<Composer>().preparing.insert(target.clone());
    let input = json!({
        "cwd": target.cwd, "refName": target.branch, "startFromOrigin": target.from_origin,
        "path": null, "ahead": true,
    });
    app.call(environment, "vcs.createWorktree", input, move |app, _, _| {
        app.get_mut::<Composer>().preparing.remove(&target);
    });
}

fn menu_context(app: &App, thread: &ThreadRef) -> t3_composer_menus::Context {
    let store = app.get::<Store>();
    let started = store.thread(thread).is_some_and(|it| it.latest_run_id.is_some());
    let place = t3_branch::draft(app, thread);
    let project = place.and_then(|draft| store.project(&thread.environment, &draft.project));
    let root = || Some(project?.workspace_root.clone());
    let provider = t3_model_picker::choice(app, thread).model.instance_id;
    let started = started && !t3_queue::is_editing(app, thread);
    t3_composer_menus::Context {
        cwd: place.and_then(|draft| draft.worktree_path.clone()).or_else(root),
        project: project.map(|project| project.id.to_string()),
        provider: (!provider.is_empty()).then(|| provider.to_string()),
        attached: t3_attachments::count(app, thread) > 0,
        fork: started && send::fork_point(app, thread).is_some(),
        clear: started && capability(app, &thread.environment, "freshContext"),
        compact: started,
        side_chat: match send::side_chat_blocked(app, thread) {
            None => SideChat::Available,
            Some(reason) if started => SideChat::Disabled(reason),
            Some(_) => SideChat::Unavailable,
        },
        ..Default::default()
    }
}

/// The editor changed its text by itself.
pub(crate) fn edited(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if matches!(tx.input_cause(), Some(InputCause::Typed | InputCause::ImeCommit)) {
        let mentioning = t3_composer_menus::active_kind(app, thread) == Some(Kind::Mention);
        let draft = app.get_mut::<Composer>().draft_mut(thread);
        // Turning the first word into a chip would remove the @ before the search can continue.
        if !mentioning || !draft.edit.text[..draft.edit.range().1].ends_with(char::is_whitespace) {
            let rich = draft.is_rich();
            typing::typed(&mut draft.edit, rich);
        }
    }
    changed(app, tx, thread);
}

pub(crate) fn caret_moved(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if t3_composer_menus::active_kind(app, thread).is_some() {
        let edit = &app.get_mut::<Composer>().draft_mut(thread).edit;
        let (text, caret) = (edit.text.to_string(), edit.range().1);
        t3_composer_menus::update(app, tx, thread, &text, caret, false);
    }
}

fn accepted(app: &mut App, tx: &mut Tx, Accepted { thread, edit }: &Accepted) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    if draft.edit.text.get(edit.range.clone()) != Some(&*edit.replaces) {
        return;
    }
    if let Some(t3_composer_menus::Pill::Context { record }) = &edit.pill {
        draft.add_context(record.clone());
    }
    let mut doc = draft.read(&edit.text, &edit.range);
    let source = edit.text.trim_end();
    if edit.pill.is_some() && doc.marks.is_empty() {
        let mut space = edit.text[source.len()..].to_owned();
        let label = match &edit.pill {
            Some(t3_composer_menus::Pill::Model { label, .. }) => label.clone(),
            Some(t3_composer_menus::Pill::Skill { name }) => name.clone(),
            Some(t3_composer_menus::Pill::Tool { name }) => (*name).to_owned(),
            _ => source.to_owned(),
        };
        let pill = MarkRange::new(0..label.len(), Mark::Pill(source.into()));
        space.insert_str(0, &label);
        doc = Doc { text: space, marks: vec![pill], blocks: vec![Block::Paragraph] };
    }
    splice(&mut draft.edit, edit.range.clone(), doc);
    changed(app, tx, thread);
    tx.animated();
    match edit.action {
        None => {}
        Some(Action::Model) => t3_model_picker::toggle(app, tx, thread),
        Some(Action::Fork) => send::fork(app, tx, thread),
        Some(Action::Clear) => app.get_mut::<Composer>().draft_mut(thread).fresh = true,
        Some(Action::UsageLimits) => limits::open(app, tx, thread),
        Some(Action::Wrapped) => {
            app.emit(tx, t3_core::intent::Navigate(t3_core::Route::Page("wrapped")))
        }
        // Not offered: `Context::secret` is never set.
        Some(Action::Secret) => {}
    }
}

/// Sees a key before the editor. True when it is dealt with.
pub(crate) fn key(app: &mut App, tx: &mut Tx, thread: &ThreadRef, event: &KeyEvent) -> bool {
    if app.get_mut::<Composer>().draft_mut(thread).edit.is_composing() {
        return false;
    }
    if t3_composer_menus::on_key(app, tx, thread, event) {
        return true;
    }
    let composer = app.get_mut::<Composer>();
    if event.key == Key::Escape
        && (composer.held.remove(thread).is_some() || composer.finding.remove(thread).is_some())
    {
        tx.animated();
        return true;
    }
    if event.key == Key::Escape && dictation::cancel(app, tx, thread) {
        return true;
    }
    if suggestion::key(app, tx, thread, event) {
        return true;
    }
    let mods = event.mods;
    let command = mods.cmd;
    if (command || mods.alt || event.key == Key::Escape) && keys::on_key(app, event, tx) {
        return true;
    }
    match &event.key {
        Key::Command('v') => {
            app.get_mut::<Composer>().paste_as_text = mods.shift.then(|| thread.clone());
            if mods.shift {
                tx.request_paste();
            }
            mods.shift
        }
        Key::Enter => enter(app, tx, thread, event),
        Key::Up | Key::Down if !(command || mods.alt || mods.shift || mods.ctrl) => {
            let back = event.key == Key::Up;
            let edge = tx
                .input_visual_line(&view::field_key(thread))
                .is_none_or(|(line, total)| if back { line == 0 } else { line + 1 >= total });
            edge && history::step(app, tx, thread, back)
        }
        _ => false,
    }
}

/// Whether Enter alone makes a new line.
pub(crate) fn needs_modifier(app: &App, thread: &ThreadRef) -> bool {
    match client::settings(app).send_shortcut {
        SendShortcut::Enter => false,
        SendShortcut::ModEnter => true,
        SendShortcut::ModEnterMultiline => {
            let draft = app.get::<Composer>().drafts.get(thread);
            draft.is_some_and(|draft| draft.edit.text.contains('\n'))
        }
    }
}

fn enter(app: &mut App, tx: &mut Tx, thread: &ThreadRef, event: &KeyEvent) -> bool {
    let mods = event.mods;
    let asks_to_send = mods.cmd || !(mods.shift || mods.alt || needs_modifier(app, thread));
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    let means = match typing::on_return(&draft.edit, draft.is_rich()) {
        _ if mods.cmd => Return::Send,
        Return::Send if !asks_to_send => Return::NewLine,
        Return::Fence if mods.shift || mods.alt => Return::NewLine,
        means => means,
    };
    match means {
        Return::Send => {
            if !tx.key_repeat() {
                send::send(app, tx, thread, How::Default);
            }
            return true;
        }
        Return::NewLine => typing::new_line(&mut draft.edit),
        Return::Fence => typing::finish_fence(&mut draft.edit),
    }
    changed(app, tx, thread);
    true
}

pub(crate) fn paste(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    content: &ClipboardContent,
) -> bool {
    let holds_keys = t3_requests::pasted::holds_keys(app, thread);
    let composer = app.get_mut::<Composer>();
    let as_text = composer.paste_as_text.take().as_ref() == Some(thread);
    let edit = &composer.draft_mut(thread).edit;
    let (start, end) = edit.range();
    let around = [&edit.text[..start], &edit.text[end..]];
    let text_chars = around.iter().map(|text| text.encode_utf16().count()).sum();
    let keys = &mut composer.draft_mut(thread).keys;
    if as_text || !holds_keys {
        keys.let_through(content.text());
    } else if let Some(rest) = keys.intercept(content.text()) {
        composer.held.remove(thread);
        composer.finding.remove(thread);
        if !rest.is_empty() || start != end {
            replace(app, tx, thread, start..end, &rest);
        }
        tx.animated();
        return true;
    }
    let how = t3_attachments::Paste { text_chars, as_text };
    if t3_attachments::paste(app, tx, thread, content, how) {
        return true;
    }
    if content.text().is_empty() {
        return false;
    }
    replace(app, tx, thread, start..end, content.text());
    true
}

/// The file a chip names, when it names one.
pub(crate) fn open_chip(app: &mut App, tx: &mut Tx, thread: &ThreadRef, source: &str) -> bool {
    let Some(path) = tokens::file_path(source) else { return false };
    let panel = intent::Panel::File { path, line: None };
    app.emit(tx, intent::OpenPanel { thread: thread.clone(), panel });
    true
}

/// Adds a prompt after what is there, with a blank line between, and records for its chips.
pub(crate) fn append(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    prompt: &str,
    context: Option<&Value>,
) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    for record in context.and_then(|it| it["records"].as_array()).into_iter().flatten() {
        draft.add_context(record.clone());
    }
    let whole = match draft.prompt() {
        written if written.trim().is_empty() => prompt.to_owned(),
        written => format!("{}\n\n{prompt}", written.trim_end()),
    };
    crate::set_text(app, tx, thread, &whole);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_paste_does_not_bypass_key_detection_in_another_chat() {
        let mut app = App::default();
        app.insert(Composer::default());
        t3_prefs::register_in(&mut app, &std::env::temp_dir().join(new_id().as_ref()));
        t3_model_picker::register(&mut app);
        t3_composer_menus::register(&mut app);
        let mut tx = Tx::default();
        let main = ThreadRef { environment: "local".into(), thread: "main".into() };
        let side = ThreadRef { thread: "side".into(), ..main.clone() };
        let mods = rune::Mods { ctrl: true, shift: true, ..Default::default() };
        let event = KeyEvent { key: Key::Command('v'), mods };
        assert!(key(&mut app, &mut tx, &main, &event));
        let content = ClipboardContent::new(format!("ghp_{}", "aB3dEF".repeat(6)));
        assert!(paste(&mut app, &mut tx, &side, &content));
        let draft = &app.get::<Composer>().drafts[&side];
        assert!(!draft.keys.is_empty());
        assert!(draft.edit.text.is_empty());
    }
}
