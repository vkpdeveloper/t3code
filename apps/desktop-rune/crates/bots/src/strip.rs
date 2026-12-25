//! The closed section: a small pet for each bot beside the heading, with a dot when it wants
//! something.

use rune::{El, Tx, el, row};
use t3_core::App;
use t3_prefs::{Arg, t, tr};
use t3_ui::{font, motion, status_dot};

use crate::data::{BotRef, bot, state};
use crate::model::Bot;
use crate::rules::{self, BotStatus};
use crate::{copy, list, pets};

const SIZE: f32 = 20.0;
/// As many as fit beside the heading in the narrowest sidebar.
const PETS: usize = 5;

pub fn view(app: &App, order: &[BotRef], shown: Option<&BotRef>) -> El {
    let pets = order.iter().take(PETS);
    let pets = pets.filter_map(|at| Some(pet(app, at, bot(app, at)?, shown == Some(at))));
    let hidden = order.len().saturating_sub(PETS);
    let more = (hidden > 0).then(|| {
        let words = format!("+{}", tr(app).count(hidden as i64));
        rune::text(words).font(font::SMALL).color(app.colors.text_faint)
    });
    row().key("strip").items_center().gap(4.0).children(pets).children(more)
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
    let dot = match status {
        BotStatus::NeedsYou => Some(c.attention),
        _ => (unread > 0).then_some(c.accent),
    };
    // Its rim, in the colour of the page, keeps it apart from the pet.
    let dot = dot.map(|color| {
        let rim = row().key("dot").absolute(SIZE - 6.0, 0.0).size(10.0, 10.0).center();
        let rim = rim.radius(5.0).fill(c.canvas).transition(motion::pop());
        rim.inert().child(status_dot(color, 6.0))
    });
    let (press, over) = (at.clone(), at.clone());
    let button = el()
        .key(at.key())
        .size(SIZE + 4.0, SIZE + 4.0)
        .px(2.0)
        .py(2.0)
        .radius(6.0)
        .role("button")
        .label(label.clone())
        .help(label)
        .a11y_selected(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 0.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| list::go_to(app, tx, press.clone()))
        .on_hover_change(move |app: &mut App, on, tx: &mut Tx| {
            state(app).hovered = on.then(|| over.clone());
            if on && !rules::is_offline(app, &over) {
                pets::play(app, tx, &over, "greeting");
            }
        })
        .child(drawn.hover_scale(1.12))
        .children(dot)
        .animate_layout();
    if open { button.fill(c.accent_soft()) } else { button }
}
