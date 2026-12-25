//! The closed section: a pet for each bot, with a badge when it wants something.

use rune::{El, Tx, el, row, text};
use t3_core::App;
use t3_prefs::{Arg, t};
use t3_ui::{font, motion};

use crate::data::{BotRef, bot, state};
use crate::model::Bot;
use crate::rules::{self, BotStatus};
use crate::{copy, list, pets};

const SIZE: f32 = 32.0;

pub fn view(app: &App, order: &[BotRef], shown: Option<&BotRef>) -> El {
    let pets = order.iter().filter_map(|at| Some(pet(app, at, bot(app, at)?, shown == Some(at))));
    row().key("strip").w_full().flex_wrap().gap(10.0).px(8.0).py(8.0).children(pets)
}

fn pet(app: &App, at: &BotRef, bot: &Bot, open: bool) -> El {
    let c = &app.colors;
    let status = rules::status(app, at, bot);
    let unread = rules::unread_of(app, at, bot);
    let machine = list::has_namesake(app, at, bot).then(|| copy::machine(app, at)).flatten();
    let news = || t(app, "{count} new", &[("count", Arg::from(unread as i64))]);
    let words =
        [Some(bot.name.clone()), machine, copy::status(app, at, &status), (unread > 0).then(news)];
    let label = words.into_iter().flatten().collect::<Vec<_>>().join(" · ");

    let hovered = crate::data::bots(app).hovered.as_ref() == Some(at);
    let drawn = pets::of_bot(app, at, &bot.pet, &rules::pet_state(app, at, bot, hovered), SIZE);
    let drawn = if status == BotStatus::Offline { drawn.opacity(0.5) } else { drawn };
    let badge = if status == BotStatus::NeedsYou {
        Some(needs_you(app))
    } else {
        (unread > 0).then(|| list::unread_badge(app, unread))
    };
    let badge = badge
        .map(|badge| row().absolute(0.0, -5.0).w(SIZE + 6.0).justify_end().inert().child(badge));
    let dot = open.then(|| {
        el().key("open")
            .absolute((SIZE - 4.0) / 2.0, SIZE + 2.0)
            .size(4.0, 4.0)
            .radius(2.0)
            .fill(c.accent)
            .transition(motion::pop())
    });
    let (press, over) = (at.clone(), at.clone());
    el().key(at.key())
        .size(SIZE, SIZE)
        .radius(8.0)
        .role("button")
        .label(label.clone())
        .help(label)
        .a11y_selected(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| list::go_to(app, tx, press.clone()))
        .on_hover_change(move |app: &mut App, on, tx: &mut Tx| {
            state(app).hovered = on.then(|| over.clone());
            if on && !rules::is_offline(app, &over) {
                pets::play(app, tx, &over, "greeting");
            }
        })
        .child(drawn.hover_scale(1.12))
        .children(dot)
        .children(badge)
        .animate_layout()
}

fn needs_you(app: &App) -> El {
    row()
        .key("needs-you")
        .size(16.0, 16.0)
        .radius(8.0)
        .center()
        .items_center()
        .fill(app.colors.attention)
        .transition(motion::pop())
        .child(text("!").font(font::MICRO).color(app.colors.canvas))
}
