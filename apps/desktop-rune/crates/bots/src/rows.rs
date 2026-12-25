//! A bot's thread as a chat. Follows `botChatRows.ts` and `botChat.ts`: messages as bubbles, a time
//! where the talk paused, what happened between them, and one line for what the bot does now.

use std::collections::HashSet;
use std::rc::Rc;

use t3_core::{App, ThreadRef};
use t3_prefs::tr;
use t3_store::{Attachment, Id, Item, ItemBody, Status, Store};

use crate::data::{Chat, bot, bots};
use crate::model::{Bot, HiddenRuns, OkCard, RunFailure};
use crate::rules::{self, SessionStatus, Step, session_status};

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Loads what came before the first row.
    Older,
    Time(i64),
    New,
    Message(Bubble),
    /// On its way to the server.
    Sending(Id),
    Card(OkCard),
    Failed(Failed),
    Ended {
        session: ThreadRef,
        title: String,
        failed: bool,
        took: Option<i64>,
    },
    Stopped(i64),
    /// Sessions started around the reply above, by their place in the bot's list.
    Sessions(Vec<Id>),
    /// What the bot does now, or why the user's message got no answer. Keeps its place while empty.
    Status {
        step: Option<Step>,
        failed: Option<Id>,
    },
    Choices(Id, Vec<String>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bubble {
    pub item: Id,
    pub message: Id,
    pub mine: bool,
    /// Next to another bubble from the same side.
    pub joins_above: bool,
    pub joins_below: bool,
    pub seen: bool,
}

/// A run of the bot's own that failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Failed {
    pub run: Id,
    pub failure: RunFailure,
}

pub struct ChatRows {
    made_from: MadeFrom,
    pub rows: Vec<(String, Row)>,
}

#[derive(Clone, Copy, PartialEq)]
struct MadeFrom {
    detail: u64,
    shell: u64,
    chat: u64,
    sending: usize,
}

/// What a message says, whoever wrote it. None for an entry the chat leaves out.
pub struct Words<'a> {
    pub mine: bool,
    /// What reactions and replies name it by.
    pub message: &'a Id,
    pub text: &'a str,
    pub attachments: &'a [Attachment],
    pub streaming: bool,
}

pub fn words(item: &Item) -> Option<Words<'_>> {
    match &item.body {
        ItemBody::UserMessage(it) => Some(Words {
            mine: true,
            message: &it.message_id,
            text: &it.text,
            attachments: &it.attachments,
            streaming: false,
        }),
        ItemBody::AssistantMessage(it) => {
            let empty = it.text.trim().is_empty() && it.attachments.is_empty();
            (!empty || it.streaming).then_some(Words {
                mine: false,
                message: &it.message_id,
                text: &it.text,
                attachments: &it.attachments,
                streaming: it.streaming,
            })
        }
        ItemBody::ProposedPlan(it) if !it.markdown.trim().is_empty() => Some(Words {
            mine: false,
            message: &item.id,
            text: &it.markdown,
            attachments: &[],
            streaming: it.streaming,
        }),
        ItemBody::DynamicTool(it) if item.status == Status::Completed => {
            let tool = it.tool_name.as_deref()?;
            let text = it.input["message"].as_str().filter(|_| tool.ends_with("send_to_user"))?;
            Some(Words { mine: false, message: &item.id, text, attachments: &[], streaming: false })
        }
        _ => None,
    }
}

pub fn said_at(item: &Item) -> i64 {
    item.started_at.unwrap_or(item.updated_at).0
}

/// The open chat's rows, built again only when something they come from changed.
pub fn rows(app: &App) -> Option<Rc<ChatRows>> {
    let chat = bots(app).chat.as_ref()?;
    let store = app.get::<Store>();
    let made_from = MadeFrom {
        detail: store.detail(&chat.thread).map_or(0, |it| it.revision),
        shell: store.shell(&chat.thread.environment).map_or(0, |it| it.revision()),
        chat: chat.revision,
        sending: store.sending(&chat.thread).count(),
    };
    let mut kept = chat.rows.borrow_mut();
    if let Some(kept) = kept.as_ref().filter(|it| it.made_from == made_from) {
        return Some(kept.clone());
    }
    let rows = bot(app, &chat.at).map(|bot| derive(app, chat, bot)).unwrap_or_default();
    let built = Rc::new(ChatRows { made_from, rows });
    *kept = Some(built.clone());
    Some(built)
}

fn derive(app: &App, chat: &Chat, bot: &Bot) -> Vec<(String, Row)> {
    let store = app.get::<Store>();
    let Some(detail) = store.detail(&chat.thread) else { return Vec::new() };
    let from_runs = rules::hidden_runs(bot);
    let hidden = match &chat.hidden {
        Some(hidden) => hidden,
        None => &from_runs,
    };
    let said = shown_items(|| detail.items(), hidden);
    let sending: Vec<Id> = store.sending(&chat.thread).map(|it| it.id.clone()).collect();

    let mut placed: Vec<(i64, Row)> = Vec::new();
    let mut cards = chat.cards.iter().peekable();
    for (item, mine) in &said {
        let at = said_at(item);
        while let Some(card) = cards.next_if(|card| card.created_at.0 <= at) {
            placed.push((card.created_at.0, Row::Card(card.clone())));
        }
        let message = words(item).map(|it| it.message.clone()).unwrap_or_default();
        let bubble = Bubble { item: item.id.clone(), message, mine: *mine, ..Bubble::default() };
        placed.push((at, Row::Message(bubble)));
    }
    placed.extend(cards.map(|card| (card.created_at.0, Row::Card(card.clone()))));

    let since = if detail.has_older() { placed.first().map(|(at, _)| *at) } else { None };
    let extras = extras(app, chat, bot, detail.items(), &said, since);
    let placed = interleave(placed, extras);
    let (mut by_reply, trailing) = sessions(app, chat, bot, &said);

    let tr = tr(app);
    let mut rows: Vec<Row> = Vec::new();
    if detail.has_older() {
        rows.push(Row::Older);
    }
    let mut previous: Option<i64> = None;
    let mut replies = 0;
    for (at, row) in placed {
        if row != Row::New {
            let paused = previous
                .is_none_or(|last| at - last >= 60 * 60_000 || tr.date(last) != tr.date(at));
            if paused {
                rows.push(Row::Time(at));
            }
            previous = Some(at);
        }
        let is_reply = matches!(&row, Row::Message(bubble) if !bubble.mine);
        rows.push(row);
        if is_reply {
            let here = std::mem::take(&mut by_reply[replies]);
            if !here.is_empty() {
                rows.push(Row::Sessions(here));
            }
            replies += 1;
        }
    }
    if !trailing.is_empty() {
        rows.push(Row::Sessions(trailing));
    }

    let latest = detail.latest_run();
    let step = rules::step(detail);
    let last = said.last();
    let is_working = step.is_some();
    if sending.is_empty()
        && let Some(status) = status_row(&rows, last.copied(), latest, step)
    {
        rows.push(status);
    }
    rows.extend(sending.into_iter().map(Row::Sending));

    if let (Some(offered), Some(latest)) = (&bot.reply_choices, latest)
        && offered.run_id == latest.id
        && latest.status == Status::Completed
        && chat.chosen.as_ref() != Some(&latest.id)
        && !offered.choices.is_empty()
    {
        let choices = offered.choices.iter().take(3).cloned().collect();
        rows.push(Row::Choices(offered.run_id.clone(), choices));
    }
    let seen = last.filter(|(item, mine)| {
        *mine
            && is_working
            && item.run_id.is_some()
            && item.run_id == latest.map(|it| it.id.clone())
    });
    group(&mut rows, seen.map(|(item, _)| &item.id));
    rows.into_iter().map(|row| (key(&row), row)).collect()
}

fn shown_items<'a, I: Iterator<Item = &'a std::sync::Arc<Item>>>(
    items: impl Fn() -> I,
    hidden: &HiddenRuns,
) -> Vec<(&'a Item, bool)> {
    let typed: HashSet<Id> = items()
        .filter(|item| matches!(&item.body, ItemBody::UserMessage(it) if rules::is_typed(it)))
        .filter_map(|item| item.run_id.clone())
        .collect();
    items()
        .filter(|item| rules::is_shown(item, hidden, &typed))
        .filter_map(|item| Some((&**item, words(item)?.mine)))
        .collect()
}

/// The line for what the bot does now. The reply takes its place in the same frame, and a line
/// with nothing to say keeps its height, so the list moves once.
fn status_row(
    rows: &[Row],
    last: Option<(&Item, bool)>,
    latest: Option<&t3_store::Run>,
    step: Option<Step>,
) -> Option<Row> {
    let (item, mine) = last?;
    if !mine {
        let silent = words(item).is_some_and(|it| it.streaming && it.text.trim().is_empty());
        let step = step.filter(|step| {
            // A finished reply has said its piece; a step after it brings the line back.
            silent || !matches!(step, Step::Thinking | Step::Writing) && !item.is_streaming()
        })?;
        return Some(Row::Status { step: Some(step), failed: None });
    }
    let failed = latest
        .filter(|run| step.is_none() && run.status == Status::Failed)
        .filter(|run| item.run_id.as_ref() == Some(&run.id))
        .map(|_| item.id.clone());
    let stopped = matches!(rows.last(), Some(Row::Stopped(_)));
    (step.is_some() || failed.is_some() || !stopped).then_some(Row::Status { step, failed })
}

/// Bubbles in a row from one side sit close together, their touching corners tightened.
fn group(rows: &mut [Row], seen: Option<&Id>) {
    let side = |row: Option<&Row>| match row {
        Some(Row::Message(bubble)) => Some(bubble.mine),
        Some(Row::Sending(_)) => Some(true),
        _ => None,
    };
    for index in 0..rows.len() {
        let above = index.checked_sub(1).and_then(|above| side(rows.get(above)));
        let below = side(rows.get(index + 1));
        if let Row::Message(bubble) = &mut rows[index] {
            bubble.joins_above = above == Some(bubble.mine);
            bubble.joins_below = below == Some(bubble.mine);
            bubble.seen = seen == Some(&bubble.item);
        }
    }
}

fn key(row: &Row) -> String {
    match row {
        Row::Older => "older".into(),
        Row::Time(at) => format!("time-{at}"),
        Row::New => "new".into(),
        // A sent message keeps its bubble when the server has it.
        Row::Message(bubble) if bubble.mine => format!("message-{}", bubble.message),
        Row::Sending(id) => format!("message-{id}"),
        Row::Message(bubble) => format!("message-{}", bubble.item),
        Row::Card(card) => format!("card-{}", card.id),
        Row::Failed(failed) => format!("failed-{}", failed.run),
        Row::Ended { session, .. } => format!("ended-{}-{}", session.environment, session.thread),
        Row::Stopped(at) => format!("stopped-{at}"),
        Row::Sessions(threads) => format!("sessions-{}", threads[0]),
        Row::Status { .. } => "status".into(),
        Row::Choices(run, _) => format!("choices-{run}"),
    }
}

/// What the chat tells beside its messages, oldest first.
fn extras<'a>(
    app: &App,
    chat: &Chat,
    bot: &Bot,
    items: impl Iterator<Item = &'a std::sync::Arc<Item>>,
    said: &[(&Item, bool)],
    since: Option<i64>,
) -> Vec<(i64, Row)> {
    let mut extras: Vec<(i64, Row)> = Vec::new();
    let asked: HashSet<&Id> = said
        .iter()
        .filter(|(_, mine)| *mine)
        .filter_map(|(item, _)| item.run_id.as_ref())
        .collect();
    let mut newer: Option<(i64, [Option<&str>; 3])> = None;
    // Newest first, so a routine that keeps failing shows its latest failure.
    for run in &bot.recent_runs {
        let failure = run.failure.clone().unwrap_or_default();
        let by_user = failure.by_user == Some(true);
        if &*run.outcome != "failed" || asked.contains(&run.run_id) || by_user {
            continue;
        }
        let known = run.failure.as_ref();
        let cause = [
            run.trigger.as_deref(),
            known.map(|it| &*it.reason),
            known.and_then(|it| it.about.as_deref()),
        ];
        let repeated = newer.is_some_and(|(at, other)| {
            other == cause && !said.iter().any(|(it, _)| (run.at.0 + 1..at).contains(&said_at(it)))
        });
        newer = Some((run.at.0, cause));
        if !repeated {
            extras.push((run.at.0, Row::Failed(Failed { run: run.run_id.clone(), failure })));
        }
    }
    let store = app.get::<Store>();
    for session in &bot.sessions {
        let status = session_status(app, &chat.at, session);
        let reference = rules::session_ref(&chat.at, session);
        let Some(thread) = store.thread(&reference) else { continue };
        let Some(ended) = thread.latest_run_completed_at else { continue };
        if !matches!(status, SessionStatus::Done | SessionStatus::Failed) {
            continue;
        }
        let took = thread.latest_run_started_at.map(|from| ended.0 - from.0).filter(|ms| *ms >= 0);
        let failed = status == SessionStatus::Failed;
        let title = session_title(&session.title, &thread.title);
        extras.push((ended.0, Row::Ended { session: reference, title, failed, took }));
    }
    let mut stopped = HashSet::new();
    for item in items {
        // Another thread's agent can stop a run too; that is not the user's doing.
        if let ItemBody::RunInterruptRequest(request) = &item.body
            && request.stopped_by.is_none()
            && item.run_id.as_ref().is_some_and(|run| stopped.insert(run.clone()))
        {
            extras.push((item.updated_at.0, Row::Stopped(item.updated_at.0)));
        }
    }
    extras.retain(|(at, _)| since.is_none_or(|since| *at >= since));
    if let Some(at) = first_new(chat, said, &extras) {
        extras.push((at, Row::New));
    }
    // "New" goes above what it marks, so it leads at the same moment.
    extras.sort_by_key(|(at, row)| (*at, *row != Row::New));
    extras
}

pub fn session_title(own: &str, thread: &str) -> String {
    if thread.trim().is_empty() { own.to_owned() } else { thread.to_owned() }
}

/// The first message or failure from between the last visit and this one.
fn first_new(chat: &Chat, said: &[(&Item, bool)], extras: &[(i64, Row)]) -> Option<i64> {
    let is_new = |at: i64| chat.read_until.is_some_and(|read| at > read) && at <= chat.opened_at;
    let message = said.iter().find(|(item, _)| is_new(said_at(item)));
    let failure = extras
        .iter()
        .filter(|(at, row)| matches!(row, Row::Failed(_)) && is_new(*at))
        .map(|(at, _)| *at)
        .min();
    match message {
        Some((item, mine)) if failure.is_none_or(|at| at >= said_at(item)) => {
            // The user wrote here since, on another device: they have read what came before.
            (!mine).then(|| said_at(item))
        }
        _ => failure,
    }
}

fn interleave(rows: Vec<(i64, Row)>, extras: Vec<(i64, Row)>) -> Vec<(i64, Row)> {
    let mut placed = Vec::with_capacity(rows.len() + extras.len());
    let mut extras = extras.into_iter().peekable();
    for (at, row) in rows {
        while let Some(extra) =
            extras.next_if(|(when, extra)| *when < at || *when == at && *extra == Row::New)
        {
            placed.push(extra);
        }
        placed.push((at, row));
    }
    placed.extend(extras);
    placed
}

/// Sessions still under way, each below the reply it started around or the last one to name it.
fn sessions(app: &App, chat: &Chat, bot: &Bot, said: &[(&Item, bool)]) -> (Vec<Vec<Id>>, Vec<Id>) {
    let replies: Vec<&Item> =
        said.iter().filter(|(_, mine)| !mine).map(|(item, _)| *item).collect();
    let mut by_reply = vec![Vec::new(); replies.len()];
    let mut trailing = Vec::new();
    let mut open: Vec<_> = bot
        .sessions
        .iter()
        .filter(|session| {
            use SessionStatus::*;
            matches!(session_status(app, &chat.at, session), NeedsYou | Working | Starting)
        })
        .collect();
    open.sort_by_key(|session| session.started_at);
    for session in open {
        let started = replies.iter().position(|reply| said_at(reply) >= session.started_at.0);
        let named = replies.iter().rposition(|reply| {
            said_at(reply) >= session.started_at.0
                && words(reply).is_some_and(|it| it.text.contains(&*session.thread_id))
        });
        match named.or(started) {
            Some(index) => by_reply[index].push(session.thread_id.clone()),
            None => trailing.push(session.thread_id.clone()),
        }
    }
    (by_reply, trailing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bubble(id: &str, mine: bool) -> Row {
        Row::Message(Bubble { item: id.into(), mine, ..Bubble::default() })
    }

    #[test]
    fn new_leads_what_it_marks_and_the_rest_follows() {
        let rows = vec![(1, bubble("a", true)), (5, bubble("b", false))];
        let extras = vec![(5, Row::New), (5, Row::Stopped(5)), (9, Row::Stopped(9))];
        let placed: Vec<Row> = interleave(rows, extras).into_iter().map(|(_, row)| row).collect();
        let expected =
            [bubble("a", true), Row::New, bubble("b", false), Row::Stopped(5), Row::Stopped(9)];
        assert_eq!(placed, expected);
    }

    #[test]
    fn neighbours_from_one_side_join() {
        let mut rows = vec![bubble("a", false), bubble("b", false), Row::New, bubble("c", false)];
        group(&mut rows, None);
        let joins: Vec<_> = rows
            .iter()
            .filter_map(|row| match row {
                Row::Message(it) => Some((it.joins_above, it.joins_below)),
                _ => None,
            })
            .collect();
        assert_eq!(joins, [(false, true), (true, false), (false, false)]);
    }

    #[test]
    fn the_status_line_waits_under_the_users_message_unless_they_stopped_it() {
        let mut item = Item::default();
        item.id = "m".into();
        item.body = ItemBody::UserMessage(t3_store::UserMessage::default());
        let asked = Some((&item, true));
        assert!(status_row(&[], asked, None, None).is_some());
        assert_eq!(status_row(&[Row::Stopped(1)], asked, None, None), None);
        let working = status_row(&[Row::Stopped(1)], asked, None, Some(Step::Thinking));
        assert_eq!(working, Some(Row::Status { step: Some(Step::Thinking), failed: None }));
    }
}
