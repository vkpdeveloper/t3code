//! What the bot does right now and what waits for the user.

use rune::{Color, El, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, t, t_in};
use t3_store::{Id, Store, Subagent};
use t3_ui::{Icon, font, icon, motion};

use super::section;
use crate::data::{BotRef, bots, thread_of};
use crate::list::sessions_of;
use crate::model::Bot;
use crate::rules::{self, BotStatus, SessionStatus};
use crate::{chat, copy, events, ok_card, pets};

/// A row that may open something.
pub fn line(
    app: &App,
    key: String,
    mark: El,
    title: String,
    detail: Option<(String, Color)>,
    open: Option<ThreadRef>,
) -> El {
    let c = &app.colors;
    let line = row()
        .key(key)
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .child(mark)
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .child(text(title.clone()).font(font::ROW).color(c.text).truncate())
                .children(detail.map(|(words, tint)| {
                    text(words.clone()).font(font::SMALL).color(tint).truncate().help(words)
                })),
        );
    match open {
        Some(thread) => pressed(app, line, title).on_press(events::open_thread(thread)),
        None => line,
    }
}

fn pressed(app: &App, line: El, label: String) -> El {
    line.role("link")
        .label(label)
        .hover_fill(app.colors.hover())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, app.colors.focus)
}

pub fn helper_title(app: &App, helper: &Subagent) -> String {
    let own = helper.title.clone().filter(|title| !title.trim().is_empty());
    own.unwrap_or_else(|| t_in(app, "a child agent with no title", "Helper", &[]))
}

pub fn helper_thread(at: &BotRef, helper: &Subagent) -> Option<ThreadRef> {
    let thread = helper.child_thread_id.clone()?;
    Some(ThreadRef { environment: at.environment.clone(), thread })
}

/// The bot itself, over everything about it. Pressing its pet strokes it.
pub fn portrait(app: &App, at: &BotRef, bot: &Bot) -> El {
    let c = &app.colors;
    let store = app.get::<Store>();
    let thread = thread_of(at, bot);
    let asks = t3_requests::waiting(app, &thread);
    let works = store.thread(&thread).is_some_and(|it| it.active_run_id.is_some());
    let status = if works && !asks {
        let step = store.detail(&thread).and_then(rules::step);
        let since = store.thread(&thread).and_then(|it| it.working_since()).map(|at| at.0);
        BotStatus::Working { step, since }
    } else {
        rules::status(app, at, bot)
    };
    // What else waits for the user has its own place below.
    let label = copy::status(app, at, &status).filter(|_| asks || status != BotStatus::NeedsYou);
    let words: Vec<String> = label.into_iter().chain(crate::header::muted(app, bot)).collect();
    let tint = match status {
        BotStatus::Working { .. } => c.link,
        BotStatus::NeedsYou if asks => c.attention,
        _ => c.text_muted,
    };
    let words = (!words.is_empty())
        .then(|| motion::label(words.join(" · "), font::SMALL, tint).key("status"));
    let (stroked, over, pet) = (at.clone(), at.clone(), bot.pet.clone());
    let state = rules::pet_state(app, at, bot, false);
    let pet = el()
        .key("portrait-pet")
        .radius(16.0)
        .role("button")
        .label(t_in(app, "stroke a bot's pet", "Pet", &[]))
        .focusable(true)
        .press_on_return()
        .press_scale(0.92)
        .focus_ring(1.5, 2.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let motion = pets::care_motion(app, &stroked, &pet, false);
            pets::play(app, tx, &stroked, motion);
        })
        .on_hover_change(move |app: &mut App, on, tx: &mut Tx| {
            if on {
                pets::play(app, tx, &over, "greeting");
            }
        })
        .child(pets::of_bot(app, at, &bot.pet, &state, 72.0));
    let name = text(bot.name.clone()).font(font::HEADING).color(c.text).wrap().max_lines(2);
    col()
        .key("portrait")
        .w_full()
        .px(40.0)
        .pt(20.0)
        .items_center()
        .gap(2.0)
        .child(pet)
        .child(name.align(rune::Align::Center).pt(6.0))
        .children(words)
}

/// The helpers the bot has at work.
pub fn view(app: &App, at: &BotRef, bot: &Bot) -> Option<El> {
    let c = &app.colors;
    let store = app.get::<Store>();
    let thread = thread_of(at, bot);
    let detail = store.detail(&thread);
    let helpers: Vec<_> = detail
        .iter()
        .flat_map(|detail| &detail.subagents)
        .filter(|helper| helper.status.is_active())
        .collect();
    if helpers.is_empty() {
        return None;
    }
    let helpers = helpers.into_iter().map(|helper| {
        let mark = icon(Icon::CornerDownRight, 14.0).color(c.text_muted);
        let title = helper_title(app, helper);
        let key = format!("helper-{}", helper.id);
        line(app, key, mark, title, None, helper_thread(at, helper))
    });
    Some(section(app, "now", t(app, "Now", &[]), None).children(helpers))
}

pub fn needs_you(app: &App, at: &BotRef, bot: &Bot) -> Option<El> {
    let c = &app.colors;
    let chat = bots(app).chat.as_ref()?;
    let cards: Vec<_> = chat.cards.iter().filter(|card| card.answered_at.is_none()).collect();
    let sessions = sessions_of(app, at, bot);
    let waiting = sessions.iter().filter(|it| it.status == SessionStatus::NeedsYou);
    let waiting: Vec<_> = waiting.collect();
    let oks = bot.pending_oks.max(cards.len() as u32);
    if oks == 0 && waiting.is_empty() {
        return None;
    }
    let mark = || icon(Icon::TriangleAlert, 14.0).color(c.attention);
    let counted = (oks > 0 && cards.is_empty()).then(|| {
        let count = [("count", Arg::from(i64::from(oks)))];
        let words = t(app, "{count} waiting for your OK", &count);
        line(app, "oks".into(), mark(), words, None, None)
    });
    let cards = cards.into_iter().enumerate().map(|(index, card)| {
        let id: Id = card.id.clone();
        let title = line(app, "title".into(), mark(), card.title.clone(), None, None);
        let title =
            pressed(app, title, card.title.clone()).on_press(move |_: &mut App, tx: &mut Tx| {
                tx.scroll_center_in(chat::LIST, format!("card-{id}"));
            });
        let card = col()
            .key(format!("card-{}", card.id))
            .w_full()
            .child(title)
            .child(col().w_full().pl(30.0).pb(6.0).child(ok_card::answer(app, chat, card)));
        motion::list_item(card, index)
    });
    let waiting = waiting.into_iter().map(|shown| {
        let session = shown.session;
        let mark = events::session_mark(app, shown.status, None);
        let open = rules::session_ref(at, session);
        line(
            app,
            format!("waits-{}", session.thread_id),
            mark,
            shown.title.clone(),
            None,
            Some(open),
        )
    });
    let rows = counted.into_iter().chain(cards).chain(waiting);
    Some(section(app, "needs-you", t(app, "Needs you", &[]), None).children(rows))
}
