//! Something the bot prepared and will only do once the user says so.

use rune::{Cx, El, Tx, col, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{Arg, server, t, t_in, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, motion, text_button};

use crate::data::Chat;
use crate::events::ask;
use crate::model::OkCard;
use crate::{bubbles, copy};

pub fn view(app: &App, cx: &mut Cx<App>, chat: &Chat, card: &OkCard) -> El {
    let c = &app.colors;
    let schedule = card.routine.as_ref().map(|routine| {
        let time = tr(app).time_of_day(&routine.time_of_day);
        let when = copy::at_time(app, time, routine.weekdays.as_deref().unwrap_or_default());
        row()
            .items_center()
            .gap(6.0)
            .child(icon(Icon::Repeat, 14.0).color(c.text_muted))
            .child(text(when).font(font::ROW).color(c.text_muted).wrap().shrink())
    });
    let mut body = card.detail.clone().unwrap_or_default();
    if let Some(link) = &card.link {
        let open = t(app, "Open", &[]);
        body = format!("{body}\n\n[{open}]({link})");
    }
    let body = (!body.trim().is_empty()).then(|| {
        let key = format!("card-{}", card.id);
        t3_markdown::markdown(app, cx, &key, body.trim(), false, Some(&chat.thread))
    });
    let content = col()
        .key("card")
        .max_w_frac(0.85)
        .min_w(0.0)
        .radius(16.0)
        .fill(c.text.alpha(0.07))
        .border(1.0, c.border)
        .px(14.0)
        .py(12.0)
        .gap(6.0)
        .child(text(card.title.clone()).font(font::BODY_MEDIUM).color(c.text).wrap())
        .children(schedule)
        .children(body)
        .child(answer(app, chat, card));
    row().w_full().pb(20.0).child(bubbles::entrance(content, card.created_at.0, false))
}

pub fn answer(app: &App, chat: &Chat, card: &OkCard) -> El {
    let c = &app.colors;
    let waits = chat.asked.contains(&card.id);
    let at = card.answered_at.map_or(String::new(), |at| tr(app).time(at.0));
    let time = [("time", Arg::from(at))];
    let approved = &*card.status == "approved";
    let outcome = match &*card.status {
        "approved" if card.routine.is_some() => t(app, "Routine made · {time}", &time),
        "approved" => t(app, "You approved · {time}", &time),
        "declined" => t(app, "You said not now · {time}", &time),
        _ => {
            let button = |approve: bool, label: &str, failed: &'static str| {
                let (at, id) = (chat.at.clone(), card.id.clone());
                Button::new(t(app, label, &[]))
                    .key(if approve { "do" } else { "not-now" })
                    .size(ButtonSize::Sm)
                    .kind(if approve { ButtonKind::Primary } else { ButtonKind::Outline })
                    .disabled(waits)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        let payload = json!({ "cardId": id, "approve": approve });
                        ask(app, tx, &at, &id, "bots.answerOk", payload, failed);
                    })
                    .build(app)
            };
            return row()
                .key("answers")
                .flex_wrap()
                .gap(8.0)
                .pt(6.0)
                .transition(motion::swap())
                .child(button(true, "Do it", "Could not do it"))
                .child(button(false, "Not now", "Could not answer"));
        }
    };
    let can_undo = !approved && server::capability(app, &chat.at.environment, "botCare");
    let undo = can_undo.then(|| {
        let (at, id) = (chat.at.clone(), card.id.clone());
        let label = t_in(app, "takes back the answer Not now", "Undo", &[]);
        text_button(app, "undo", &label, move |app: &mut App, tx: &mut Tx| {
            let payload = json!({ "cardId": id });
            ask(app, tx, &at, &id, "bots.undoOk", payload, "Could not undo it");
        })
        .disabled(waits)
    });
    row()
        .key("outcome")
        .items_center()
        .gap(6.0)
        .pt(4.0)
        .transition(motion::rise())
        .children(approved.then(|| icon(Icon::Check, 14.0).color(c.success)))
        .child(text(outcome).font(font::SMALL).color(c.text_muted))
        .children(undo)
}
