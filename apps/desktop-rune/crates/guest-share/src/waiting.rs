//! What a guest wrote, at the end of the conversation until the owner sends or dismisses it. Sent
//! ones then show as normal messages with the guest's name.

use rune::{El, Tx, col, row, text};
use serde::Deserialize;
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::Attachment;
use t3_ui::{Button, ButtonKind, ButtonSize, Toast, font, toast};

use crate::{Guests, share};

#[derive(Deserialize)]
struct Message {
    id: String,
    text: String,
    status: String,
    #[serde(default)]
    attachments: Vec<Attachment>,
}

pub fn is_waiting(app: &App, thread: &ThreadRef) -> bool {
    share(app, thread)
        .is_some_and(|share| share.messages.iter().any(|it| it["status"] == "pending"))
}

/// The messages that wait, or nothing.
pub fn waiting(app: &App, thread: &ThreadRef) -> Option<El> {
    let share = share(app, thread)?;
    let messages = share.messages.iter().filter_map(|message| Message::deserialize(message).ok());
    let messages: Vec<Message> = messages.filter(|it| it.status == "pending").collect();
    if messages.is_empty() {
        return None;
    }
    let guest = share.guest_name.clone().unwrap_or_else(|| t(app, "Guest", &[]));
    let label = match messages.len() {
        1 => t(app, "1 guest message waiting", &[]),
        count => t3_prefs::t!(app, "{count} guest messages waiting", count = count),
    };
    let rows = messages.iter().map(|message| row_of(app, thread, &guest, message));
    Some(col().key("guest-messages").label(label).w_full().gap(16.0).py(8.0).children(rows))
}

fn row_of(app: &App, thread: &ThreadRef, guest: &str, message: &Message) -> El {
    let c = &app.colors;
    let key = format!("guest-{}", message.id);
    let words = (!message.text.is_empty())
        .then(|| text(message.text.clone()).font(font::BODY).color(c.text).wrap().selectable(true));
    let bubble = col()
        .key("bubble")
        .max_w_frac(0.8)
        .padding(12.0)
        .gap(8.0)
        .radius(16.0)
        .border(1.0, c.attention.alpha(0.5))
        .border_dash(4.0, 3.0)
        .children(t3_timeline_user::files(app, thread, &key, &message.attachments))
        .children(words);
    let busy = app.get::<Guests>().busy.contains(&message.id);
    let button = |label: &str, about: String, sends: bool| {
        let (thread, id) = (thread.clone(), message.id.clone());
        let button = Button::new(t(app, label, &[]))
            .key(format!("{key}-{}", if sends { "send" } else { "dismiss" }))
            .kind(if sends { ButtonKind::Primary } else { ButtonKind::GhostMuted })
            .size(ButtonSize::Xs)
            .disabled(busy)
            .on_press(move |app, tx| settle(app, tx, &thread, &id, sends));
        button.build(app).label(about)
    };
    let dismiss = t3_prefs::t!(app, "Dismiss message from {guestName}", guestName = guest);
    let send = t3_prefs::t!(app, "Send message from {guestName}", guestName = guest);
    let name = text(guest.to_owned()).font(font::SMALL).color(c.text_muted);
    let actions = row()
        .gap(4.0)
        .items_center()
        .child(button("Dismiss", dismiss, false))
        .child(button("Send", send, true));
    col().key(key).w_full().gap(4.0).items_end().child(name).child(bubble).child(actions)
}

fn settle(app: &mut App, tx: &mut Tx, thread: &ThreadRef, message: &str, sends: bool) {
    if !app.get_mut::<Guests>().busy.insert(message.to_owned()) {
        return;
    }
    let id = message.to_owned();
    let done = move |app: &mut App, tx: &mut Tx, result: Result<(), t3_core::RpcError>| {
        app.get_mut::<Guests>().busy.remove(&id);
        if let Err(error) = result {
            let title = t(app, "Failed to resolve guest message", &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    };
    if sends {
        t3_store::send_guest_message(app, tx, thread, message, done);
    } else {
        t3_store::dismiss_guest_message(app, tx, thread, message, done);
    }
}
