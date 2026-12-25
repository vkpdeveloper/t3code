//! Which bot a thread belongs to: the tag in the thread's header, and the mark on its row.

use rune::{El, Side, Tx, row, text};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, t};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, font, menu};

use crate::data::{self, BotRef, bots, change, state};
use crate::model::{Bot, BotSession};
use crate::{dialogs, list, pets, rules};

/// The bot that started or watches a thread. A watching one wins, so its tag can stop the watch.
fn owner<'a>(app: &'a App, thread: &ThreadRef) -> Option<(BotRef, &'a Bot, &'a BotSession)> {
    let mut first = None;
    for (at, bot) in data::all(app) {
        let Some(session) = rules::session_of(&at, bot, thread) else { continue };
        if session.watching {
            return Some((at, bot, session));
        }
        if first.is_none() && session.is_started_by_bot() {
            first = Some((at, bot, session));
        }
    }
    first
}

fn words(app: &App, bot: &Bot, session: &BotSession) -> String {
    let words = if session.watching { "{name} is watching" } else { "Started by {name}" };
    t(app, words, &[("name", Arg::from(&*bot.name))])
}

/// "Started by Bolt" or "Bolt is watching" for a thread's header. Pressing it opens the bot.
pub fn started_by_tag(app: &App, thread: &ThreadRef) -> Option<El> {
    let (at, bot, session) = owner(app, thread)?;
    let c = &app.colors;
    let label = words(app, bot, session);
    let to = at.clone();
    let link = row()
        .key("bot-owner")
        .items_center()
        .gap(4.0)
        .px(4.0)
        .h(20.0)
        .radius(4.0)
        .role("link")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .hover_group()
        .on_press(move |app: &mut App, tx: &mut Tx| list::go_to(app, tx, to.clone()))
        .child(pets::avatar(app, &at.environment, &bot.pet, "idle", 16.0))
        .child(text(label).font(font::SMALL).color(c.text_muted).group_color(c.text));
    if !session.watching {
        return Some(link);
    }
    let goal = session.goal.as_deref().map(str::to_owned).unwrap_or_else(|| {
        t(app, "No goal. It follows up when the session stops or needs input.", &[])
    });
    let link = link.help(goal).help_side(Side::Bottom);
    Some(row().key("bot-watching").items_center().child(link).child(actions(app, thread, &at)))
}

fn actions(app: &App, thread: &ThreadRef, at: &BotRef) -> El {
    let trigger = Button::icon(Icon::ChevronDown, t(app, "Watch actions", &[]))
        .key("bot-watch-actions")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .tooltip_side(Side::Bottom)
        .build(app);
    let (editing, edited) = (at.clone(), thread.clone());
    let (stopping, stopped) = (at.clone(), thread.clone());
    menu(app, "bot-watch-menu", trigger, |menu| {
        menu.placement(Placement::BottomStart)
            .item(MenuItem::new(t(app, "Edit goal", &[])).icon(Icon::Pencil).on_select(
                move |app: &mut App, tx: &mut Tx| {
                    dialogs::watch::open(app, tx, &edited, Some(&editing));
                },
            ))
            .item(
                MenuItem::new(t(app, "Stop watching", &[]))
                    .icon(Icon::EyeOff)
                    .disabled(bots(app).unwatching.contains(thread))
                    .on_select(move |app: &mut App, _: &mut Tx| stop(app, &stopping, &stopped)),
            )
    })
}

fn stop(app: &mut App, at: &BotRef, thread: &ThreadRef) {
    if !state(app).unwatching.insert(thread.clone()) {
        return;
    }
    let payload = json!({ "threadId": thread.thread });
    let thread = thread.clone();
    change(app, at, "bots.stopWatching", payload, "Could not stop watching", move |app, tx, _| {
        state(app).unwatching.remove(&thread);
        tx.animated();
    });
}

/// The bot's pet before the title of a thread's row. The row itself opens the thread.
pub fn started_by_mark(app: &App, thread: &ThreadRef) -> Option<El> {
    let (at, bot, session) = owner(app, thread)?;
    let label = words(app, bot, session);
    let pet = pets::avatar(app, &at.environment, &bot.pet, "idle", 14.0).label(label.clone());
    Some(pet.help(label).help_side(Side::Right))
}
