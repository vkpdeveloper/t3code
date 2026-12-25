//! What the bot does right now and what waits for the user.

use rune::{Color, El, Tx, col, row, text};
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
        .radius(6.0)
        .child(mark)
        .child(
            col()
                .min_w(0.0)
                .grow(1.0)
                .child(text(title.clone()).font(font::ROW).color(c.text).truncate())
                .children(detail.map(|(words, tint)| {
                    text(words.clone()).font(font::TINY).color(tint).truncate().help(words)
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
        .hover_fill(app.colors.row_hover)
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
    let works = store.thread(&thread).is_some_and(|it| it.active_run_id.is_some());
    if !works && !bot.paused && helpers.is_empty() {
        return None;
    }
    let paused = bot.paused.then(|| {
        let words = t_in(app, "a bot's status", "Paused", &[]);
        let mark = icon(Icon::Pause, 14.0).color(c.text_muted);
        line(app, "paused".into(), mark, words, None, None)
    });
    let working = works.then(|| {
        let step = detail.and_then(|detail| rules::step(detail));
        let since = store.thread(&thread).and_then(|it| it.working_since()).map(|at| at.0);
        let words = copy::status(app, at, &BotStatus::Working { step, since }).unwrap_or_default();
        let pet = pets::avatar(app, &at.environment, &bot.pet, "thinking", 16.0);
        line(app, "working".into(), pet, words, None, None)
    });
    let helpers = helpers.into_iter().map(|helper| {
        let mark = icon(Icon::CornerDownRight, 14.0).color(c.text_muted);
        let title = helper_title(app, helper);
        let key = format!("helper-{}", helper.id);
        line(app, key, mark, title, None, helper_thread(at, helper))
    });
    let rows = paused.into_iter().chain(working).chain(helpers);
    Some(section(app, "now", t(app, "Now", &[]), None).children(rows))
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
