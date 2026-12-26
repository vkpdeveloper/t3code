//! The open chat: its rows, stuck to the newest, and the composer or what the bot asks.

use std::cell::RefCell;

use rune::{Cx, El, GrowthSpec, ScrollSpec, TextStyle, Transition, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{Arg, t, tr};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, busy, error_state, font, motion};

use crate::data::{BotRef, Chat, bot, bots, state};
use crate::model::Bot;
use crate::rows::{self, Row};
use crate::{bubbles, composer, events, ok_card, pets, rules};

pub const LIST: &str = "bot-chat";
/// What people and bots say.
pub const WORDS: TextStyle = TextStyle::new(13.5, 400.0).lh(21.6);
const WIDTH: f32 = 768.0;

/// Scrolls to a message.
pub fn reveal(app: &mut App, tx: &mut Tx, item: &str) {
    let Some(rows) = rows::rows(app) else { return };
    let row = rows.rows.iter().find(|(_, row)| {
        matches!(row, Row::Message(bubble) if &*bubble.item == item || &*bubble.message == item)
    });
    scroll_to(app, tx, row.map(|(key, _)| key.clone()));
}

/// Scrolls to what a run said last, or to why it failed.
pub fn reveal_run(app: &mut App, tx: &mut Tx, run: &str) {
    let Some(rows) = rows::rows(app) else { return };
    let Some(chat) = &bots(app).chat else { return };
    let detail = app.get::<Store>().detail(&chat.thread);
    let said_by = |bubble: &rows::Bubble| {
        let item = detail.and_then(|detail| detail.item(&bubble.item));
        !bubble.mine && item.is_some_and(|item| item.run_id.as_deref() == Some(run))
    };
    let row = rows.rows.iter().rev().find(|(_, row)| match row {
        Row::Message(bubble) => said_by(bubble),
        Row::Failed(failed) => &*failed.run == run,
        _ => false,
    });
    scroll_to(app, tx, row.map(|(key, _)| key.clone()));
}

fn scroll_to(app: &mut App, tx: &mut Tx, key: Option<String>) {
    match key {
        Some(key) => tx.scroll_center_in(LIST, key),
        None => {
            let title = t(app, "It is further back in the chat", &[]);
            t3_ui::toast(app, tx, t3_ui::Toast::info(title));
        }
    }
}

pub fn view(app: &App, cx: &mut Cx<App>, chat: &Chat) -> El {
    let asks = t3_requests::waiting(app, &chat.thread);
    let bottom =
        if asks { t3_requests::card(app, cx, &chat.thread) } else { composer::view(app, cx, chat) };
    let bottom = col()
        .key("bottom")
        .w_full()
        .max_w(WIDTH)
        .self_center()
        .px(16.0)
        .pb(16.0)
        .pt(4.0)
        .child(bottom);
    col().w_full().grow(1.0).min_h(0.0).child(list(app, cx, chat)).child(bottom)
}

fn list(app: &App, cx: &mut Cx<App>, chat: &Chat) -> El {
    let store = app.get::<Store>();
    let detail = store.detail(&chat.thread);
    let Some(detail) = detail.filter(|detail| detail.is_loaded()) else {
        let middle = el().grow(1.0).w_full().min_h(0.0).center().items_center();
        if rules::is_offline(app, &chat.at) {
            return middle;
        }
        return match detail.map(|it| &it.state) {
            Some(t3_store::DetailState::Failed(why)) => {
                let thread = chat.thread.clone();
                let title = t(app, "Could not load the chat", &[]);
                middle.child(error_state(app, &title, why, move |app: &mut App, _: &mut Tx| {
                    t3_store::close_thread(app, &thread);
                    t3_store::open_thread(app, &thread);
                }))
            }
            // Fading out, it would lie over the messages that arrived.
            _ => middle.child(busy(app, t(app, "Loading", &[]))).transition(Transition::none()),
        };
    };
    let Some(built) = rows::rows(app) else { return el().grow(1.0) };
    if let Some(at) = events::next_minute(app, chat) {
        cx.wake_at_unix(at);
    }
    let Some(bot) = bot(app, &chat.at) else { return el().grow(1.0) };
    if built.rows.is_empty() && !detail.has_older() {
        return empty(app, &chat.at, bot);
    }
    let (keys, rows) = (built.clone(), built);
    let count = rows.rows.len();
    let cx = RefCell::new(cx.retype::<App>());
    let list = col()
        .key("rows")
        .w_full()
        .max_w(WIDTH)
        .self_center()
        .px(16.0)
        .pt(16.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            72.0,
            move |_: &App, index| keys.rows[index].0.clone().into(),
            move |app: &App, index| {
                let row = draw(app, &mut cx.borrow_mut(), &rows.rows, index);
                // Virtual rows are placed by their own edges, so each fills the column.
                col().w_full().child(row)
            },
        );
    col()
        .key(LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::stick_bottom())
        .on_near_top(400.0, |app: &mut App, near| {
            let chat = bots(app).chat.as_ref().filter(|_| near);
            if let Some(thread) = chat.map(|chat| chat.thread.clone()) {
                t3_store::load_older(app, &thread);
            }
        })
        .child(list)
}

fn draw(app: &App, cx: &mut Cx<App>, rows: &[(String, Row)], index: usize) -> El {
    let c = &app.colors;
    let Some(chat) = &bots(app).chat else { return el() };
    let small = |words: String| text(words).font(font::SMALL).color(c.text_muted);
    match &rows[index].1 {
        Row::Older => older(app, chat),
        Row::Time(at) => row()
            .w_full()
            .center()
            .pt(8.0)
            .pb(12.0)
            .child(small(tr(app).separator(*at, t3_prefs::now_ms()))),
        Row::New => {
            let line = || el().h(1.0).grow(1.0).fill(c.accent.alpha(0.4));
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .pt(4.0)
                .pb(14.0)
                .child(line())
                .child(text(t(app, "New", &[])).font(font::TINY_MEDIUM).color(c.accent))
                .child(line())
        }
        Row::Message(bubble) => bubbles::message(app, cx, chat, bubble),
        Row::Sending(id) => {
            let store = app.get::<Store>();
            let message = store.sending(&chat.thread).find(|it| it.id == *id);
            let above = index.checked_sub(1).is_some_and(|above| match &rows[above].1 {
                Row::Message(bubble) => bubble.mine,
                Row::Sending(_) => true,
                _ => false,
            });
            message.map_or_else(el, |message| bubbles::sending(app, chat, message, above))
        }
        Row::Card(card) => ok_card::view(app, cx, chat, card),
        Row::Failed(failed) => events::failed(app, chat, failed),
        Row::Ended { session, title, failed, took } => {
            events::ended(app, session, title, *failed, *took)
        }
        Row::Stopped(at) => {
            let time = tr(app).time(*at);
            row().w_full().center().pb(12.0).child(small(t(
                app,
                "You stopped this · {time}",
                &[("time", Arg::from(time))],
            )))
        }
        Row::Sessions(threads) => events::sessions(app, chat, threads),
        Row::Status { step, failed } => events::status(app, chat, step.as_ref(), failed.as_ref()),
        Row::Choices(run, choices) => events::choices(app, run, choices),
    }
}

/// The place where what came before is loading, or failed to.
fn older(app: &App, chat: &Chat) -> El {
    let detail = app.get::<Store>().detail(&chat.thread);
    let error = detail.and_then(|detail| detail.older_error());
    let line = row().w_full().h(40.0).center().items_center();
    if error.is_none() {
        return line;
    }
    let retry = Button::new(t(app, "Try again", &[])).key("older").ghost().size(ButtonSize::Xs);
    line.child(
        retry
            .lead(Icon::RotateCcw)
            .on_press(|app: &mut App, _: &mut Tx| {
                let open = bots(app).chat.as_ref().map(|chat| chat.thread.clone());
                if let Some(thread) = open {
                    t3_store::load_older(app, &thread);
                }
            })
            .build(app),
    )
}

/// A bot nobody has written to: its pet and a few things to start with.
fn empty(app: &App, at: &BotRef, bot: &Bot) -> El {
    let c = &app.colors;
    let hello = t(app, "Say hello to {name}", &[("name", Arg::from(&*bot.name))]);
    let starters = rules::job_example(&bot.instructions)
        .into_iter()
        .chain([t(app, "What can you do?", &[]), t(app, "Do this every morning", &[])]);
    let buttons = starters.enumerate().map(|(index, words)| {
        let said = words.clone();
        let button = Button::new(words)
            .key(format!("starter-{index}"))
            .size(ButtonSize::Sm)
            .pill()
            .disabled(rules::is_offline(app, at))
            .on_press(move |app: &mut App, tx: &mut Tx| composer::say(app, tx, &said));
        motion::list_item(button.build(app), index)
    });
    let hovered = at.clone();
    let pet = pets::of_bot(app, at, &bot.pet, &rules::pet_state(app, at, bot, false), 96.0)
        .key("empty-pet")
        .on_hover_change(move |app: &mut App, over, tx: &mut Tx| {
            if over {
                pets::play(app, tx, &hovered, "greeting");
            }
        });
    col()
        .key("empty")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(24.0)
        .gap(16.0)
        .center()
        .items_center()
        .child(pet)
        .child(text(hello).font(font::HEADING).color(c.text).truncate())
        .child(row().flex_wrap().justify_center().gap(8.0).max_w(520.0).children(buttons))
}

/// Opens or closes a failure's own words.
pub fn explain(app: &mut App, tx: &mut Tx, id: &t3_store::Id) {
    if let Some(chat) = &mut state(app).chat {
        if !chat.explained.remove(id) {
            chat.explained.insert(id.clone());
        }
        chat.revision += 1;
        tx.animated();
    }
}
