//! Emoji reactions on a comment.

use rune::{El, Tx, el, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font};

use crate::act;
use crate::model::{Comment, Emoji};
use crate::state::{Key, Review, find_mut};

/// The reactions a comment has, and the button that adds one.
pub fn reactions(app: &App, key: &Key, review: &Review, comment: &Comment) -> El {
    let c = &app.colors;
    let can = review.detail.as_ref().is_some_and(|detail| detail.capabilities.reactions);
    let pills = comment.reactions.iter().filter(|reaction| reaction.count > 0).map(|reaction| {
        let (content, on) = (reaction.content, reaction.viewer_has_reacted);
        let (fill, edge) =
            if on { (c.focus.alpha(0.16), c.focus.alpha(0.5)) } else { (c.raised, c.hairline) };
        let mut names = reaction.actors.join(", ");
        if names.is_empty() {
            names = t(app, content.name(), &[]);
        }
        let pill = row()
            .key(format!("pr-reaction-{}-{content:?}", comment.id))
            .h(20.0)
            .px(6.0)
            .gap(4.0)
            .items_center()
            .radius(10.0)
            .fill(fill)
            .border(1.0, edge)
            .label(format!("{} {}", t(app, content.name(), &[]), reaction.count))
            .help(names)
            .transition(t3_ui::motion::pop())
            .child(text(content.glyph()).font(font::TINY))
            .child(t3_ui::motion::number(
                app,
                format!("pr-reaction-count-{}-{content:?}", comment.id),
                reaction.count,
                font::TINY_MEDIUM,
                if on { c.text } else { c.text_muted },
            ));
        if !can {
            return pill;
        }
        let (key, id) = (key.clone(), comment.id.clone());
        pill.role("button").hover_fill(c.row_hover).press_scale(0.96).on_press(
            move |app: &mut App, tx: &mut Tx| {
                act::react(app, &key, &id, content, !on);
                tx.motion(motion::CONTROL);
            },
        )
    });
    let add = can.then(|| {
        let (key, id) = (key.clone(), comment.id.clone());
        let open = review.notes.picking.as_ref() == Some(&comment.id);
        Button::icon(Icon::SmilePlus, t(app, "Add reaction", &[]))
            .key(format!("pr-react-{id}"))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Micro)
            .expanded(open)
            .on_press(move |app, tx| {
                let Some(review) = find_mut(app, &key) else { return };
                review.notes.picking = (!open).then(|| id.clone());
                tx.motion(motion::LAYOUT);
            })
            .build(app)
    });
    row().gap(4.0).items_center().children(pills).children(add)
}

/// The emoji to react with, in the card itself: the diff draws its rows after popups are placed.
pub fn picker(app: &App, key: &Key, comment: &Comment) -> El {
    let c = &app.colors;
    let choices = Emoji::ALL.into_iter().enumerate().map(|(index, content)| {
        let mine = comment.reactions.iter().find(|reaction| reaction.content == content);
        let on = mine.is_some_and(|reaction| reaction.viewer_has_reacted);
        let (key, id) = (key.clone(), comment.id.clone());
        let name = t(app, content.name(), &[]);
        el().key(format!("pr-pick-{}-{content:?}", comment.id))
            .size(28.0, 28.0)
            .center()
            .radius(8.0)
            .fill(if on { c.row_selected } else { c.row_selected.alpha(0.0) })
            .hover_fill(c.row_hover)
            .press_scale(0.9)
            .role("button")
            .label(name.clone())
            .help(name)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .transition(t3_ui::motion::pop())
            .enter_delay(motion::stagger(index))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                if let Some(review) = find_mut(app, &key) {
                    review.notes.picking = None;
                }
                act::react(app, &key, &id, content, !on);
                tx.motion(motion::LAYOUT);
            })
            .child(text(content.glyph()).font(font::BODY))
    });
    row().w_full().justify_end().child(
        row()
            .gap(2.0)
            .padding(3.0)
            .radius(10.0)
            .fill(c.raised)
            .border(1.0, c.border)
            .children(choices),
    )
}
