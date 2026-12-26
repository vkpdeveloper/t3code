//! Sending: to a thread, to a new one, or to several at once.

use std::time::Duration;

use rune::Tx;
use serde_json::Value;
use t3_core::{App, Route, RpcError, ThreadRef, intent};
use t3_model_picker::Choice;
use t3_prefs::client::{self, FollowUpBehavior};
use t3_prefs::server::capability;
use t3_prefs::t;
use t3_settings_system::voice;
use t3_store::{
    Attachment, Id, ItemBody, NewMessage, NewThread, SendMode, Status, Store, Workspace, new_id,
};
use t3_ui::{Toast, after, toast};

use crate::draft::Draft;
use crate::{Composer, balance, dictation, home, input, limits, queued, stop};

pub(crate) const ATTACHMENTS_ONLY: &str = "[User attached one or more files without additional text. Respond using the conversation context and the attached files.]";
const LIMIT: usize = 120_000;
const TITLE_LENGTH: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum How {
    Default,
    /// Queues where a message would steer, and the other way round.
    Alternate,
    /// Starts the thread without leaving the page.
    Background,
    AndNew,
    AndNext,
}

/// What the main button does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Primary {
    Send,
    Steer,
    Queue,
    /// Saves the queued message being edited.
    Update,
    Resume,
    Stop,
}

pub(crate) fn primary(app: &App, thread: &ThreadRef) -> Primary {
    if t3_queue::is_editing(app, thread) {
        return Primary::Update;
    }
    let has_content = !crate::is_empty(app, thread)
        || t3_attachments::count(app, thread) > 0
        || dictation::is_busy(app, thread);
    match (has_content, stop::can_stop(app, thread)) {
        (false, true) => Primary::Stop,
        (true, true) => match mode(app, thread, false) {
            SendMode::Auto => Primary::Send,
            SendMode::Queue => Primary::Queue,
            _ => Primary::Steer,
        },
        (false, false) if can_resume(app, thread) => Primary::Resume,
        _ => Primary::Send,
    }
}

pub(crate) fn mode(app: &App, thread: &ThreadRef, alternate: bool) -> SendMode {
    if !app.get::<Store>().thread(thread).is_some_and(|row| row.is_working()) {
        return SendMode::Auto;
    }
    let detail = app.get::<Store>().detail(thread);
    let compacting = detail.is_some_and(|detail| {
        let latest = detail.items().rev().take(8);
        latest
            .filter(|item| matches!(item.body, ItemBody::Compaction(_)))
            .any(|item| item.status.is_active())
    });
    let queues = client::settings(app).follow_up_behavior == FollowUpBehavior::Queue;
    if compacting || queues != alternate { SendMode::Queue } else { SendMode::Steer }
}

pub(crate) fn is_offline(app: &App, thread: &ThreadRef) -> bool {
    !app.environments.contains_key(&thread.environment)
}

/// Why nothing can be sent, whatever is written.
pub(crate) fn blocked(app: &App, thread: &ThreadRef) -> Option<String> {
    let store = app.get::<Store>();
    if let Some(handoff) = store.thread(thread).and_then(|it| it.handoff.as_ref()) {
        let machine = [("machine", handoff.label.as_str().into())];
        match &*handoff.state {
            "departing" => return Some(t(app, "Moving to {machine}", &machine)),
            "departed" => return Some(t(app, "Continues on {machine}", &machine)),
            _ => {}
        }
    }
    if is_offline(app, thread) {
        return Some(t(app, "Environment disconnected", &[]));
    }
    crate::clones::blocks(app, thread)
        .or_else(|| crate::secrets::blocks(app, thread))
        .or_else(|| t3_model_picker::choice(app, thread).blocked)
}

/// The run that was cut off and can go on.
fn cut_off_run(app: &App, thread: &ThreadRef) -> Option<Id> {
    let store = app.get::<Store>();
    let run = store.detail(thread)?.latest_run()?;
    let limited =
        || store.thread(thread)?.last_error_class.as_deref().map(|it| it == "usage_limit");
    let cut_off = run.status == Status::Interrupted
        || run.status == Status::Failed && limited() == Some(true);
    cut_off.then(|| run.id.clone())
}

fn can_resume(app: &App, thread: &ThreadRef) -> bool {
    !t3_requests::waiting(app, thread)
        && (cut_off_run(app, thread).is_some() || t3_queue::is_held(app, thread))
}

pub(crate) fn resume(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let composer = app.get::<Composer>();
    // The second half of a double click on Stop is not a wish to go on.
    if composer.stops.contains_key(thread) || composer.resuming.contains(thread) {
        return;
    }
    let is_held = t3_queue::is_held(app, thread);
    let Some(run) = cut_off_run(app, thread) else {
        if is_held {
            app.emit(tx, t3_store::MessageSending(thread.clone()));
            t3_queue::resume(app, tx, thread);
        }
        return;
    };
    let choice = t3_model_picker::prepare_send(app, tx, thread);
    let message = NewMessage {
        mode: SendMode::Start,
        continues_run: Some(run),
        model_selection: Some(choice.model.clone()),
        ..NewMessage::default()
    };
    app.get_mut::<Composer>().resuming.insert(thread.clone());
    let place = thread.clone();
    t3_store::send_message(app, tx, thread, message, move |app, tx, result| {
        app.get_mut::<Composer>().resuming.remove(&place);
        match result {
            Ok(()) => {
                t3_model_picker::sent(app, &place, &choice);
                if t3_queue::is_held(app, &place) {
                    t3_queue::resume(app, tx, &place);
                }
            }
            Err(error) => {
                let title = t(app, "Could not resume thread.", &[]);
                toast(app, tx, Toast::error(title).description(error.to_string()));
            }
        }
    });
    tx.animated();
}

/// Sends what is written, or says why it cannot. The composer is empty at once; a failure brings
/// everything back.
pub(crate) fn send(app: &mut App, tx: &mut Tx, thread: &ThreadRef, how: How) {
    if crate::read_only(app, thread) {
        return;
    }
    let prompt = crate::text(app, thread).trim().to_owned();
    let files = t3_attachments::count(app, thread);
    let editing = t3_queue::is_editing(app, thread);
    let composer = app.get::<Composer>();
    let waits = composer.held.contains_key(thread) || composer.finding.contains_key(thread);
    if waits || t3_requests::waiting(app, thread) {
        return;
    }
    if dictation::is_busy(app, thread) {
        let to = thread.clone();
        let send = move |app: &mut App, tx: &mut Tx| send(app, tx, &to, how);
        voice::submit_after(app, tx, &dictation::owner(thread), send);
        return;
    }
    if prompt.is_empty() && files == 0 {
        if !editing && can_resume(app, thread) && !stop::can_stop(app, thread) {
            resume(app, tx, thread);
        }
        return;
    }
    if !editing && files == 0 && run_command(app, tx, thread, &prompt) {
        return;
    }
    if is_offline(app, thread) {
        let title = t(app, "Not connected: message not sent", &[]);
        let help = t(app, "Reconnecting to the environment. Try again once it is connected.", &[]);
        return toast(app, tx, Toast::error(title).description(help).key("composer-offline"));
    }
    if let Some(reason) = blocked(app, thread) {
        return fail(app, tx, thread, reason);
    }
    let over = prompt.encode_utf16().count().saturating_sub(LIMIT);
    if over > 0 {
        let words = if over == 1 {
            "Prompt is {n} character over the {limit}-character limit. Shorten or split it before sending."
        } else {
            "Prompt is {n} characters over the {limit}-character limit. Shorten or split it before sending."
        };
        let reason = t(app, words, &[("n", over.to_string().into()), ("limit", "120,000".into())]);
        return fail(app, tx, thread, reason);
    }
    if editing {
        return queued::save(app, tx, thread, how);
    }
    if balance::before_send(app, tx, thread, how) {
        return;
    }
    send_from_here(app, tx, thread, how);
}

/// Sends a message that has been looked at, from the machine its thread is on.
pub(crate) fn send_from_here(app: &mut App, tx: &mut Tx, thread: &ThreadRef, how: How) {
    let launches = launches(app, thread);
    // Until the server has the thread, a second message would start it a second time.
    if launches && app.get::<Store>().sending(thread).next().is_some() {
        let title = t(app, "Still sending your previous message.", &[]);
        let help = t(app, "Send again once it goes through or fails.", &[]);
        return toast(app, tx, Toast::info(title).description(help).key("composer-sending"));
    }
    let place = if launches { Some(launch_place(app, thread)) } else { None };
    let place = match place.transpose() {
        Ok(place) => place,
        Err(reason) => return fail(app, tx, thread, reason),
    };
    let attachments = match t3_attachments::take(app, tx, thread) {
        Ok(attachments) => attachments,
        Err(reason) => return not_ready(app, tx, thread, how, reason),
    };
    let sent = Sent::take(app, tx, thread, attachments);
    match place {
        Some(place) => launch(app, tx, thread, sent, place, how),
        None => dispatch(app, tx, thread, sent, how),
    }
}

pub(crate) fn launches(app: &App, thread: &ThreadRef) -> bool {
    t3_branch::launches(app, thread) || app.get::<Store>().thread(thread).is_none()
}

fn fail(app: &mut App, tx: &mut Tx, thread: &ThreadRef, reason: String) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    draft.error = Some(reason);
    draft.background_refusal = false;
    tx.animated();
}

/// Waits while the files still upload, else says what is wrong with them.
pub(crate) fn not_ready(app: &mut App, tx: &mut Tx, thread: &ThreadRef, how: How, reason: String) {
    if t3_attachments::block_reason(app, thread).is_some() {
        hold(app, tx, thread, how);
    } else {
        fail(app, tx, thread, reason);
    }
}

/// Waits for the uploads. Escape or any edit calls it off.
fn hold(app: &mut App, tx: &mut Tx, thread: &ThreadRef, how: How) {
    app.get_mut::<Composer>().held.insert(thread.clone(), how);
    tx.animated();
    wait(app, thread.clone());
}

fn wait(app: &App, thread: ThreadRef) {
    after(app, Duration::from_millis(150), move |app, tx| {
        let Some(how) = app.get::<Composer>().held.get(&thread).copied() else { return };
        if t3_attachments::block_reason(app, &thread).is_some() {
            tx.live_only();
            return wait(app, thread);
        }
        app.get_mut::<Composer>().held.remove(&thread);
        send(app, tx, &thread, how);
        tx.animated();
    });
}

/// What was in the composer, to send and to bring back.
#[derive(Clone)]
struct Sent {
    prompt: String,
    keys: t3_requests::pasted::Keys,
    context: Option<Value>,
    attachments: Vec<Attachment>,
    fresh: bool,
}

impl Sent {
    fn take(app: &mut App, tx: &mut Tx, thread: &ThreadRef, attachments: Vec<Attachment>) -> Self {
        let composer = app.get_mut::<Composer>();
        let mut empty = Draft::new("", Vec::new(), composer.rich);
        let draft = composer.draft_mut(thread);
        // The field's focus lives in its text. Without this the cursor leaves after every message.
        empty.edit.focused = draft.edit.focused;
        let draft = std::mem::replace(draft, empty);
        input::changed(app, tx, thread);
        t3_composer_menus::reset(app, thread);
        tx.animated();
        let (prompt, context) = (draft.prompt().trim().to_owned(), draft.context());
        Self { prompt, context, attachments, fresh: draft.fresh, keys: draft.keys }
    }

    fn message(&self) -> NewMessage {
        let text = if self.prompt.is_empty() { ATTACHMENTS_ONLY } else { &self.prompt };
        NewMessage {
            attachments: self.attachments.clone(),
            context: self.context.clone(),
            title_seed: Some(self.title()),
            ..NewMessage::text(text)
        }
    }

    fn title(&self) -> String {
        let shown = plain(&self.prompt);
        if shown.is_empty() {
            let file = self.attachments.first().map(|file| file.name.to_string());
            return file.unwrap_or_else(|| "New thread".into());
        }
        truncated(&shown)
    }

    /// Puts it back before anything written since.
    fn give_back(self, app: &mut App, tx: &mut Tx, thread: &ThreadRef, reason: String) {
        let since = crate::text(app, thread);
        let draft = app.get_mut::<Composer>().draft_mut(thread);
        draft.keys.restore_plain(self.keys);
        for record in self.context.iter().filter_map(|it| it["records"].as_array()).flatten() {
            draft.add_context(record.clone());
        }
        let whole = if since.trim().is_empty() {
            self.prompt
        } else {
            format!("{}\n\n{since}", self.prompt)
        };
        crate::set_text(app, tx, thread, whole.trim_start());
        if !self.attachments.is_empty() {
            t3_attachments::put_back(app, tx, thread, self.attachments);
        }
        app.get_mut::<Composer>().draft_mut(thread).fresh |= self.fresh;
        fail(app, tx, thread, reason);
    }
}

/// The prompt as the editor shows it, on one line.
fn plain(prompt: &str) -> String {
    let doc = crate::markdown::parse(prompt, true);
    doc.text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncated(text: &str) -> String {
    match text.char_indices().nth(TITLE_LENGTH) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text.to_owned(),
    }
}

fn words(error: &RpcError) -> String {
    error.to_string()
}

fn dispatch(app: &mut App, tx: &mut Tx, thread: &ThreadRef, sent: Sent, how: How) {
    let choice = t3_model_picker::prepare_send(app, tx, thread);
    let message = NewMessage {
        mode: mode(app, thread, how == How::Alternate),
        model_selection: Some(choice.model.clone()),
        fresh_context: sent.fresh,
        ..sent.message()
    };
    let place = thread.clone();
    t3_store::send_message(app, tx, thread, message, move |app, tx, result| match result {
        Ok(()) => t3_model_picker::sent(app, &place, &choice),
        Err(error) => {
            sent.give_back(app, tx, &place, words(&error));
            app.get_mut::<Composer>().draft_mut(&place).background_refusal =
                t3_store::is_background_work_refusal(&error);
        }
    });
    if t3_core::ChatPane::Side.thread(app) == Some(thread) {
        return;
    }
    match how {
        How::AndNew => _ = app.run_command("chat.new", tx),
        How::AndNext => _ = app.run_command("thread.next", tx),
        _ => {}
    }
}

struct Place {
    project: Id,
    group: Option<t3_store::ThreadGroup>,
    workspace: Workspace,
    choice: Choice,
}

fn launch_place(app: &App, thread: &ThreadRef) -> Result<Place, String> {
    let store = app.get::<Store>();
    let drafted = t3_branch::draft(app, thread).map(|draft| draft.project.clone());
    let project = drafted.or_else(|| store.thread(thread).map(|it| it.project_id.clone()));
    let Some(project) = project else {
        return Err(t(app, "Choose a project above to start a thread", &[]));
    };
    let choice = t3_model_picker::choice(app, thread);
    let workspace = t3_branch::workspace(app, thread)?;
    let workspace = match workspace {
        // Several agents in one folder would undo each other's work.
        Workspace::Root { branch } if choice.several.len() > 1 => match branch {
            Some(base_ref) => Workspace::Worktree {
                base_ref: Some(base_ref),
                branch: None,
                start_from_origin: None,
                repositories: None,
            },
            None => {
                let words = "Select a base branch before sending in New worktree mode.";
                return Err(t(app, words, &[]));
            }
        },
        workspace => workspace,
    };
    let group = app
        .get::<Composer>()
        .homes
        .iter()
        .find(|home| home.thread_ref() == *thread)
        .and_then(|home| home.group.clone());
    Ok(Place { project, group, workspace, choice })
}

fn launch(app: &mut App, tx: &mut Tx, thread: &ThreadRef, sent: Sent, place: Place, how: How) {
    if place.choice.several.len() > 1 {
        return launch_several(app, tx, thread, sent, place);
    }
    let Place { project, group, workspace, choice } = place;
    let new = NewThread {
        project: project.clone(),
        group: group.clone(),
        title: sent.title(),
        generate_title: true,
        model_selection: choice.model.clone(),
        runtime_mode: choice.runtime_mode,
        interaction_mode: choice.interaction_mode,
        workspace,
        message: Some(sent.message()),
        id: Some(thread.thread.clone()),
        reuse_existing: app.get::<Store>().thread(thread).is_some(),
    };
    let is_new = !new.reuse_existing;
    let from = thread.clone();
    t3_store::launch_thread(
        app,
        tx,
        &thread.environment,
        new,
        move |app, tx, result| match result {
            Ok(()) => t3_model_picker::sent(app, &from, &choice),
            Err(error) if is_new => {
                let to = home::reopen(app, tx, &from, &project, group);
                sent.give_back(app, tx, &to, words(&error));
                if app.route == Route::Thread(from) {
                    app.emit(tx, intent::Navigate(Route::Home));
                }
            }
            Err(error) => sent.give_back(app, tx, &from, words(&error)),
        },
    );
    if is_new {
        home::finish(app, tx, thread);
    }
    if t3_core::ChatPane::Side.thread(app) == Some(thread) {
        return;
    }
    match how {
        How::Background | How::AndNew if app.route == Route::Home => {
            let title = t(app, "Started in background", &[]);
            let to = thread.clone();
            let open = move |app: &mut App, tx: &mut Tx| {
                app.emit(tx, intent::Navigate(Route::Thread(to.clone())));
            };
            let label = t(app, "Open", &[]);
            toast(app, tx, Toast::success(title).action(label, open));
        }
        _ => app.emit(tx, intent::Navigate(Route::Thread(thread.clone()))),
    }
}

/// One thread per model, each in a worktree of its own, without leaving the page.
fn launch_several(app: &mut App, tx: &mut Tx, thread: &ThreadRef, sent: Sent, place: Place) {
    let Place { project, group, workspace, choice } = place;
    let count = choice.several.len();
    for model in &choice.several {
        let new = NewThread {
            project: project.clone(),
            group: group.clone(),
            title: sent.title(),
            generate_title: true,
            model_selection: model.clone(),
            runtime_mode: choice.runtime_mode,
            interaction_mode: choice.interaction_mode,
            workspace: workspace.clone(),
            message: Some(sent.message()),
            id: Some(new_id()),
            ..NewThread::default()
        };
        let (from, sent) = (thread.clone(), sent.clone());
        t3_store::launch_thread(app, tx, &thread.environment, new, move |app, tx, result| {
            let Err(error) = result else { return };
            // The first failure brings the prompt back; the others would only repeat it.
            if crate::text(app, &from).trim() == sent.prompt {
                fail(app, tx, &from, words(&error));
            } else {
                sent.give_back(app, tx, &from, words(&error));
            }
        });
    }
    let started = [("count", count.to_string().into())];
    let title = t(app, "Started {count} threads in background", &started);
    toast(app, tx, Toast::success(title));
}

/// `/clear`, `/fork`, `/usage` and `/side`, which are not messages. True when it was one.
fn run_command(app: &mut App, tx: &mut Tx, thread: &ThreadRef, prompt: &str) -> bool {
    if prompt.eq_ignore_ascii_case("/wrapped")
        && t3_prefs::server::any_capability(app, "wrappedHistory")
    {
        crate::set_text(app, tx, thread, "");
        app.emit(tx, intent::Navigate(Route::Page("wrapped")));
        return true;
    }
    if prompt.eq_ignore_ascii_case("/usage-limits") && limits::meter(app, thread).is_some() {
        crate::set_text(app, tx, thread, "");
        limits::open(app, tx, thread);
        return true;
    }
    if app.get::<Store>().thread(thread).is_none() {
        return false;
    }
    let (name, rest) = prompt.split_once(char::is_whitespace).unwrap_or((prompt, ""));
    let rest = rest.trim();
    let name = name.to_ascii_lowercase();
    match (&*name, rest) {
        ("/clear", "") if capability(app, &thread.environment, "freshContext") => {
            crate::set_text(app, tx, thread, "");
            app.get_mut::<Composer>().draft_mut(thread).fresh = true;
        }
        ("/fork", "") => {
            crate::set_text(app, tx, thread, "");
            fork(app, tx, thread);
        }
        ("/usage", "") => {
            crate::set_text(app, tx, thread, "");
            app.emit(tx, intent::Navigate(Route::Page("usage")));
        }
        ("/side" | "/btw", rest) => match side_chat_blocked(app, thread) {
            None => side_chat(app, tx, thread, rest),
            Some(reason) => {
                let title = t(app, "Side chat not started", &[]);
                toast(app, tx, Toast::error(title).description(reason));
            }
        },
        _ => return false,
    }
    true
}

/// The last finished run, which is where a fork starts.
pub(crate) fn fork_point(app: &App, thread: &ThreadRef) -> Option<Id> {
    if t3_core::ChatPane::Side.thread(app) == Some(thread)
        && app.get::<Store>().thread(thread).is_some_and(|it| !it.lineage.side_chat)
    {
        return None;
    }
    let run = app.get::<Store>().detail(thread)?.latest_run()?;
    (run.status == Status::Completed).then(|| run.id.clone())
}

pub(crate) fn fork(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(run) = fork_point(app, thread) else {
        let title = t(app, "Cannot fork from the last response.", &[]);
        return toast(app, tx, Toast::error(title));
    };
    let target = std::rc::Rc::new(std::cell::OnceCell::new());
    let made = target.clone();
    let fork =
        t3_store::fork(
            app,
            tx,
            thread,
            Some(&run),
            false,
            None,
            move |app, tx, result| match result {
                Ok(()) => {
                    if let Some(fork) = made.get() {
                        app.emit(tx, intent::Navigate(Route::Thread(ThreadRef::clone(fork))));
                    }
                }
                Err(error) => {
                    let title = t(app, "Could not fork thread", &[]);
                    toast(app, tx, Toast::error(title).description(words(&error)));
                }
            },
        );
    _ = target.set(fork);
}

pub(crate) fn side_chat_blocked(app: &App, thread: &ThreadRef) -> Option<String> {
    let it = app.get::<Store>().thread(thread);
    let reason = match it {
        None => "Side chats start after the first message.",
        Some(it) if it.latest_run_id.is_none() => "Side chats start after the first message.",
        Some(it) if it.lineage.side_chat => "Side chats cannot start side chats.",
        Some(it) if it.is_provider_subagent() => "Subagent threads cannot start side chats.",
        _ if !capability(app, &thread.environment, "sideChats") => {
            "Update this environment's T3 Code server to use side chats."
        }
        _ => return None,
    };
    Some(t(app, reason, &[]))
}

fn side_chat(app: &mut App, tx: &mut Tx, thread: &ThreadRef, prompt: &str) {
    let written = Sent::take(app, tx, thread, Vec::new());
    let choice = t3_model_picker::choice(app, thread);
    let first = (!prompt.is_empty()).then(|| NewMessage {
        model_selection: Some(choice.model),
        title_seed: Some(truncated(&plain(prompt))),
        context: written.context.clone(),
        ..NewMessage::text(prompt)
    });
    let parent = thread.clone();
    let target = std::rc::Rc::new(std::cell::OnceCell::new());
    let made = target.clone();
    let title = Some("Side chat");
    let side = t3_store::fork(app, tx, thread, None, true, title, move |app, tx, result| {
        let Some(side) = made.get().cloned() else { return };
        if let Err(error) = result {
            return written.give_back(app, tx, &parent, words(&error));
        }
        if let Some(first) = first {
            let parent = parent.clone();
            t3_store::send_message(app, tx, &side, first, move |app, tx, result| {
                if let Err(error) = result {
                    written.give_back(app, tx, &parent, words(&error));
                }
            });
        }
        let panel = intent::Panel::Subagent(side);
        app.emit(tx, intent::OpenPanel { thread: parent, panel });
    });
    _ = target.set(side);
}

#[cfg(test)]
mod tests {
    use super::{App, Composer, Tx, home, launch_place, plain, truncated};

    #[test]
    fn a_failed_group_launch_keeps_the_groups_draft_separate() {
        let app = &mut App::default();
        let tx = &mut Tx::default();
        let folder = std::env::temp_dir().join(&*t3_store::new_id());
        t3_prefs::register_in(app, &folder);
        t3_store::register(app);
        t3_branch::register(app);
        t3_model_picker::register(app);
        app.insert(Composer::default());
        let (environment, project) = ("local".into(), "one".into());
        let group = t3_store::ThreadGroup { id: "g".into(), name: "Release".into(), icon: None };
        let plain = home::start(app, tx, &environment, &project, None, false);
        let draft = home::start(app, tx, &environment, &project, Some(&group), false);
        assert_ne!(draft, plain);
        app.get_mut::<Composer>().homes = home::load(app);
        let place = launch_place(app, &draft).unwrap();
        assert_eq!(place.group.as_ref(), Some(&group));
        home::finish(app, tx, &draft);
        assert_eq!(crate::current(app), Some(plain.clone()));
        let restored = home::reopen(app, tx, &draft, &project, place.group);
        assert_eq!(restored, draft);
        assert_eq!(home::start(app, tx, &environment, &project, Some(&group), false), draft);
        assert_eq!(home::start(app, tx, &environment, &project, None, false), plain);
        assert!(launch_place(app, &plain).unwrap().group.is_none());
        t3_prefs::flush(app);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn a_title_reads_as_the_composer_showed_it() {
        assert_eq!(plain("# Fix  it\n- see [a.rs](src/a.rs) **now**"), "Fix it see a.rs now");
        assert_eq!(truncated(&"é".repeat(51)), format!("{}...", "é".repeat(50)));
        assert_eq!(truncated("short"), "short");
    }
}
