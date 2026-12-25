//! Emoji on messages, one from the user and one from the bot at most per emoji.

use rune::{El, TextStyle, Tx, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{Arg, t};
use t3_store::Id;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Placement, Popover, font};

use crate::data::{Chat, bot, bots, change, state};
use crate::model::Reaction;

pub const POPOVER: &str = "bot-reactions";
const QUICK: [&str; 6] = ["👍", "❤️", "😂", "😮", "🙏", "🔥"];
const MORE: [&str; 40] = [
    "😀", "😊", "😍", "🥰", "😎", "🤔", "😅", "🤣", "😢", "😭", "😡", "🤯", "😴", "🥳", "🤩", "😬",
    "👏", "🙌", "👀", "💪", "🤝", "✌️", "👌", "🫡", "✅", "❌", "⚠️", "💯", "✨", "🎉", "🚀", "💡",
    "🐛", "🛠️", "📌", "⏳", "☕", "🍕", "💀", "🤷",
];

/// The message whose reaction bar is open.
#[derive(Clone)]
pub struct Reacting {
    pub message: Id,
    /// The bubble the bar floats over.
    pub anchor: String,
    pub more: bool,
}

#[derive(Debug, PartialEq)]
pub struct Pill<'a> {
    pub emoji: &'a str,
    pub by_user: bool,
    pub by_bot: bool,
}

/// One pill per emoji, in the order they came.
pub fn pills(reactions: &[Reaction]) -> Vec<Pill<'_>> {
    let mut pills: Vec<Pill> = Vec::new();
    for it in reactions {
        let index = pills.iter().position(|pill| pill.emoji == it.emoji).unwrap_or_else(|| {
            pills.push(Pill { emoji: &it.emoji, by_user: false, by_bot: false });
            pills.len() - 1
        });
        match &*it.by {
            "user" => pills[index].by_user = true,
            _ => pills[index].by_bot = true,
        }
    }
    pills
}

/// Who reacted, for a tooltip.
pub fn label(app: &App, name: &str, pills: &[Pill]) -> String {
    let who = |pill: &Pill| {
        let who = match (pill.by_user, pill.by_bot) {
            (true, true) => t(app, "You and {name}", &[("name", Arg::from(name))]),
            (true, false) => t(app, "You", &[]),
            _ => name.to_owned(),
        };
        let args = [("name", Arg::from(who)), ("emoji", Arg::from(pill.emoji))];
        t(app, "{name} reacted {emoji}", &args)
    };
    pills.iter().map(who).collect::<Vec<_>>().join(", ")
}

pub fn open(app: &mut App, tx: &mut Tx, message: Id, anchor: String) {
    if let Some(chat) = &mut state(app).chat {
        chat.reacting = Some(Reacting { message, anchor, more: false });
        t3_ui::open(app, tx, POPOVER);
    }
}

fn pick(app: &mut App, tx: &mut Tx, emoji: &str) {
    t3_ui::close(app, tx, POPOVER);
    let Some(chat) = &mut state(app).chat else { return };
    let Some(open) = &chat.reacting else { return };
    let message = open.message.clone();
    let (at, thread) = (chat.at.clone(), chat.thread.clone());
    let kept = chat.reactions.entry(message.clone()).or_default();
    let mine = |it: &Reaction| it.emoji == emoji && &*it.by == "user";
    let on = !kept.iter().any(mine);
    let before = kept.clone();
    if on {
        kept.push(Reaction { message_id: message.clone(), emoji: emoji.into(), by: "user".into() });
    } else {
        kept.retain(|it| !mine(it));
    }
    chat.revision += 1;
    tx.animated();
    let payload = json!({
        "threadId": thread.thread,
        "messageId": message,
        "emoji": emoji,
        "on": on,
    });
    change(app, &at, "bots.reactToMessage", payload, "Could not react", move |app, tx, done| {
        let chat = state(app).chat.as_mut().filter(|chat| !done && chat.thread == thread);
        if let Some(chat) = chat {
            chat.reactions.insert(message, before);
            chat.revision += 1;
            tx.animated();
        }
    });
}

/// The bar of quick emoji over a message. Drawn from the page, as the rows come and go.
pub fn bar(app: &App) {
    let Some(chat) = &bots(app).chat else { return };
    let Some(open) = &chat.reacting else { return };
    Popover::new(POPOVER)
        .label(t(app, "Reactions", &[]))
        .placement(Placement::TopStart)
        .padding(4.0)
        .build_beside(app, &open.anchor, || content(app, chat, open));
}

fn content(app: &App, chat: &Chat, open: &Reacting) -> El {
    let chosen = |emoji: &str| {
        let given = chat.reactions.get(&open.message);
        given.is_some_and(|it| it.iter().any(|it| it.emoji == emoji && &*it.by == "user"))
    };
    let cell = |emoji: &'static str| {
        let c = &app.colors;
        let on = chosen(emoji);
        row()
            .key(emoji)
            .size(34.0, 34.0)
            .radius(17.0)
            .center()
            .items_center()
            .role("button")
            .label(emoji)
            .a11y_selected(on)
            .fill(if on { c.accent.alpha(0.2) } else { c.overlay.alpha(0.0) })
            .hover_fill(c.row_hover)
            .press_scale(0.9)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| pick(app, tx, emoji))
            .child(text(emoji).font(TextStyle::new(19.0, 400.0).lh(24.0)))
    };
    let quick = row().gap(2.0).items_center().children(QUICK.map(cell));
    if !open.more {
        let more = Button::icon(Icon::Plus, t(app, "More reactions", &[]))
            .key("more")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Md)
            .pill()
            .on_press(|app: &mut App, tx: &mut Tx| {
                let chat = state(app).chat.as_mut();
                if let Some(open) = chat.and_then(|chat| chat.reacting.as_mut()) {
                    open.more = true;
                    tx.animated();
                }
            });
        return quick.key("quick").child(more.build(app));
    }
    row()
        .key("all")
        .w(8.0 * 36.0 - 2.0)
        .flex_wrap()
        .gap(2.0)
        .children(QUICK.into_iter().chain(MORE).map(cell))
}

/// The emoji hanging off a bubble's corner.
pub fn tapback(app: &App, chat: &Chat, message: &Id, mine: bool, anchor: &str) -> Option<El> {
    let c = &app.colors;
    let given = chat.reactions.get(message).filter(|it| !it.is_empty())?;
    let pills = pills(given);
    let name = bot(app, &chat.at).map_or("", |bot| &bot.name);
    let label = label(app, name, &pills);
    let badge = row()
        .key("tapback")
        .h(24.0)
        .px(6.0)
        .gap(2.0)
        .items_center()
        .radius(12.0)
        .fill(c.raised)
        .border(1.0, c.border)
        .label(label.clone())
        .help(label)
        .transition(t3_ui::motion::pop())
        .children(pills.iter().map(|pill| text(pill.emoji).font(font::SMALL).key(pill.emoji)));
    let spot = |badge: El| match mine {
        true => badge.pin(Some(-8.0), None, None, Some(-14.0)),
        false => badge.pin(Some(12.0), None, None, Some(-14.0)),
    };
    if mine {
        return Some(spot(badge.role("img")));
    }
    let (message, anchor) = (message.clone(), anchor.to_owned());
    let badge = badge
        .role("button")
        .focusable(true)
        .press_on_return()
        .press_scale(0.95)
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            open(app, tx, message.clone(), anchor.clone());
        });
    Some(spot(badge))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pill_an_emoji_in_the_order_they_came() {
        let by = |emoji: &str, by: &str| Reaction {
            emoji: emoji.into(),
            by: by.into(),
            ..Reaction::default()
        };
        let given = [by("🔥", "bot"), by("👍", "user"), by("🔥", "user")];
        let expected = [
            Pill { emoji: "🔥", by_user: true, by_bot: true },
            Pill { emoji: "👍", by_user: true, by_bot: false },
        ];
        assert_eq!(pills(&given), expected);
    }
}
