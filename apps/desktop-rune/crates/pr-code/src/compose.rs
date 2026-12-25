//! The box for a comment on the selected lines.

use rune::{El, Key as Press, KeyEvent, Tx, col, el, row};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, text_area};

use crate::act::{self, Place};
use crate::handoff;
use crate::state::{Key, find, find_mut};

pub const FIELD: &str = "line-composer";

pub fn composer(app: &App, key: &Key) -> El {
    let Some(review) = find(app, key) else { return el() };
    let Some(draft) = &review.notes.draft else { return el() };
    let c = &app.colors;
    let empty = draft.text.text.trim().is_empty();
    let can_review = review.can_comment_on_lines();
    let agent = handoff::is_available(app, key);
    let in_guide = draft.place != Place::Code;
    let on = |run: fn(&mut App, &mut Tx, &Key)| {
        let key = key.clone();
        move |app: &mut App, tx: &mut Tx| {
            run(app, tx, &key);
            tx.motion(motion::LAYOUT);
        }
    };
    let ask = t(app, if in_guide { "Ask agent" } else { "Add to agent" }, &[]);
    let placeholder = if in_guide && !can_review {
        "Ask the agent about these lines…"
    } else {
        "Add a comment…"
    };
    let label = t(
        app,
        "Comment on lines {range}",
        &[("range", format!("{}:{}", draft.path, draft.at.line).into())],
    );
    let (edited, pressed) = (key.clone(), key.clone());
    let field = text_area(&draft.text, label, 3, 14)
        .placeholder(t(app, placeholder, &[]))
        .on_edit_opt(move |app: &mut App| {
            Some(&mut find_mut(app, &edited)?.notes.draft.as_mut()?.text)
        })
        .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| match event.key {
            Press::Escape => {
                act::cancel_comment(app, &pressed);
                tx.motion(motion::LAYOUT);
                true
            }
            Press::Enter if event.mods.cmd || event.mods.ctrl => {
                act::add_comment(app, tx, &pressed);
                tx.motion(motion::LAYOUT);
                true
            }
            _ => false,
        })
        .build(&app.kit)
        .key(FIELD);
    let suggest = act::can_suggest(review).then(|| {
        Button::icon(Icon::FileDiff, t(app, "Suggest a change", &[]))
            .key("line-composer-suggest")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .on_press(on(|app, tx, key| {
                act::suggest(app, key);
                tx.focus(FIELD, false);
            }))
            .build(app)
    });
    let cancel = Button::new(t(app, "Cancel", &[]))
        .key("line-composer-cancel")
        .ghost()
        .size(ButtonSize::Xs)
        .on_press(on(|app, _, key| act::cancel_comment(app, key)));
    let hand = (agent && can_review).then(|| {
        Button::new(ask.clone())
            .key("line-composer-agent")
            .size(ButtonSize::Xs)
            .disabled(empty)
            .on_press(on(act::add_to_agent))
            .build(app)
    });
    let send = Button::new(if can_review { t(app, "Add to review", &[]) } else { ask })
        .key("line-composer-send")
        .primary()
        .size(ButtonSize::Xs)
        .disabled(empty)
        .on_press(on(act::add_comment));
    let buttons = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .children(suggest)
        .child(el().grow(1.0))
        .child(cancel.build(app))
        .children(hand)
        .child(send.build(app));
    let card = col()
        .key("line-composer-card")
        .w_full()
        .max_w(760.0)
        .gap(8.0)
        .padding(8.0)
        .radius(12.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .transition(motion::rise())
        .child(field)
        .child(buttons);
    col().w_full().px(12.0).py(6.0).child(card)
}
