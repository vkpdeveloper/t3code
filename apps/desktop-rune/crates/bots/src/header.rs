//! The bar above a bot's chat: who it is, what it does now and what can be done with it.

use rune::{Cx, El, Side, Tx, col, el, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{Arg, t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Icon, MenuItem, Placement, confirm, font, menu, motion,
};

use crate::data::{BotRef, change};
use crate::dialogs;
use crate::model::Bot;
use crate::{copy, details, events, list, pet_jobs, pets, rules};

pub const HEIGHT: f32 = 52.0;
const UNDO: &str = "bot-undo";

/// The bar on the bots page.
pub fn view(app: &App, cx: &Cx<App>, at: &BotRef, bot: &Bot, details_open: bool) -> El {
    let toggle = Button::icon(Icon::PanelRight, t(app, "Toggle thread details panel", &[]))
        .key("bot-details")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip_side(Side::Bottom)
        .pressed(details_open)
        .on_press(move |app: &mut App, tx: &mut Tx| details::set_open(app, tx, !details_open))
        .build(app);
    let line = row().w_full().h(HEIGHT).items_center().child(bar(
        app,
        at,
        bot,
        Shows::Chat { details_open },
        toggle,
    ));
    t3_sidebar_chrome::fit_bar(app, cx, "bot-header", [16.0, 12.0], line)
}

/// What is under the bar.
#[derive(Clone, Copy, PartialEq)]
pub enum Shows {
    Chat {
        details_open: bool,
    },
    /// Everything the bot did, as a plain thread.
    Work,
}

/// The bar's content, around the caller's own button for the details.
pub fn bar(app: &App, at: &BotRef, bot: &Bot, shows: Shows, details: El) -> El {
    let c = &app.colors;
    // The open details say the same beside it.
    let alone = shows != Shows::Chat { details_open: true };
    let status = copy::status(app, at, &rules::status(app, at, bot));
    let words: Vec<String> = status.into_iter().chain(muted(app, bot)).collect();
    let words = (alone && !words.is_empty()).then(|| {
        col().min_w(0.0).shrink().child(motion::label(words.join(" · "), font::SMALL, c.text_muted))
    });
    row()
        .key("bot-bar")
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .gap(8.0)
        .child(name(app, at, bot, shows))
        .children(words)
        .children(pet_jobs::line(app, at, &bot.pet).filter(|_| alone))
        .child(el().grow(1.0))
        .child(tools(app, at, bot, shows, details))
}

pub fn muted(app: &App, bot: &Bot) -> Option<String> {
    bot.muted.then(|| t_in(app, "a bot's notifications are off", "Muted", &[]))
}

fn name(app: &App, at: &BotRef, bot: &Bot, shows: Shows) -> El {
    let c = &app.colors;
    let over = at.clone();
    let state = rules::pet_state(app, at, bot, false);
    row()
        .key("bot-name")
        // Keeps its room: what the bot does now is cut first when the bar is narrow.
        .max_w(208.0)
        .h(36.0)
        .items_center()
        .gap(8.0)
        .pl(4.0)
        .pr(8.0)
        .radius(8.0)
        .hover_fill(c.hover())
        .role("button")
        .label(bot.name.clone())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| match shows {
            Shows::Chat { details_open } => details::set_open(app, tx, !details_open),
            Shows::Work => {
                app.run_command("threadPanel.toggle", tx);
            }
        })
        .on_hover_change(move |app: &mut App, on, tx: &mut Tx| {
            if on {
                pets::play(app, tx, &over, "greeting");
            }
        })
        .child(pets::of_bot(app, at, &bot.pet, &state, 28.0))
        .child(text(bot.name.clone()).font(font::HEADING).color(c.text).truncate())
}

fn tools(app: &App, at: &BotRef, bot: &Bot, shows: Shows, details: El) -> El {
    let offline = rules::is_offline(app, at);
    let tool = |button: Button| {
        button
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .tooltip_side(Side::Bottom)
            .build(app)
    };
    let (mute, bell) = match bot.muted {
        true => (t_in(app, "turns a bot's notifications back on", "Unmute", &[]), Icon::Bell),
        false => (t_in(app, "turns a bot's notifications off", "Mute", &[]), Icon::BellOff),
    };
    let (pause, play) = match bot.paused {
        true => (t(app, "Resume bot", &[]), Icon::Play),
        false => (t(app, "Pause bot", &[]), Icon::Pause),
    };
    let to_show = at.clone();
    let show_chat = (shows == Shows::Work).then(|| {
        Button::new(t(app, "Show chat", &[]))
            .key("show-chat")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .on_press(move |app: &mut App, tx: &mut Tx| list::go_to(app, tx, to_show.clone()))
            .build(app)
    });
    let (to_mute, muted) = (at.clone(), bot.muted);
    let (to_pause, paused) = (at.clone(), bot.paused);
    row()
        .items_center()
        .gap(2.0)
        .children(show_chat)
        .child(tool(
            Button::icon(bell, mute)
                .key("bot-mute")
                .disabled(offline)
                .on_press(move |app: &mut App, _: &mut Tx| set_muted(app, &to_mute, !muted)),
        ))
        .child(tool(
            Button::icon(play, pause)
                .key("bot-pause")
                .disabled(offline)
                .on_press(move |app: &mut App, _: &mut Tx| set_paused(app, &to_pause, !paused)),
        ))
        .child(details)
        .child(more(app, at, bot, shows, offline))
}

fn more(app: &App, at: &BotRef, bot: &Bot, shows: Shows, offline: bool) -> El {
    let trigger = Button::icon(Icon::Ellipsis, t(app, "More", &[]))
        .key("bot-more")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip_side(Side::Bottom)
        .build(app);
    let care = |feeding: bool| {
        let (at, pet) = (at.clone(), bot.pet.clone());
        move |app: &mut App, tx: &mut Tx| {
            let motion = pets::care_motion(app, &at, &pet, feeding);
            pets::play(app, tx, &at, motion);
        }
    };
    let with = |run: fn(&mut App, &mut Tx, &BotRef)| {
        let at = at.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &at)
    };
    menu(app, "bot-menu", trigger, |menu| {
        let feed = t_in(app, "give a bot's pet a treat", "Feed", &[]);
        let stroke = t_in(app, "stroke a bot's pet", "Pet", &[]);
        let item = |icon, label: String| MenuItem::new(label).icon(icon);
        let menu =
            menu.placement(Placement::BottomEnd)
                .item(item(Icon::Bone, feed).on_select(care(true)))
                .item(item(Icon::HandHeart, stroke).on_select(care(false)))
                .item(
                    item(Icon::PawPrint, t(app, "Teach a motion", &[]))
                        .disabled(offline)
                        .on_select(with(dialogs::teach::open)),
                )
                .separator()
                .item(
                    item(Icon::Settings, t(app, "Bot settings", &[]))
                        .disabled(offline)
                        .on_select(with(dialogs::settings::open)),
                )
                .item(match shows {
                    Shows::Chat { .. } => {
                        item(Icon::ListTree, t(app, "Show work", &[])).on_select(events::show_work)
                    }
                    Shows::Work => item(Icon::MessagesSquare, t(app, "Show chat", &[]))
                        .on_select(with(show_chat)),
                })
                .item(
                    item(Icon::Eraser, t(app, "Clear chat", &[]))
                        .disabled(offline)
                        .on_select(with(ask_clear)),
                )
                .item(item(Icon::Monitor, t(app, "Put on desktop", &[])).on_select(with(
                    |app, tx, at| t3_pets::put_bot_on_desktop(app, tx, &at.environment, &at.bot),
                )));
        // Both work on the open thread, which the bots page does not have.
        if shows == Shows::Work {
            let command = |icon, label: &str, command: &'static str| {
                item(icon, t(app, label, &[]))
                    .shortcut(t3_prefs::keys::label(app, command).unwrap_or_default())
                    .on_select(move |app: &mut App, tx: &mut Tx| {
                        app.run_command(command, tx);
                    })
            };
            menu.separator()
                .item(command(Icon::PanelRight, "Toggle right panel", "rightPanel.toggle"))
                .item(command(Icon::TextSearch, "Find in thread", "chat.find"))
        } else {
            menu
        }
    })
}

fn show_chat(app: &mut App, tx: &mut Tx, at: &BotRef) {
    list::go_to(app, tx, at.clone());
}

fn set_muted(app: &App, at: &BotRef, muted: bool) {
    let failed = if muted { "Could not mute the bot" } else { "Could not unmute the bot" };
    let undo = at.clone();
    change(app, at, "bots.update", json!({ "muted": muted }), failed, move |app, tx, done| {
        if done && muted {
            let words = t(app, "Muted. It can still ask for your OK.", &[]);
            events::undoable(app, tx, UNDO, words, move |app, _| set_muted(app, &undo, false));
        }
    });
}

fn set_paused(app: &App, at: &BotRef, paused: bool) {
    let failed = if paused { "Could not pause the bot" } else { "Could not resume the bot" };
    let undo = at.clone();
    change(app, at, "bots.setPaused", json!({ "paused": paused }), failed, move |app, tx, done| {
        if done && paused {
            let words = t(app, "Paused. It won't start anything until you resume.", &[]);
            events::undoable(app, tx, UNDO, words, move |app, _| set_paused(app, &undo, false));
        }
    });
}

fn ask_clear(app: &mut App, tx: &mut Tx, at: &BotRef) {
    let Some(bot) = crate::data::bot(app, at) else { return };
    let words = "Clear {name}'s chat? The whole conversation is deleted and it starts fresh. \
                 Its settings, routines, files and memory stay.";
    let question = t(app, words, &[("name", Arg::from(&*bot.name))]);
    // The first sentence asks; the rest says what happens.
    let (title, body) = question.split_once("? ").map_or((&*question, ""), |it| it);
    let title = if body.is_empty() { title.to_owned() } else { format!("{title}?") };
    let at = at.clone();
    let ask = Confirm::new(title).body(body).action(t(app, "Clear chat", &[])).danger().on_confirm(
        move |app, _| {
            change(app, &at, "bots.clearChat", json!({}), "Could not clear the chat", |_, _, _| {});
        },
    );
    confirm(app, tx, ask);
}
