//! Answering a thread from its notification. What waits for an answer is read first: nothing can
//! be approved that the notification does not show in full.

use std::time::Duration;

use rune::Tx;
use rune_notify::{Click, Notification};
use serde_json::{Map, Value};
use t3_core::intent::{InsertText, Navigate};
use t3_core::{App, Route, RpcError, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{
    Answers, ApprovalOption, ApprovalRequest, Decision, Id, ItemBody, NewMessage, RequestKind,
    Store, ThreadDetail, Timestamp, UserInputRequest, answer_questions, close_thread, open_thread,
    respond, send_message,
};
use t3_ui::{Toast, toast};

use super::{Notices, present};
use crate::window::Window;

/// How long the notification waits to learn what the thread asks.
const PATIENCE: Duration = Duration::from_secs(3);
/// About what a banner shows without being opened.
const MOST: usize = 140;

const APPROVE: &str = "approve";
const DECLINE: &str = "decline";
const REPLY: &str = "reply";

/// What a notification lets the user answer.
#[derive(Debug, PartialEq)]
pub(super) enum Ask {
    Nothing,
    /// A turn is over, so a reply is the next message.
    Message,
    Approval {
        request: Id,
        kind: &'static str,
        what: String,
    },
    Question {
        request: Id,
        question: Id,
        what: String,
    },
}

impl Ask {
    /// What the notification says: whose request it is, then all of the request.
    pub fn body(&self, app: &App, thread: String) -> String {
        match self {
            Self::Approval { kind, what, .. } => format!("{thread}\n{}: {what}", t(app, kind, &[])),
            Self::Question { what, .. } => format!("{thread}\n{what}"),
            Self::Nothing | Self::Message => thread,
        }
    }

    pub fn add_to(&self, app: &App, note: Notification) -> Notification {
        let reply =
            |note: Notification| note.reply(REPLY, t(app, "Reply", &[]), t(app, "Send", &[]));
        match self {
            Self::Nothing => note,
            Self::Message => reply(note),
            Self::Approval { request, .. } => {
                let verb = |word| t_in(app, "verb, response to an approval request", word, &[]);
                note.info("request", &**request)
                    .action(APPROVE, verb("Approve"))
                    .action(DECLINE, verb("Decline"))
            }
            Self::Question { request, question, .. } => {
                reply(note.info("request", &**request).info("question", &**question))
            }
        }
    }
}

/// A notification that waits for what its thread asks.
pub(super) struct Waiting {
    pub thread: ThreadRef,
    pub request: Id,
    pub title: String,
    pub body: String,
    pub visited: Option<Timestamp>,
    pub ticket: u64,
}

/// Posts once the thread told what it asks, or after a moment without buttons.
pub(super) fn post_when_known(app: &mut App, mut waiting: Waiting) {
    let thread = waiting.thread.clone();
    open_thread(app, &thread);
    let notices = app.get_mut::<Notices>();
    notices.tickets += 1;
    waiting.ticket = notices.tickets;
    let ticket = waiting.ticket;
    notices.waiting.push(waiting);
    known(app, &thread);
    let Some(handle) = app.handle.clone() else { return };
    let _ = rune::task::spawn_after("notification-ask", PATIENCE, move || {
        handle.update_if(move |app: &mut App, _| {
            finish(app, |waiting| (waiting.ticket == ticket).then_some(Ask::Nothing));
            false
        });
    });
}

/// More of a thread arrived.
pub(super) fn known(app: &mut App, thread: &ThreadRef) {
    if app.get::<Notices>().waiting.is_empty() {
        return;
    }
    let Some(detail) = app.get::<Store>().detail(thread) else { return };
    let asks = app.get::<Notices>().waiting.iter().filter(|waiting| waiting.thread == *thread);
    let asks = asks.filter_map(|waiting| Some((waiting.ticket, ask(detail, &waiting.request)?)));
    for (ticket, ask) in asks.collect::<Vec<_>>() {
        let mut ask = Some(ask);
        finish(app, |waiting| ask.take_if(|_| waiting.ticket == ticket));
    }
}

fn finish(app: &mut App, mut ask: impl FnMut(&Waiting) -> Option<Ask>) {
    let all = &mut app.get_mut::<Notices>().waiting;
    let found = all.iter().enumerate().find_map(|(at, waiting)| Some((at, ask(waiting)?)));
    let Some((at, ask)) = found else { return };
    let waiting = all.remove(at);
    close_thread(app, &waiting.thread);
    let open = is_open(app, &waiting.thread, &waiting.request);
    if open && !app.get::<Window>().focused {
        present::post(app, &waiting.thread, &waiting.title, waiting.body, waiting.visited, &ask);
    }
}

/// Whether nobody answered a request yet, here or elsewhere.
fn is_open(app: &App, thread: &ThreadRef, request: &str) -> bool {
    let row = app.get::<Store>().thread(thread);
    let open = row.and_then(|row| row.pending_runtime_request.as_ref());
    open.is_some_and(|open| &*open.id == request)
}

/// What a request asks. None while the thread does not have it yet.
fn ask(detail: &ThreadDetail, request: &str) -> Option<Ask> {
    if !detail.is_loaded() {
        return None;
    }
    let approvals = detail.pending_requests();
    if let Some(found) = approvals.iter().find(|pending| &*pending.id == request) {
        let live = &*found.request.response_capability.kind == "live";
        let ItemBody::ApprovalRequest(body) = &found.item.body else { return Some(Ask::Nothing) };
        let asked = approval(body).filter(|_| live);
        return Some(asked.map_or(Ask::Nothing, |(kind, what)| Ask::Approval {
            request: request.into(),
            kind,
            what,
        }));
    }
    let questions = detail.pending_questions();
    let found = questions.iter().find(|pending| &*pending.id == request)?;
    let ItemBody::UserInputRequest(body) = &found.item.body else { return Some(Ask::Nothing) };
    let asked = question(body);
    Some(asked.map_or(Ask::Nothing, |(question, what)| Ask::Question {
        request: request.into(),
        question,
        what,
    }))
}

/// What kind of approval it is and all it is about, where a banner can show that: short, with no
/// character that does not show, and with nothing the thread would warn of.
fn approval(request: &ApprovalRequest) -> Option<(&'static str, String)> {
    let kind = match request.request_kind {
        RequestKind::Command => "Command approval",
        RequestKind::FileRead => "File read approval",
        RequestKind::FileChange => "File change approval",
        _ => return None,
    };
    let offers = |wanted: &str| {
        request.options.as_ref().is_none_or(|options| {
            let plain =
                |option: &ApprovalOption| &*option.decision == wanted && option.warning.is_none();
            options.iter().any(plain)
        })
    };
    let warned = request.full_access_override.is_some() || request.push_hooks.is_some();
    if warned || request.app_name.is_some() || !offers("accept") || !offers("decline") {
        return None;
    }
    let prompt = request.prompt.as_deref().filter(|prompt| !prompt.trim().is_empty())?;
    let reason = request.reason.as_deref().filter(|reason| !reason.trim().is_empty());
    let shows = |line: &str| !line.contains('\n') && crate::links::shows_as_written(line);
    if !shows(prompt) || !reason.is_none_or(shows) {
        return None;
    }
    let what = reason.map_or_else(|| prompt.to_owned(), |reason| format!("{prompt}\n{reason}"));
    (what.chars().count() <= MOST).then_some((kind, what))
}

/// The one question that words can answer.
fn question(request: &UserInputRequest) -> Option<(Id, String)> {
    let [question] = request.questions.as_slice() else { return None };
    let free = !question.multi_select && question.allow_custom_answer != Some(false);
    let choices: Vec<_> = question.options.iter().map(|option| option.label.as_str()).collect();
    let what = match choices.as_slice() {
        [] => question.question.clone(),
        choices => format!("{}\n{}", question.question, choices.join(" / ")),
    };
    free.then(|| (question.id.clone(), what))
}

/// What the user chose in a notification.
pub(super) enum Answer {
    Decide(Id, Decision),
    Question { request: Id, question: Id, words: String },
    Message(String),
}

impl Answer {
    /// None for a click on the notification itself, and for a reply without words.
    pub fn of(click: &Click) -> Option<Self> {
        let request = || click.get("request").map(Id::from);
        match click.action()? {
            APPROVE => Some(Self::Decide(request()?, Decision::Accept)),
            DECLINE => Some(Self::Decide(request()?, Decision::Decline)),
            REPLY => {
                let words = click.input(REPLY)?.trim();
                let words = (!words.is_empty()).then(|| words.to_owned())?;
                Some(match (request(), click.get("question")) {
                    (Some(request), Some(question)) => {
                        Self::Question { request, question: question.into(), words }
                    }
                    _ => Self::Message(words),
                })
            }
            _ => None,
        }
    }

    pub fn send(self, app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
        match self {
            Self::Decide(request, decision) => {
                if !is_open(app, thread, &request) {
                    return;
                }
                let done = report(thread, "Failed to submit approval decision.", None);
                respond(app, tx, thread, &request, decision, None, done);
            }
            Self::Question { request, question, words } => {
                let done = report(thread, "Failed to submit user input.", Some(words.clone()));
                let answers = Map::from_iter([(question.to_string(), Value::String(words))]);
                let answers = Answers { answers, ..Answers::default() };
                answer_questions(app, tx, thread, &request, answers, done);
            }
            Self::Message(words) => {
                let done = report(thread, "Failed to send message.", Some(words.clone()));
                send_message(app, tx, thread, NewMessage::text(words), done);
            }
        }
    }
}

/// Opens the thread when an answer did not arrive, with the words back in its message box.
fn report(
    thread: &ThreadRef,
    title: &'static str,
    words: Option<String>,
) -> impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static {
    let thread = thread.clone();
    move |app, tx, result| {
        if result.is_ok() {
            return;
        }
        crate::raise(app);
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
        if let Some(text) = words {
            app.emit(tx, InsertText { thread, text });
        }
        let title = t(app, title, &[]);
        toast(app, tx, Toast::error(title));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asks(prompt: &str) -> ApprovalRequest {
        let request_kind = RequestKind::Command;
        ApprovalRequest { request_kind, prompt: Some(prompt.into()), ..Default::default() }
    }

    #[test]
    fn only_what_shows_in_full_can_be_approved_from_a_banner() {
        let shown = |request: &ApprovalRequest| approval(request).map(|(_, what)| what);
        assert_eq!(shown(&asks("bun run build")).as_deref(), Some("bun run build"));
        assert_eq!(shown(&asks(&"x".repeat(MOST + 1))), None);
        assert_eq!(shown(&asks("ls\nrm -rf ~")), None);
        assert_eq!(shown(&asks("ls \u{202E}~ fr- mr")), None);
        assert_eq!(shown(&asks("")), None);
        let why = |reason: &str| ApprovalRequest { reason: Some(reason.into()), ..asks("make") };
        assert_eq!(shown(&why("Builds it.")).as_deref(), Some("make\nBuilds it."));
        assert_eq!(shown(&why(&"x".repeat(MOST))), None);
        let full_access_override = Some("provider_check".into());
        assert_eq!(shown(&ApprovalRequest { full_access_override, ..asks("rm -r $X") }), None);
        let request_kind = RequestKind::Permission;
        assert_eq!(shown(&ApprovalRequest { request_kind, ..asks("Mail") }), None);
    }

    #[test]
    fn a_banner_answers_the_request_it_is_about() {
        let mut app = App::default();
        t3_store::register(&mut app);
        let thread = t3_store::fixtures::fill(&mut app).asking;
        let detail = app.get::<Store>().detail(&thread).expect("the thread is open");
        let Some(Ask::Approval { request, what, .. }) = ask(detail, "approval") else {
            panic!("its approval is short and plain");
        };
        assert_eq!(&*request, "approval");
        assert!(what.starts_with("bun run migrate:sessions"));
        // Two questions, one with several answers, need the thread.
        assert_eq!(ask(detail, "questions"), Some(Ask::Nothing));
        assert_eq!(ask(detail, "one that is not here yet"), None);
    }
}
