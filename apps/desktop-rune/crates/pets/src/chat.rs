//! What a click on the pet shows: its last message, a card that waits on the person, and a reply.
//! Port of `PetChatBubble.tsx`.

use rune::{Cursor, El, Tx, col, el, row, text};

use crate::overlay::Pet;
use crate::snapshot::Card;
use crate::speech;
use crate::view::{hovers, lines, open_this};

/// About how tall it is, to choose the side of the pet with room for it.
pub fn height(pet: &Pet) -> f32 {
    let chat = &pet.mind.shown.chat;
    let said = chat.text.as_ref().map_or(0.0, |said| lines(pet, &speech::bubble(said).text, 288.0));
    let card = chat.card.as_ref().map_or(0.0, |_| pet.em() * 9.0);
    said + card + pet.em() * 7.5
}

pub fn view(pet: &Pet) -> El {
    let colors = &pet.colors;
    let chat = &pet.mind.shown.chat;
    let said = chat.text.as_ref().map(|said| {
        text(speech::bubble(said).text).key("said").font(pet.font(400.0)).wrap().max_lines(6)
    });
    let draft = &pet.mind.draft.text;
    let placeholder = || pet.words.t("Message {name}", &[("name", (&pet.mind.shown.name).into())]);
    let field = pet.can_type.then(|| {
        let (words, color) = match draft.is_empty() {
            true => (placeholder(), colors.text_muted),
            false => (draft.clone(), colors.text),
        };
        row()
            .key("field")
            .px(10.0)
            .py(6.0)
            .radius(8.0)
            .border(1.0, if pet.mind.typing { colors.focus } else { colors.border })
            .fill(colors.text.alpha(0.05))
            .cursor(Cursor::Text)
            .role("button")
            .child(text(words).font(pet.font(400.0)).color(color).truncate().shrink())
            .on_drawn_layout(|pet: &mut Pet, rect| pet.field = rect)
            .on_press(|pet: &mut Pet, tx: &mut Tx| pet.write(tx))
    });
    let open = button(pet, "Open chat", false, false, |pet, tx| {
        pet.turn(tx, |mind, _| {
            mind.close_chat();
            open_this(mind);
        });
    });
    let body = col()
        .w((pet.em() * 24.0).round() - 2.0)
        .padding(12.0)
        .gap(10.0)
        .children(said)
        .children(chat.card.as_ref().map(|it| card(pet, it)))
        .children(field)
        .child(row().key("open").child(open));
    hovers(pet.raised(12.0).role("dialog").label(pet.mind.shown.name.clone()).child(body))
}

fn card(pet: &Pet, card: &Card) -> El {
    let answering = pet.mind.answered_card.as_ref() == Some(&card.id);
    let answer = |label, approve| {
        button(pet, label, approve, answering, move |pet, tx| {
            pet.turn(tx, |mind, _| mind.answer_card(approve));
        })
    };
    let detail = card.detail.as_ref().map(|detail| {
        let detail = text(detail.clone()).font(pet.font(400.0)).color(pet.colors.text_muted);
        detail.wrap().max_lines(3)
    });
    col()
        .key(card.id.to_string())
        .padding(10.0)
        .gap(8.0)
        .radius(8.0)
        .border(1.0, pet.colors.border)
        .child(text(card.title.clone()).font(pet.font(500.0)).wrap().max_lines(2))
        .children(detail)
        .child(row().gap(6.0).child(answer("Do it", true)).child(answer("Not now", false)))
}

fn button(
    pet: &Pet,
    label: &'static str,
    primary: bool,
    disabled: bool,
    press: impl Fn(&mut Pet, &mut Tx) + 'static,
) -> El {
    let colors = &pet.colors;
    let (fill, hover) = match primary {
        true => (colors.accent, colors.accent),
        false => (colors.text.alpha(0.08), colors.text.alpha(0.12)),
    };
    let words = text(pet.words.t(label, &[])).font(pet.font(500.0));
    let button =
        el().key(label).role("button").px(10.0).py(4.0).radius(6.0).fill(fill).child(words);
    if disabled {
        return button.opacity(0.6);
    }
    button.hover_fill(hover).cursor(Cursor::Pointer).on_press(press)
}
