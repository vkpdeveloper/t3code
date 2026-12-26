//! What the requests of every open thread are doing: typed so far, sent, or failed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rune::{TextEdit, Tx};
use t3_core::{App, EnvironmentId, ThreadRef, intent};
use t3_store::{
    DetailState, Id, Item, ItemBody, Question, Store, ThreadDetail, Visibility, close_thread,
    open_thread,
};

use crate::answer::Asking;
use crate::link::LinkDraft;

/// A request, by the thread it is in and its own id. A subagent's request has the same key in its
/// thread and in the list its parent shows.
pub type Key = (ThreadRef, Id);

/// Which requests were answered. This is what makes an answer go out only once, whichever button,
/// key or timer asks for it.
#[derive(Default)]
pub struct Outbox(HashMap<Key, Sent>);

#[derive(Clone, Copy, PartialEq)]
enum Sent {
    Waiting,
    /// The server has it, but the thread may still say the request is open.
    Taken,
}

impl Outbox {
    /// False when an answer is out already, and then nothing may be sent.
    pub fn begin(&mut self, key: &Key) -> bool {
        if self.contains(key) {
            return false;
        }
        self.0.insert(key.clone(), Sent::Waiting);
        true
    }

    pub fn finish(&mut self, key: &Key, taken: bool) {
        if taken {
            self.0.insert(key.clone(), Sent::Taken);
        } else {
            self.0.remove(key);
        }
    }

    pub fn contains(&self, key: &Key) -> bool {
        self.0.contains_key(key)
    }

    /// Forgets answered requests that are gone from their thread.
    fn tidy(&mut self, thread: &ThreadRef, open: &HashSet<Id>) {
        self.0.retain(|(at, id), sent| at != thread || *sent == Sent::Waiting || open.contains(id));
    }
}

/// A set of questions being answered.
pub struct Answered {
    item: Arc<Item>,
    pub asking: Asking,
    /// Texts that an option took the place of.
    aside: Vec<String>,
    /// The texts of the answer that was sent.
    sent: Option<Vec<String>>,
}

impl Answered {
    pub fn new(item: &Arc<Item>) -> Self {
        Self { item: item.clone(), asking: Asking::default(), aside: Vec::new(), sent: None }
    }

    pub fn questions(&self) -> &[Question] {
        questions(&self.item)
    }

    pub fn set_aside(&mut self, text: String) {
        self.aside.push(text);
    }

    pub fn set_sent(&mut self, texts: Option<Vec<String>>) {
        self.sent = texts;
    }

    /// What the person typed that no agent got, once the questions are gone.
    fn left_over(self) -> Option<String> {
        let sent = self.sent.as_deref().unwrap_or_default();
        let mut texts = self.aside;
        if self.sent.is_none() {
            texts.extend(self.asking.unsent_text(questions(&self.item)));
        }
        texts.retain(|text| !sent.contains(text));
        (!texts.is_empty()).then(|| texts.join("\n\n"))
    }
}

pub fn questions(item: &Item) -> &[Question] {
    match &item.body {
        ItemBody::UserInputRequest(request) => &request.questions,
        _ => &[],
    }
}

/// The values typed for a secret request. They live here only until they are sent.
#[derive(Default)]
pub struct SecretDraft {
    fields: HashMap<String, TextEdit>,
    pub revealed: HashSet<String>,
}

impl SecretDraft {
    pub fn field(&self, name: &str) -> Option<&TextEdit> {
        self.fields.get(name)
    }

    pub fn field_mut(&mut self, name: &str, secret: bool) -> &mut TextEdit {
        let fresh = || if secret { TextEdit::new("").secure() } else { TextEdit::default() };
        self.fields.entry(name.to_owned()).or_insert_with(fresh)
    }
}

#[derive(Default)]
struct Followed {
    views: usize,
    children: Vec<ThreadRef>,
    /// What was open at the last change, to tell when a request comes or goes.
    open: HashMap<ThreadRef, Vec<Id>>,
}

#[derive(Default)]
pub struct Requests {
    pub key_details: Option<crate::pasted::Details>,
    pub outbox: Outbox,
    pub errors: HashMap<Key, String>,
    pub answered: HashMap<Key, Answered>,
    pub feedback: HashMap<ThreadRef, TextEdit>,
    pub secrets: HashMap<Key, SecretDraft>,
    pub link: Option<LinkDraft>,
    /// The environments each environment has a link to.
    pub linked: HashMap<EnvironmentId, Vec<EnvironmentId>>,
    /// Text boxes with more than they show.
    pub runs_over: HashSet<String>,
    followed: HashMap<ThreadRef, Followed>,
    typing: Typing,
}

/// Whether keys may still belong to the message a new request interrupted.
#[derive(Default)]
enum Typing {
    #[default]
    Over,
    /// The request is not on screen yet. Keys pressed meanwhile can arrive late.
    Unseen,
    Until(Instant),
}

/// The pause in typing that shows the person has seen the request.
const PAUSE: Duration = Duration::from_millis(600);

impl Requests {
    /// Whether a key pressed now continues what was typed before the request came. Each such key
    /// extends the wait.
    pub fn still_typing(&mut self) -> bool {
        match self.typing {
            Typing::Over => false,
            Typing::Unseen => true,
            Typing::Until(until) if Instant::now() < until => {
                self.typing = Typing::Until(Instant::now() + PAUSE);
                true
            }
            Typing::Until(_) => {
                self.typing = Typing::Over;
                false
            }
        }
    }

    fn knows(&self, thread: &ThreadRef) -> bool {
        self.outbox.0.keys().any(|(at, _)| at == thread)
            || self.errors.keys().any(|(at, _)| at == thread)
            || self.answered.keys().any(|(at, _)| at == thread)
            || self.secrets.keys().any(|(at, _)| at == thread)
            || self.feedback.contains_key(thread)
            || self.link.as_ref().is_some_and(|link| link.key.0 == *thread)
    }
}

/// Secret and link requests of this thread itself that wait for the person, oldest first.
pub fn waiting_items(detail: &ThreadDetail) -> Vec<Arc<Item>> {
    let rows = detail.rows().iter().filter(|row| row.visibility == Visibility::Local);
    rows.filter_map(|row| detail.item(&row.item))
        .filter(|item| match &item.body {
            ItemBody::SecretRequest(request) => &*request.secret_status == "pending",
            ItemBody::LinkRequest(request) => &*request.link_status == "pending",
            _ => false,
        })
        .cloned()
        .collect()
}

/// Forgets what belonged to requests that are gone, and hands unsent text to the composer.
pub fn tidy(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if !app.get::<Requests>().knows(thread) {
        return;
    }
    let store = app.get::<Store>();
    let Some(detail) = store.detail(thread).filter(|detail| detail.is_loaded()) else { return };
    let mut open: HashSet<Id> = waiting_items(detail).iter().map(|item| item.id.clone()).collect();
    let pending = detail.requests.iter().filter(|request| &*request.status == "pending");
    open.extend(pending.map(|request| request.id.clone()));

    let state = app.get_mut::<Requests>();
    let stays = |(at, id): &Key| at != thread || open.contains(id);
    state.outbox.tidy(thread, &open);
    state.errors.retain(|key, _| stays(key));
    state.secrets.retain(|key, _| stays(key));
    let gone: Vec<Key> = state.answered.keys().filter(|key| !stays(key)).cloned().collect();
    let gone: Vec<Answered> = gone.iter().filter_map(|key| state.answered.remove(key)).collect();
    let link_gone = state.link.take_if(|link| !stays(&link.key)).is_some();
    let words = open.is_empty().then(|| state.feedback.remove(thread)).flatten();
    let words = words.map(|edit| edit.text.trim().to_owned()).filter(|text| !text.is_empty());
    if link_gone {
        t3_ui::close(app, tx, crate::link::DIALOG);
    }
    for text in gone.into_iter().filter_map(Answered::left_over).chain(words) {
        app.emit(tx, intent::InsertText { thread: thread.clone(), text });
    }
}

fn open_requests(app: &App, thread: &ThreadRef) -> Vec<Id> {
    let detail = app.get::<Store>().detail(thread);
    let requests = detail.into_iter().flat_map(|detail| &detail.requests);
    let open = requests.filter(|request| &*request.status == "pending");
    open.map(|request| request.id.clone()).collect()
}

/// Lets the card move when the server opens or closes a request. Changes that no input caused
/// would otherwise jump.
pub fn animate_news(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let followed = &app.get::<Requests>().followed;
    let shown = |(at, it): (&ThreadRef, &Followed)| at == thread || it.children.contains(thread);
    if !followed.iter().any(shown) {
        return;
    }
    let open = open_requests(app, thread);
    let state = app.get_mut::<Requests>();
    for (at, followed) in &mut state.followed {
        let mine = at == thread || followed.children.contains(thread);
        if mine && followed.open.get(thread) != Some(&open) {
            // The first look at a thread is it opening, which is no news.
            if let Some(before) = followed.open.insert(thread.clone(), open.clone()) {
                tx.animated();
                if open.iter().any(|id| !before.contains(id)) {
                    state.typing = Typing::Unseen;
                    tx.after_presented(|app: &mut App, _, _| {
                        app.get_mut::<Requests>().typing = Typing::Until(Instant::now() + PAUSE);
                    });
                }
            }
        }
    }
}

/// Keeps the subagents that ask for approval open while the thread's card is on screen.
pub fn follow(app: &mut App, thread: &ThreadRef) {
    let loaded = app.get::<Store>().detail(thread).is_some_and(|detail| {
        matches!(detail.state, DetailState::Live) || !detail.rows().is_empty()
    });
    let open = loaded.then(|| open_requests(app, thread));
    let followed = &mut app.get_mut::<Requests>().followed;
    let mine = followed.entry(thread.clone()).or_default();
    mine.views += 1;
    // Without this, the next request would pass for the thread being opened.
    if let Some(open) = open {
        mine.open.entry(thread.clone()).or_insert(open);
    }
    refresh(app, thread);
}

pub fn unfollow(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let state = app.get_mut::<Requests>();
    let Some(followed) = state.followed.get_mut(thread) else { return };
    followed.views -= 1;
    if followed.views > 0 {
        return;
    }
    let children = state.followed.remove(thread).map(|it| it.children).unwrap_or_default();
    state.secrets.retain(|(at, _), _| at != thread);
    if state.link.take_if(|link| link.key.0 == *thread).is_some() {
        t3_ui::close(app, tx, crate::link::DIALOG);
    }
    for child in children {
        close_thread(app, &child);
    }
}

fn refresh(app: &mut App, thread: &ThreadRef) {
    let asking: Vec<ThreadRef> = asking_children(app, thread);
    let state = app.get_mut::<Requests>();
    let Some(followed) = state.followed.get_mut(thread) else { return };
    let before = std::mem::replace(&mut followed.children, asking.clone());
    for child in asking.iter().filter(|child| !before.contains(child)) {
        open_thread(app, child);
    }
    for child in before.iter().filter(|child| !asking.contains(child)) {
        close_thread(app, child);
    }
}

pub fn asking_children(app: &App, thread: &ThreadRef) -> Vec<ThreadRef> {
    let children = app.get::<Store>().children(thread);
    let asking = children.into_iter().filter(|child| child.wants_approval());
    asking
        .map(|child| ThreadRef {
            environment: thread.environment.clone(),
            thread: child.id.clone(),
        })
        .collect()
}

pub fn shell_changed(app: &mut App, environment: &str) {
    let followed = app.get::<Requests>().followed.keys();
    let threads: Vec<ThreadRef> =
        followed.filter(|thread| &*thread.environment == environment).cloned().collect();
    for thread in threads {
        refresh(app, &thread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> Key {
        (ThreadRef { environment: "e".into(), thread: "t".into() }, id.into())
    }

    #[test]
    fn an_answer_goes_out_once() {
        let (mut outbox, a) = (Outbox::default(), key("a"));
        assert!(outbox.begin(&a));
        assert!(!outbox.begin(&a), "while the first is on its way");
        outbox.finish(&a, false);
        assert!(outbox.begin(&a), "again after it failed");
        outbox.finish(&a, true);
        assert!(!outbox.begin(&a), "the thread may be slow to say it is answered");

        let still_open = HashSet::from(["a".into()]);
        outbox.tidy(&a.0, &still_open);
        assert!(!outbox.begin(&a));
        outbox.tidy(&a.0, &HashSet::new());
        assert!(!outbox.contains(&a));

        outbox.begin(&a);
        outbox.tidy(&a.0, &HashSet::new());
        assert!(outbox.contains(&a), "kept until the server replies");
    }
}
