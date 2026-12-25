//! What stands between the messages: what the bot does now, what failed, the sessions it started
//! and the answers it offers.

use rune::{Color, El, Transition, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, Route, ThreadRef, intent};
use t3_prefs::{Arg, server, t, t_in, tr};
use t3_store::{Id, ItemBody, NewMessage, RecoverLimit, SendMode, Status, Store};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Toast, font, icon, motion, toast};

use crate::data::{self, Chat, bot, change, state};
use crate::model::{BotSession, RunFailure};
use crate::rows::{Failed, session_title};
use crate::rules::{self, SessionStatus, Step};
use crate::{chat, composer, copy, pets};

const PILLS: usize = 3;

/// When a line that counts minutes of work changes next.
pub fn next_minute(app: &App, chat: &Chat) -> Option<i64> {
    let since = working_since(app, chat)?;
    let now = t3_prefs::now_ms();
    Some(since + ((now - since) / 60_000 + 1) * 60_000)
}

fn working_since(app: &App, chat: &Chat) -> Option<i64> {
    app.get::<Store>().thread(&chat.thread)?.working_since().map(|at| at.0)
}

fn pill(app: &App) -> El {
    row()
        .min_h(32.0)
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .px(12.0)
        .radius(16.0)
        .fill(app.colors.hover())
}

/// What the bot does now, or why the user got no answer. Keeps its height while it has neither,
/// so the reply that takes its place moves nothing.
pub fn status(app: &App, chat: &Chat, step: Option<&Step>, failed: Option<&Id>) -> El {
    let line = col().w_full().min_h(44.0).pb(12.0);
    if let Some(item) = failed {
        return line.child(no_answer(app, chat, item));
    }
    line.children(step.map(|step| working(app, chat, step)))
}

fn working(app: &App, chat: &Chat, step: &Step) -> El {
    let c = &app.colors;
    let Some(bot) = bot(app, &chat.at) else { return el() };
    let words = copy::step(app, &chat.at.environment, step);
    let minutes = copy::minutes(app, working_since(app, chat));
    let line = pill(app)
        .key("doing")
        .pl(6.0)
        .role("button")
        .label(words.clone())
        .help(t(app, "Show work", &[]))
        .hover_fill(c.row_highlight)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(show_work)
        .child(pets::of_bot(app, &chat.at, &bot.pet, rules::step_pet(step), 22.0))
        .child(motion::label(words, font::ROW, c.text_muted))
        .children(minutes.map(|minutes| {
            text(format!("· {minutes}")).key("minutes").font(font::ROW).color(c.text_faint)
        }));
    let thread = chat.thread.clone();
    let stop =
        Button::icon(Icon::Square, t(app, "Stop {name}", &[("name", Arg::from(&*bot.name))]))
            .key("stop")
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::Sm)
            .pill()
            .on_press(move |app: &mut App, tx: &mut Tx| {
                t3_store::interrupt(app, tx, &thread, None, |app: &mut App, tx: &mut Tx, done| {
                    if let Err(error) = done {
                        copy::say_failed(app, tx, "Could not stop the bot", &error);
                    }
                });
            });
    row()
        .key("working")
        .items_center()
        .gap(6.0)
        .transition(from_the_left())
        .child(line)
        .child(stop.build(app))
}

/// The bot's own side.
fn from_the_left() -> Transition {
    let arrive = Transition::opacity().combined(Transition::offset(-16.0, 6.0));
    Transition::asymmetric(arrive, Transition::opacity()).springs(motion::PANEL)
}

/// Opens the chat as a plain thread, with everything the bot did.
pub fn show_work(app: &mut App, tx: &mut Tx) {
    let Some(thread) = data::bots(app).chat.as_ref().map(|chat| chat.thread.clone()) else {
        return;
    };
    state(app).show_work = true;
    app.emit(tx, intent::Navigate(Route::Thread(thread)));
}

/// A line with the bot's pet, something that went wrong and what can be done about it.
fn trouble(
    app: &App,
    chat: &Chat,
    words: String,
    more: Option<(&Id, &str)>,
    do_next: Vec<Button>,
) -> El {
    let c = &app.colors;
    let pet = bot(app, &chat.at).map_or("", |bot| &bot.pet);
    let open = more.is_some_and(|(id, _)| chat.explained.contains(id));
    let details = more.map(|(id, _)| {
        let id = id.clone();
        Button::new(t(app, "Details", &[]))
            .key("details")
            .ghost()
            .size(ButtonSize::Xs)
            .chevron()
            .expanded(open)
            .on_press(move |app: &mut App, tx: &mut Tx| chat::explain(app, tx, &id))
    });
    let mut buttons: Vec<El> = Vec::new();
    for button in do_next {
        buttons.push(button.size(ButtonSize::Xs).build(app));
    }
    buttons.extend(details.map(|button| button.build(app)));
    let line = pill(app)
        .min_h(32.0)
        .py(5.0)
        .pl(6.0)
        .child(pets::avatar(app, &chat.at.environment, pet, "oops", 22.0))
        .child(text(words).font(font::ROW).color(c.text).wrap().shrink());
    col()
        .key("trouble")
        .max_w_frac(0.85)
        .items_start()
        .gap(6.0)
        .transition(from_the_left())
        .child(line)
        .children(
            (!buttons.is_empty()).then(|| {
                row().key("do").flex_wrap().items_center().gap(6.0).pl(6.0).children(buttons)
            }),
        )
        .children(more.map(|(_, message)| {
            let message = text(message.to_owned())
                .font(font::MONO)
                .color(c.text_muted)
                .selectable(true)
                .wrap_anywhere();
            motion::expand("message", open, el().pl(6.0).pt(2.0).child(message))
        }))
}

/// Why the message `item` got no answer.
fn no_answer(app: &App, chat: &Chat, item: &Id) -> El {
    let store = app.get::<Store>();
    let (Some(thread), Some(bot)) = (store.thread(&chat.thread), bot(app, &chat.at)) else {
        return el();
    };
    let detail = store.detail(&chat.thread);
    let run = detail.and_then(|it| it.latest_run()).filter(|run| run.status == Status::Failed);
    let Some(run) = run else { return el() };
    let message = thread.last_error.clone().unwrap_or_default();
    let reason = copy::failure_reason(thread.last_error_class.as_deref(), &message);
    let now = t3_prefs::now_ms();
    let resets = thread.usage_limit_reset_at.filter(|at| at.0 > now);
    let failure = RunFailure { reason: reason.into(), resets_at: resets, ..RunFailure::default() };
    let words = copy::failure(app, &chat.at, bot, &failure);
    let waits = if reason == "usage_limit" { resets } else { None };
    let other_model = thread.model_selection != run.model_selection;
    let resumes = thread.limit_recovery.as_ref().filter(|it| {
        it.run_id == run.id && Some(it.reset_at) == thread.usage_limit_reset_at && it.auto_resume
    });

    let mut buttons = Vec::new();
    let resume = |on: bool, label: String| {
        let (thread, run) = (chat.thread.clone(), run.id.clone());
        let reset_at = waits.unwrap_or_default();
        Button::new(label).key("resume").on_press(move |app: &mut App, tx: &mut Tx| {
            let recovery =
                RecoverLimit { run: run.clone(), reset_at, auto_resume: Some(on), snooze: None };
            let failed = "Could not change auto-resume";
            t3_store::recover_from_limit(
                app,
                tx,
                &thread,
                &recovery,
                move |app: &mut App, tx: &mut Tx, done| {
                    if let Err(error) = done {
                        copy::say_failed(app, tx, failed, &error);
                    }
                },
            );
        })
    };
    let mut line = words;
    if let Some(at) = waits.filter(|_| !other_model) {
        let time = ("time", Arg::from(tr(app).upcoming(at.0, now)));
        if resumes.is_some() {
            line = format!("{line} · {}", t(app, "Resumes {time}", &[time]));
            buttons.push(resume(false, t(app, "Cancel", &[])));
        } else {
            buttons.push(resume(true, t(app, "Try at {time}", &[time])));
        }
    } else {
        let item = item.clone();
        let again = Button::new(t(app, "Try again", &[]))
            .key("again")
            .lead(Icon::RotateCcw)
            .on_press(move |app: &mut App, tx: &mut Tx| ask_again(app, tx, &item));
        buttons.push(again);
    }
    if reason == "usage_limit" && !other_model {
        let at = chat.at.clone();
        buttons.push(Button::new(t(app, "Use another model", &[])).key("model").on_press(
            move |app: &mut App, tx: &mut Tx| crate::dialogs::settings::open(app, tx, &at),
        ));
    }
    if reason == "sign_in" {
        buttons.push(Button::new(t(app, "Sign in", &[])).key("sign-in").on_press(
            |app: &mut App, tx: &mut Tx| {
                app.emit(tx, intent::Navigate(Route::Settings("providers")));
            },
        ));
    }
    let more = (reason == "provider" && !message.is_empty()).then_some((&run.id, &*message));
    trouble(app, chat, line, more, buttons)
}

/// Sends the user's own message once more.
fn ask_again(app: &mut App, tx: &mut Tx, item: &Id) {
    let Some(chat) = &data::bots(app).chat else { return };
    let detail = app.get::<Store>().detail(&chat.thread);
    let Some(item) = detail.and_then(|detail| detail.item(item)) else { return };
    let ItemBody::UserMessage(message) = &item.body else { return };
    let again = NewMessage {
        attachments: message.attachments.clone(),
        context: message.context.clone(),
        mode: SendMode::default(),
        ..NewMessage::text(message.text.clone())
    };
    composer::deliver(app, tx, again, |_, _, _| {});
}

/// A run of the bot's own that failed, by what it was for.
pub fn failed(app: &App, chat: &Chat, failed: &Failed) -> El {
    let Some(bot) = bot(app, &chat.at) else { return el() };
    let failure = &failed.failure;
    let reason = copy::failure(app, &chat.at, bot, failure);
    let words = match &failure.about {
        Some(about) if &*failure.reason != "missed" => t(
            app,
            "{about} failed: {reason}",
            &[("about", Arg::from(&**about)), ("reason", Arg::from(reason))],
        ),
        _ => reason,
    };
    let can_retry = server::capability(app, &chat.at.environment, "botsRetry");
    let mut buttons = Vec::new();
    if failure.retryable && can_retry {
        let (at, run) = (chat.at.clone(), failed.run.clone());
        let button = Button::new(t(app, "Run again", &[]))
            .key("again")
            .lead(Icon::RotateCcw)
            .disabled(chat.asked.contains(&run))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                let payload = json!({ "runId": run });
                ask(app, tx, &at, &run, "bots.retryRun", payload, "Could not run it again");
            });
        buttons.push(button);
    }
    let shows = &*failure.reason == "provider" && !failure.message.is_empty();
    let more = shows.then_some((&failed.run, &*failure.message));
    el().w_full().pb(16.0).child(trouble(app, chat, words, more, buttons))
}

/// Calls the server about one thing in the chat, whose buttons wait until it answers.
pub fn ask(
    app: &mut App,
    tx: &mut Tx,
    at: &data::BotRef,
    id: &Id,
    method: &str,
    payload: serde_json::Value,
    failed: &'static str,
) {
    let mark = |app: &mut App, id: &Id, on: bool| {
        if let Some(chat) = &mut state(app).chat {
            if on {
                chat.asked.insert(id.clone())
            } else {
                chat.asked.remove(id)
            };
            chat.revision += 1;
        }
    };
    mark(app, id, true);
    tx.animated();
    let id = id.clone();
    change(app, at, method, payload, failed, move |app, tx, _| {
        mark(app, &id, false);
        tx.animated();
    });
}

/// A session the bot started has ended.
pub fn ended(app: &App, session: &ThreadRef, title: &str, failed: bool, took: Option<i64>) -> El {
    let c = &app.colors;
    let (mark, tint) = if failed { (Icon::X, c.error) } else { (Icon::Check, c.success) };
    let how = match took {
        _ if failed => t(app, "Failed", &[]),
        Some(ms) => t(app, "Done in {time}", &[("time", Arg::from(tr(app).duration(ms)))]),
        None => t(app, "Done", &[]),
    };
    let line = pill(app)
        .key("ended")
        .max_w_frac(0.85)
        .pr(4.0)
        .child(icon(mark, 14.0).color(tint))
        .child(text(title.to_owned()).font(font::ROW).color(c.text).truncate().shrink())
        .child(text(how).font(font::ROW).color(c.text_muted))
        .child(
            Button::new(t(app, "Open", &[]))
                .key("open")
                .ghost()
                .pill()
                .size(ButtonSize::Xs)
                .on_press(open_thread(session.clone()))
                .build(app),
        );
    row().w_full().pb(16.0).child(line)
}

pub fn open_thread(thread: ThreadRef) -> impl Fn(&mut App, &mut Tx) + 'static {
    move |app, tx| app.emit(tx, intent::Navigate(Route::Thread(thread.clone())))
}

/// Files show in the side panel, which belongs to the plain thread.
pub fn open_file(app: &mut App, tx: &mut Tx, thread: &ThreadRef, path: &str) {
    state(app).show_work = true;
    app.emit(tx, intent::Navigate(Route::Thread(thread.clone())));
    let panel = intent::Panel::File { path: path.to_owned(), line: None };
    app.emit(tx, intent::OpenPanel { thread: thread.clone(), panel });
}

/// How a session looks at a glance.
pub fn session_mark(app: &App, status: SessionStatus, activity: Option<&str>) -> El {
    let c = &app.colors;
    let drawn = |mark: Icon, tint: Color| icon(mark, 14.0).color(tint);
    let dot =
        || el().size(14.0, 14.0).center().items_center().child(t3_ui::status_dot(c.accent, 6.0));
    match status {
        SessionStatus::NeedsYou => drawn(Icon::CircleAlert, c.attention),
        SessionStatus::Done => drawn(Icon::Check, c.success),
        SessionStatus::Failed => drawn(Icon::X, c.error),
        SessionStatus::Stopped => drawn(Icon::Square, c.text_muted),
        SessionStatus::Starting => dot(),
        SessionStatus::Working => match activity {
            Some("running") => drawn(Icon::SquareTerminal, c.text_muted),
            Some("building") => drawn(Icon::Pencil, c.text_muted),
            Some("exploring") => drawn(Icon::Search, c.text_muted),
            Some("browsing") => drawn(Icon::Globe, c.text_muted),
            Some("waiting") => drawn(Icon::Hourglass, c.text_muted),
            _ => dot(),
        },
    }
}

/// The sessions the reply above is about, the ones that need the user first.
pub fn sessions(app: &App, chat: &Chat, threads: &[Id]) -> El {
    let Some(bot) = bot(app, &chat.at) else { return el() };
    let mut open: Vec<(&BotSession, SessionStatus)> = bot
        .sessions
        .iter()
        .filter(|session| threads.contains(&session.thread_id))
        .map(|session| (session, rules::session_status(app, &chat.at, session)))
        .collect();
    open.sort_by_key(|(_, status)| *status != SessionStatus::NeedsYou);
    let hidden = open.len().saturating_sub(PILLS);
    let pills = open.iter().take(PILLS).enumerate().map(|(index, (session, status))| {
        motion::list_item(session_pill(app, chat, session, *status), index)
    });
    let more = (hidden > 0).then(|| {
        Button::new(t(app, "+{count} more", &[("count", Arg::from(hidden as i64))]))
            .key("more")
            .ghost()
            .pill()
            .size(ButtonSize::Md)
            .on_press(|app: &mut App, tx: &mut Tx| crate::details::show_sessions(app, tx))
            .build(app)
    });
    row()
        .w_full()
        .max_w_frac(0.85)
        .flex_wrap()
        .items_center()
        .gap(6.0)
        .pb(20.0)
        .children(pills)
        .children(more)
}

fn session_pill(app: &App, chat: &Chat, session: &BotSession, status: SessionStatus) -> El {
    let c = &app.colors;
    let reference = rules::session_ref(&chat.at, session);
    let thread = app.get::<Store>().thread(&reference);
    let title = session_title(&session.title, thread.map_or("", |it| &it.title));
    let activity = rules::live_activity(app, &chat.at, session).map(|it| &**it);
    let doing = match activity.filter(|_| status == SessionStatus::Working) {
        Some(activity) => copy::step(app, &reference.environment, &rules::session_step(activity)),
        None => copy::session_status(app, status),
    };
    let since = thread.filter(|_| status == SessionStatus::Working);
    let since = since.and_then(|it| it.working_since()).map(|at| at.0);
    let parts = [Some(doing), copy::minutes(app, since), session.machine.clone()];
    let detail = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
    pill(app)
        .key(format!("session-{}", session.thread_id))
        .role("link")
        .label(format!("{title}, {detail}"))
        .hover_fill(c.row_highlight)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(open_thread(reference))
        .child(session_mark(app, status, activity))
        .child(text(title).font(font::ROW).color(c.text).truncate().shrink())
        .child(motion::label(detail, font::ROW, c.text_muted))
}

/// Answers the bot offers. One can be sent, once.
pub fn choices(app: &App, run: &Id, choices: &[String]) -> El {
    let buttons = choices.iter().enumerate().map(|(index, words)| {
        let (run, said) = (run.clone(), words.clone());
        let button = Button::new(words.clone())
            .key(format!("choice-{index}"))
            .kind(ButtonKind::Outline)
            .pill()
            .on_press(move |app: &mut App, tx: &mut Tx| composer::choose(app, tx, &run, &said));
        motion::list_item(button.build(app), index)
    });
    row().w_full().flex_wrap().gap(8.0).pb(16.0).children(buttons)
}

/// Says something changed and offers to take it back.
pub fn undoable(
    app: &mut App,
    tx: &mut Tx,
    key: &str,
    title: String,
    undo: impl Fn(&mut App, &mut Tx) + 'static,
) {
    let label = t_in(app, "takes back what was just done", "Undo", &[]);
    toast(app, tx, Toast::info(title).key(key).action(label, undo));
}
