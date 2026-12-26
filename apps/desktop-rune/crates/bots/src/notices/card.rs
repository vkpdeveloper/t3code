//! A bot's notice in the window: its pet, what it said or asks, the buttons that answer it and a
//! line to write back.

use rune::{El, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{Arg, t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, font, input, toast_stays};

use super::{Ask, Need, Pick, Shown, offered, open, pick, reply, said, shown};
use crate::data::state;
use crate::pets;

const PET: f32 = 44.0;

pub fn view(app: &App, key: &str) -> El {
    let Some(shown) = shown(app, key) else { return col() };
    let c = &app.colors;
    let news = &shown.news;
    let (detail, ask) = offered(app, news);
    let resting = if news.need.is_some() { "needs-you" } else { "idle" };
    let pet = pets::of_bot(app, &news.at, &news.pet, resting, PET);

    let words = news.notice.clone().or_else(|| Some(t3_markdown::plain_text(&said(app, news)?)));
    let ink = if words.is_some() { c.text } else { c.text_muted };
    let words = words.unwrap_or_else(|| t(app, "Replied in your chat", &[]));
    // Approve shows only beside the whole command.
    let whole = news.need == Some(Need::Approval);
    let detail = detail.map(|detail| {
        let detail = text(detail).key("detail").wrap().selectable(true);
        if whole && matches!(ask, Some(Ask::Approval { .. })) {
            detail.font(font::MONO).color(c.text)
        } else {
            detail.font(font::ROW).color(c.text_muted).max_lines(3)
        }
    });
    let said = col()
        .w_full()
        .gap(2.0)
        .child(text(news.name.clone()).font(font::BODY_MEDIUM).color(c.text_strong).truncate())
        .child(text(words).key("words").font(font::ROW).color(ink).wrap().max_lines(3))
        .children(detail);
    let answers = ask.as_ref().map(|ask| answers(app, shown, ask));
    col().key("bot-notice").w_full().min_w(0.0).child(
        row().w_full().gap(12.0).items_start().child(pet).child(
            col().grow(1.0).shrink().min_w(0.0).gap(8.0).child(said).children(answers).child(last(
                app,
                shown,
                ask.as_ref(),
            )),
        ),
    )
}

fn answers(app: &App, shown: &Shown, ask: &Ask) -> El {
    let two =
        |yes: &str, no: &str| vec![(t(app, yes, &[]), Pick::Yes), (t(app, no, &[]), Pick::No)];
    let answers = match ask {
        Ask::Card(_) => two("Do it", "Not now"),
        Ask::Approval { .. } => two("Approve", "Deny"),
        Ask::Question { choices, .. } => {
            choices.iter().map(|choice| (choice.clone(), Pick::Choice(choice.clone()))).collect()
        }
        Ask::Retry(_) => vec![(t(app, "Run again", &[]), Pick::Yes)],
    };
    let buttons = answers.into_iter().enumerate().map(|(index, (label, answer))| {
        let (key, ask) = (shown.toast.clone(), ask.clone());
        let main = matches!(answer, Pick::Yes);
        Button::new(label)
            .key(format!("answer-{index}"))
            .size(ButtonSize::Xs)
            .kind(if main { ButtonKind::Primary } else { ButtonKind::Outline })
            .disabled(shown.answering)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                pick(app, tx, &key, ask.clone(), answer.clone());
            })
            .build(app)
    });
    row().key("answers").w_full().flex_wrap().gap(6.0).children(buttons)
}

/// The line to write back in and the button that opens the chat. A question that takes only its
/// choices has no line, since a message would wait behind it.
fn last(app: &App, shown: &Shown, ask: Option<&Ask>) -> El {
    let takes_words = !matches!(ask, Some(Ask::Question { free: false, .. }));
    let field = takes_words.then(|| {
        let label = t(app, "Reply to {name}", &[("name", Arg::from(shown.news.name.clone()))]);
        let (edits, typed, sends) = (shown.toast.clone(), shown.toast.clone(), shown.toast.clone());
        input(&shown.draft, label.clone(), FieldSize::Compact)
            .placeholder(label)
            .disabled(shown.answering)
            .on_edit(move |app: &mut App| {
                let bots = state(app);
                let shown = bots.shown.iter_mut().find(|shown| shown.toast == edits);
                shown.map_or(&mut bots.no_draft, |shown| &mut shown.draft)
            })
            .on_change(move |app: &mut App, _: &mut Tx| toast_stays(app, &typed))
            .on_submit(move |app: &mut App, tx: &mut Tx| reply(app, tx, &sends))
            .build(&app.kit)
            .key("reply")
    });
    let key = shown.toast.clone();
    let label = t_in(app, "verb, opens a bot's chat or the session it is about", "Open", &[]);
    let open = Button::new(label)
        .key("open")
        .size(ButtonSize::Xs)
        .on_press(move |app: &mut App, tx: &mut Tx| open(app, tx, &key))
        .build(app);
    row()
        .key("last")
        .w_full()
        .gap(6.0)
        .center_y()
        .children(field.map(|field| col().grow(1.0).shrink().min_w(0.0).child(field)))
        .child(open)
}
