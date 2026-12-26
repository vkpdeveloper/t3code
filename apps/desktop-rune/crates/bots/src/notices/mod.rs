//! What bots tell the user outside their chats. Follows `botNotices.ts` in
//! `packages/client-runtime/src`: this works out the news and shows it in the window, and the
//! notifier decides where each goes.

mod card;
mod rules;

use std::time::Duration;

use rune::{TextEdit, Tx};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId, Route, RpcError, StreamEvent, Subscription, ThreadRef};
use t3_prefs::{Arg, server, t};
use t3_store::{
    Answers, Decision, Id, ItemBody, NewMessage, SendMode, Store, Timestamp, UserInputRequest,
    answer_questions, close_thread, open_thread, respond, send_message,
};
use t3_ui::{Toast, ToastKind, dismiss_toast, is_toast_shown, toast, toast_stays};

use crate::copy;
use crate::data::{self, BotRef, bots, state};
use crate::model::{Bot, OkCard, RunFailure, RunNotice, read_list};
use rules::Told;

pub use rules::Heard;

/// Long enough to read it and to start a reply.
const SHOWS: Duration = Duration::from_secs(12);
/// Approve shows only next to the whole command, and a notice has room for this much.
const LONGEST_COMMAND: usize = 300;
const MOST_LINES: usize = 6;
/// The same limits the server has for choices that a notice offers.
const MOST_CHOICES: usize = 3;
const LONGEST_CHOICE: usize = 40;

/// A bot spoke up, and the notifier should tell the user.
pub struct BotNews(pub News);

/// A bot's chat came on screen.
pub struct ChatOpened(pub ThreadRef);

/// What a bot needs the user for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Approval,
    Question,
    /// Something it prepared and will only do once the user says so.
    Card,
}

/// What the user can answer without opening the chat.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Card(Id),
    Approval {
        thread: ThreadRef,
        request: Id,
    },
    Question {
        thread: ThreadRef,
        request: Id,
        question: Id,
        choices: Vec<String>,
        /// It takes the user's own words too.
        free: bool,
    },
    /// Runs this failed run again.
    Retry(Id),
}

#[derive(Clone, Debug, PartialEq)]
pub struct News {
    at: BotRef,
    pub name: String,
    pub pet: Id,
    /// The bot's own thread.
    pub chat: ThreadRef,
    /// What it waits on or reports. None is what it last said.
    notice: Option<String>,
    /// The command, the question, the card's detail or the provider's words.
    detail: Option<String>,
    ask: Option<Ask>,
    pub need: Option<Need>,
    /// The approval or question it is about.
    pub request: Option<Id>,
    /// The thread that waits for an answer.
    pub asked_in: Option<ThreadRef>,
    /// The session the news is about, besides its chat.
    session: Option<ThreadRef>,
    /// Its reply counts from here. An older one is not news.
    since: Timestamp,
}

impl News {
    pub fn bot(&self) -> &Id {
        &self.at.bot
    }

    /// Where opening it leads: the session that waits when this app has it, else the chat.
    pub fn opens(&self, app: &App) -> ThreadRef {
        let asked_in = self.asked_in.as_ref().filter(|_| self.need.is_some());
        let here = asked_in.filter(|thread| app.get::<Store>().thread(thread).is_some());
        here.unwrap_or(&self.chat).clone()
    }

    pub fn is_about(&self, thread: &ThreadRef) -> bool {
        self.chat == *thread || self.session.as_ref() == Some(thread)
    }

    /// The first words of it, as a system notification shows them.
    pub fn summary(&self, app: &App) -> String {
        let said = || copy::preview(&said(app, self)?);
        self.notice.clone().or_else(said).unwrap_or_else(|| t(app, "Replied in your chat", &[]))
    }

    pub fn detail(&self, app: &App) -> Option<String> {
        copy::preview(&offered(app, self).0?)
    }

    pub fn ask(&self, app: &App) -> Option<Ask> {
        offered(app, self).1
    }
}

/// A notice in the window, whose words are being written or whose answer is on its way.
pub struct Shown {
    toast: String,
    news: News,
    /// Only an answer or the user closes it.
    stays: bool,
    draft: TextEdit,
    answering: bool,
    /// The cards of the thread that asks, to know when this one was answered elsewhere.
    cards: Option<Vec<OkCard>>,
    /// The bot's chat is open to read the question from it.
    reads_chat: bool,
    _follows: Option<Subscription>,
}

/// Compares a machine's bots with how they last looked and tells what is new.
pub fn look(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let Some(machine) = state(app).machines.get_mut(environment) else { return };
    let Some(list) = &machine.bots else { return };
    let mut heard = std::mem::take(&mut machine.heard);
    let mut news = Vec::new();
    // Taken out, since the words for a failure read the rest of the app.
    let list = list.clone();
    let now = list
        .iter()
        .map(|bot| {
            let at = BotRef { environment: environment.clone(), bot: bot.id.clone() };
            // A bot seen for the first time has nothing new, so opening the app replays nothing.
            if let Some(before) = heard.remove(&bot.id)
                && let Some((run, told)) = before.news(bot)
            {
                news.push(of(app, at, bot, run, told));
            }
            (bot.id.clone(), Heard::of(bot))
        })
        .collect();
    if let Some(machine) = state(app).machines.get_mut(environment) {
        machine.heard = now;
    }
    review(app, tx);
    for news in news {
        app.emit(tx, BotNews(news));
    }
}

fn plain(app: &App, at: BotRef, bot: &Bot) -> News {
    let chat = data::thread_of(&at, bot);
    let since = app.get::<Store>().thread(&chat).and_then(|it| it.latest_run_requested_at);
    News {
        at,
        name: bot.name.clone(),
        pet: bot.pet.clone(),
        chat,
        notice: None,
        detail: None,
        ask: None,
        need: None,
        request: None,
        asked_in: None,
        session: None,
        since: since.unwrap_or_default(),
    }
}

fn of(app: &App, at: BotRef, bot: &Bot, run: Option<&Id>, told: Told) -> News {
    let mut news = plain(app, at, bot);
    let titled = |words: &str, notice: &RunNotice| {
        Some(t(app, words, &[("title", Arg::from(notice.title.clone()))]))
    };
    let session = |notice: &RunNotice| Some(asked_in(&news.at, notice));
    match told {
        Told::NeedsYou(notice) => {
            news.session = session(notice);
            news.asked_in = news.session.clone();
            news.need = need(notice);
            news.request = notice.request_id.clone();
            news.ask = ask_of(&news.at, notice);
            news.detail = asked(notice);
            let words = match news.need {
                Some(Need::Approval) => "Needs you: \"{title}\" is waiting for approval",
                Some(Need::Question) => "Needs you: \"{title}\" has a question",
                _ => "Needs you: \"{title}\" is waiting for you",
            };
            news.notice = titled(words, notice);
        }
        Told::Failed(failure) => {
            news.notice = Some(match failure {
                Some(failure) => copy::failure(app, &news.at, bot, failure),
                None => t(app, "Stopped: the run failed", &[]),
            });
            news.detail = failure.and_then(provider_says);
            news.ask = failure
                .filter(|failure| failure.retryable)
                .and_then(|_| Some(Ask::Retry(run?.clone())));
        }
        Told::DailyLimit => news.notice = Some(t(app, "Stopped: daily limit reached", &[])),
        Told::FollowUpLimit(notice) => {
            news.notice = titled("Stopped: follow-up limit reached on \"{title}\"", notice);
            news.session = session(notice);
        }
        Told::GoalMet(notice) => {
            news.notice = titled("Goal met in \"{title}\"", notice);
            news.session = session(notice);
        }
        Told::Waited => news.notice = Some(t(app, "Has news from your quiet hours", &[])),
        Told::Spoke => {}
    }
    news
}

fn provider_says(failure: &RunFailure) -> Option<String> {
    let words = failure.message.trim();
    (&*failure.reason == "provider" && !words.is_empty()).then(|| words.to_owned())
}

fn asked_in(at: &BotRef, notice: &RunNotice) -> ThreadRef {
    let environment = notice.environment_id.clone().unwrap_or_else(|| at.environment.clone());
    ThreadRef { environment, thread: notice.thread_id.clone() }
}

fn need(notice: &RunNotice) -> Option<Need> {
    Some(match &*notice.request {
        "approval" => Need::Approval,
        "question" => Need::Question,
        _ => Need::Card,
    })
}

fn asked(notice: &RunNotice) -> Option<String> {
    let detail = notice.detail.as_deref()?.trim();
    let approval = &*notice.request == "approval";
    let shown = if approval { t3_requests::spelled_out(detail) } else { detail.to_owned() };
    (!detail.is_empty()).then_some(shown)
}

/// None when only opening it can answer it, or an older server does not say enough.
fn ask_of(at: &BotRef, notice: &RunNotice) -> Option<Ask> {
    let thread = asked_in(at, notice);
    match need(notice)? {
        Need::Card => Some(Ask::Card(notice.card_id.clone()?)),
        Need::Approval => {
            let command = asked(notice)?;
            let fits = command.chars().count() <= LONGEST_COMMAND
                && command.split('\n').count() <= MOST_LINES;
            let request = notice.request_id.clone()?;
            fits.then_some(Ask::Approval { thread, request })
        }
        Need::Question => {
            let (choices, free) = (notice.choices.clone(), notice.free_text);
            let (request, question) = (notice.request_id.clone()?, notice.question_id.clone()?);
            let answerable = free || !choices.is_empty();
            answerable.then_some(Ask::Question { thread, request, question, choices, free })
        }
    }
}

/// What the notice shows and lets the user answer now. What a bot's own chat asks can arrive after
/// the notice does.
fn offered(app: &App, news: &News) -> (Option<String>, Option<Ask>) {
    let own = matches!(news.need, Some(Need::Approval | Need::Question))
        && news.asked_in.as_ref() == Some(&news.chat);
    let asking = data::bot(app, &news.at).filter(|_| own).and_then(|bot| bot.asking.as_ref());
    let asking = asking.map(|it| &it.notice).filter(|it| &*it.tag == "needs_you");
    let (detail, ask) = match asking {
        Some(notice) => (asked(notice), ask_of(&news.at, notice)),
        None => (news.detail.clone(), news.ask.clone()),
    };
    let can = |ask: &Ask| {
        !matches!(ask, Ask::Retry(_)) || server::capability(app, &news.at.environment, "botCare")
    };
    (detail, ask.filter(can))
}

/// What it said since the run began.
fn said(app: &App, news: &News) -> Option<String> {
    let bot = data::bot(app, &news.at)?;
    let reply = bots(app).last_reply(&news.at, bot)?;
    (reply.at >= news.since).then(|| reply.text.clone())
}

/// Whether what it asked still waits. None when this app does not have the session, so that
/// nothing here will tell when it was answered.
fn still_asks(app: &App, news: &News, cards: Option<&[OkCard]>) -> Option<bool> {
    let Some(thread) = &news.asked_in else { return Some(true) };
    let Some(bot) = data::bot(app, &news.at) else { return Some(false) };
    let cards_wait = bot.pending_oks > 0;
    if let Some(Ask::Card(card)) = &news.ask {
        let known = cards.and_then(|cards| cards.iter().find(|it| it.id == *card));
        return Some(cards_wait && known.is_none_or(|card| &*card.status == "pending"));
    }
    let own = *thread == news.chat;
    // An older server does not name the card it asks with.
    if news.need == Some(Need::Card) && own && cards_wait {
        return Some(true);
    }
    let store = app.get::<Store>();
    let (Some(shell), Some(row)) = (store.shell(&thread.environment), store.thread(thread)) else {
        return own.then_some(false);
    };
    Some(shell.status(row).needs_user())
}

/// The news in a bot's own chat: a request there, or its reply to the user. None when the thread
/// is no bot's.
pub fn in_chat(app: &App, thread: &ThreadRef, need: Option<Need>) -> Option<News> {
    let at = data::bot_of_thread(app, thread)?;
    let bot = data::bot(app, &at)?;
    let mut news = plain(app, at, bot);
    if let Some(need) = need {
        let words =
            if need == Need::Approval { "Needs your approval" } else { "Has a question for you" };
        news.notice = Some(t(app, words, &[]));
        news.need = Some(need);
        news.asked_in = Some(news.chat.clone());
        let row = app.get::<Store>().thread(thread);
        news.request = row.and_then(|row| Some(row.pending_runtime_request.as_ref()?.id.clone()));
    }
    Some(news)
}

/// Whether this run of a bot's thread started without the user. What it says or asks is told as
/// the bot's own news.
pub fn runs_alone(app: &App, thread: &ThreadRef, run: Option<&str>) -> bool {
    let at = data::bot_of_thread(app, thread);
    at.and_then(|at| data::bot(app, &at)).is_some_and(|bot| rules::runs_alone(bot, run))
}

/// Whether the thread is a bot's chat whose reply to the user should not be told.
pub fn keeps_quiet(
    app: &App,
    thread: &ThreadRef,
    run: Option<&str>,
    completed_at: Option<Timestamp>,
) -> bool {
    let at = data::bot_of_thread(app, thread);
    let bot = at.and_then(|at| data::bot(app, &at));
    bot.is_some_and(|bot| !rules::reply_is_news(bot, run, completed_at))
}

/// The bot's chat on the bots page.
pub fn chat_on_screen(app: &App) -> Option<&ThreadRef> {
    let bots = app.try_get::<data::Bots>()?;
    bots.chat.as_ref().filter(|_| bots.on_page).map(|chat| &chat.thread)
}

/// Shows the news in the window, with what answers it.
pub fn show(app: &mut App, tx: &mut Tx, news: News) {
    let waits = still_asks(app, &news, None);
    if waits == Some(false) {
        return;
    }
    let stays = news.need.is_some() && waits == Some(true);
    // A session asks one thing at a time. A bot's own chat can hold several cards.
    let is_card = |news: &News| news.need == Some(Need::Card);
    close(app, tx, |older| {
        let again = older.news.asked_in.is_some() && older.news.asked_in == news.asked_in;
        gives_way(older) || again && !is_card(&older.news) && !is_card(&news)
    });

    let key = {
        let bots = state(app);
        bots.shown_count += 1;
        format!("bot-notice-{}", bots.shown_count)
    };
    let kind = if stays { ToastKind::Warning } else { ToastKind::Info };
    let title = format!("{}: {}", news.name, news.summary(app));
    let content = key.clone();
    let notice = Toast::new(kind, title)
        .key(&key)
        .duration(SHOWS)
        .content(move |app: &App| card::view(app, &content));
    let motion = if news.need.is_some() { "needs-you" } else { "calling" };
    let at = news.at.clone();
    let follows = follow_cards(app, &key, &news);
    // The server can miss telling what a bot's own chat asks, and an older one never does.
    let reads_chat = news.need == Some(Need::Question)
        && news.asked_in.as_ref() == Some(&news.chat)
        && offered(app, &news).0.is_none();
    let chat = news.chat.clone();
    if reads_chat {
        open_thread(app, &chat);
    }
    state(app).shown.push(Shown {
        toast: key.clone(),
        news,
        stays,
        draft: TextEdit::default(),
        answering: false,
        cards: None,
        reads_chat,
        _follows: follows,
    });
    toast(app, tx, if stays { notice.persistent() } else { notice });
    crate::pets::play(app, tx, &at, motion);
    chat_changed(app, tx, &chat);
}

/// Reads what a bot asks in its chat, once the chat has it.
pub fn chat_changed(app: &mut App, tx: &mut Tx, chat: &ThreadRef) {
    let reads = |shown: &Shown| shown.reads_chat && shown.news.chat == *chat;
    let shown = app.try_get::<data::Bots>().and_then(|bots| bots.shown.iter().find(|it| reads(it)));
    let Some(shown) = shown else { return };
    let wanted = shown.news.request.as_ref();
    let asked = app.get::<Store>().detail(chat).and_then(|detail| {
        let mut asked = detail.pending_questions().into_iter();
        let asked = asked.find(|it| wanted.is_none_or(|wanted| *wanted == it.id))?;
        let ItemBody::UserInputRequest(request) = &asked.item.body else { return None };
        Some((words_of(request), ask_from_chat(chat, request)))
    });
    let Some((words, ask)) = asked else { return };
    for shown in state(app).shown.iter_mut().filter(|shown| reads(shown)) {
        shown.reads_chat = false;
        (shown.news.detail, shown.news.ask) = (words.clone(), ask.clone());
    }
    close_thread(app, chat);
    tx.animated();
}

fn words_of(request: &UserInputRequest) -> Option<String> {
    let words: Vec<_> = request.questions.iter().map(|it| it.question.trim()).collect();
    Some(words.join(" / ")).filter(|words| !words.is_empty())
}

/// Follows `requestNotice` in `apps/server/src/bots/botRequests.ts`.
fn ask_from_chat(chat: &ThreadRef, request: &UserInputRequest) -> Option<Ask> {
    let [question] = request.questions.as_slice() else { return None };
    if question.multi_select {
        return None;
    }
    let options = &question.options;
    let fit = options.len() <= MOST_CHOICES
        && options.iter().all(|option| {
            let same = option.value.as_ref().is_none_or(|value| *value == option.label);
            same && option.label.chars().count() <= LONGEST_CHOICE
        });
    let labels = options.iter().filter(|_| fit).map(|option| option.label.clone());
    let choices: Vec<_> = labels.collect();
    let free = question.allow_custom_answer != Some(false);
    (free || !choices.is_empty()).then(|| Ask::Question {
        thread: chat.clone(),
        request: request.request_id.clone(),
        question: question.id.clone(),
        choices,
        free,
    })
}

fn follow_cards(app: &App, key: &str, news: &News) -> Option<Subscription> {
    let (Some(Ask::Card(_)), Some(thread)) = (&news.ask, &news.asked_in) else { return None };
    let key = key.to_owned();
    let payload = json!({ "threadId": thread.thread });
    app.subscribe(&thread.environment, "bots.subscribeOkCards", payload, move |app, tx, event| {
        if let StreamEvent::Values(values) = event
            && let Some(mut value) = values.into_iter().next_back()
            && let Some(shown) = state(app).shown.iter_mut().find(|shown| shown.toast == key)
        {
            shown.cards = Some(read_list(&mut value, "cards"));
            review(app, tx);
        }
    })
}

/// News gives way to what comes after it, unless the user is writing a reply in it.
fn gives_way(shown: &Shown) -> bool {
    !shown.stays && shown.draft.text.trim().is_empty()
}

/// Takes plain news down for a notice about something else.
pub fn make_room(app: &mut App, tx: &mut Tx) {
    close(app, tx, gives_way);
}

fn close(app: &mut App, tx: &mut Tx, over: impl Fn(&Shown) -> bool) {
    if app.try_get::<data::Bots>().is_none_or(|bots| bots.shown.is_empty()) {
        return;
    }
    let all = std::mem::take(&mut state(app).shown);
    for shown in all {
        if !over(&shown) && is_toast_shown(app, &shown.toast) {
            state(app).shown.push(shown);
            continue;
        }
        dismiss_toast(app, tx, &shown.toast);
        if shown.reads_chat {
            close_thread(app, &shown.news.chat);
        }
    }
}

/// Takes down what was answered elsewhere.
pub fn review(app: &mut App, tx: &mut Tx) {
    let over: Vec<String> = bots(app)
        .shown
        .iter()
        .filter(|shown| {
            let waits = still_asks(app, &shown.news, shown.cards.as_deref());
            shown.stays && waits != Some(true)
        })
        .map(|shown| shown.toast.clone())
        .collect();
    close(app, tx, |shown| over.contains(&shown.toast));
}

/// The thread came on screen, which is where its news is read.
pub fn opened(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    close(app, tx, |shown| shown.news.is_about(thread));
}

/// Closes every notice, for when they are turned off.
pub fn close_all(app: &mut App, tx: &mut Tx) {
    close(app, tx, |_| true);
}

/// Whether a notice in the window asks this already.
pub fn is_asking(app: &App, request: &str) -> bool {
    let shown = app.try_get::<data::Bots>().into_iter().flat_map(|bots| &bots.shown);
    let mut asking = shown.filter(|shown| shown.news.request.as_deref() == Some(request));
    asking.any(|shown| is_toast_shown(app, &shown.toast))
}

/// An answer picked with a button.
#[derive(Clone, Debug)]
pub enum Pick {
    Yes,
    No,
    Choice(String),
}

/// Sends an answer. `done` hears whether it went through, after the user was told if it did not.
pub fn answer(
    app: &mut App,
    tx: &mut Tx,
    news: &News,
    ask: Ask,
    pick: Pick,
    done: impl FnOnce(&mut App, &mut Tx, bool) + Send + 'static,
) {
    let at = news.at.clone();
    match (ask, pick) {
        (Ask::Card(card), pick) => {
            let payload = json!({ "cardId": card, "approve": matches!(pick, Pick::Yes) });
            data::change(app, &at, "bots.answerOk", payload, "Could not answer", done);
        }
        (Ask::Retry(run), _) => {
            let payload = json!({ "runId": run });
            data::change(app, &at, "bots.retryRun", payload, "Could not run it again", done);
        }
        (Ask::Approval { thread, request }, pick) => {
            let decision =
                if matches!(pick, Pick::Yes) { Decision::Accept } else { Decision::Decline };
            respond(app, tx, &thread, &request, decision, None, told(done));
        }
        (Ask::Question { thread, request, question, .. }, Pick::Choice(words)) => {
            let answers = Map::from_iter([(question.to_string(), Value::String(words))]);
            let answers = Answers { answers, ..Answers::default() };
            answer_questions(app, tx, &thread, &request, answers, told(done));
        }
        (Ask::Question { .. }, _) => {}
    }
}

/// "Not now" to a card, from a system notification.
pub fn decline_card(app: &App, environment: &EnvironmentId, bot: Id, card: Id) {
    let at = BotRef { environment: environment.clone(), bot };
    let payload = json!({ "cardId": card, "approve": false });
    data::change(app, &at, "bots.answerOk", payload, "Could not answer", |_, _, _| {});
}

/// Runs a failed run once more, from a system notification.
pub fn run_again(app: &App, environment: &EnvironmentId, bot: Id, run: Id) {
    let at = BotRef { environment: environment.clone(), bot };
    let payload = json!({ "runId": run });
    data::change(app, &at, "bots.retryRun", payload, "Could not run it again", |_, _, _| {});
}

fn told(
    done: impl FnOnce(&mut App, &mut Tx, bool) + 'static,
) -> impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static {
    |app, tx, result| {
        if let Err(error) = &result {
            copy::say_failed(app, tx, "Could not answer", error);
        }
        done(app, tx, result.is_ok());
    }
}

/// Sends the user's words to a bot's chat, behind whatever the bot is doing.
pub fn say(app: &mut App, tx: &mut Tx, chat: &ThreadRef, words: String) {
    let message = NewMessage { mode: SendMode::Queue, ..NewMessage::text(words.clone()) };
    let to = chat.clone();
    send_message(app, tx, chat, message, move |app, tx, result| {
        let Err(error) = result else { return };
        // What was written is not lost: it waits in the chat's message box.
        state(app).drafts.entry(to).or_insert(words);
        copy::say_failed(app, tx, "Couldn't send your reply", &error);
    });
}

fn shown<'a>(app: &'a App, key: &str) -> Option<&'a Shown> {
    bots(app).shown.iter().find(|shown| shown.toast == key)
}

fn shown_mut<'a>(app: &'a mut App, key: &str) -> Option<&'a mut Shown> {
    state(app).shown.iter_mut().find(|shown| shown.toast == key)
}

fn pick(app: &mut App, tx: &mut Tx, key: &str, ask: Ask, pick: Pick) {
    let Some(shown) = shown_mut(app, key).filter(|shown| !shown.answering) else { return };
    shown.answering = true;
    let news = shown.news.clone();
    toast_stays(app, key);
    tx.animated();
    let key = key.to_owned();
    answer(app, tx, &news, ask, pick, move |app, tx, went| {
        if went {
            close(app, tx, |shown| shown.toast == key);
        } else if let Some(shown) = shown_mut(app, &key) {
            shown.answering = false;
        }
        tx.animated();
    });
}

/// Sends what was typed: to the question when it takes words, else to the bot's chat.
fn reply(app: &mut App, tx: &mut Tx, key: &str) {
    let Some(shown) = shown(app, key) else { return };
    let words = shown.draft.text.trim().to_owned();
    if words.is_empty() {
        return;
    }
    let (_, ask) = offered(app, &shown.news);
    if let Some(ask @ Ask::Question { free: true, .. }) = ask {
        return pick(app, tx, key, ask, Pick::Choice(words));
    }
    let chat = shown.news.chat.clone();
    close(app, tx, |shown| shown.toast == key);
    say(app, tx, &chat, words);
}

fn open(app: &mut App, tx: &mut Tx, key: &str) {
    let Some(shown) = shown(app, key) else { return };
    let thread = shown.news.opens(app);
    close(app, tx, |shown| shown.toast == key);
    app.emit(tx, t3_core::intent::Navigate(Route::Thread(thread)));
}
