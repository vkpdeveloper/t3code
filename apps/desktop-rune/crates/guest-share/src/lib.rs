//! Sharing a thread with a guest: the link, its state in the header, and the messages a guest sent
//! that wait for the owner. A thread has at most one link, and a new one ends the last.

mod dialog;
mod waiting;

use std::collections::HashSet;

use rune::{Cx, El, el, row, text};
use t3_core::intent::ShareWithGuest;
use t3_core::{App, Slot, ThreadRef};
pub use t3_prefs::server::can_share_with_guests as can_share;
use t3_prefs::{now_ms, t};
use t3_store::{GuestShare, Store};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Toast, font, icon, toast};

pub use dialog::open;
pub use waiting::{is_waiting, waiting};

#[derive(Default)]
struct Guests {
    dialog: Option<(ThreadRef, dialog::Stage)>,
    /// Threads whose link is being ended.
    ending: HashSet<ThreadRef>,
    /// Messages being sent or dismissed.
    busy: HashSet<String>,
}

pub fn register(app: &mut App) {
    app.insert(Guests::default());
    app.on::<ShareWithGuest>(|app, tx, thread| dialog::open(app, tx, &thread.0));
    app.fill(Slot::Overlay("guest-share"), |app, _| {
        dialog::build(app);
        el()
    });
}

fn share<'a>(app: &'a App, thread: &ThreadRef) -> Option<&'a GuestShare> {
    app.get::<Store>().detail(thread)?.thread.guest_share.as_ref()
}

/// Who a shared thread is shared with, and the way to stop. Nothing for one that is not shared.
/// `compact` is for a bar without room for words.
pub fn indicator(app: &App, cx: &mut Cx<App>, thread: &ThreadRef, compact: bool) -> Option<El> {
    let share = share(app, thread)?;
    let expired = share.expires_at.0 <= now_ms();
    if !expired {
        cx.wake_at_unix(share.expires_at.0 + 1);
    }
    // An expired link stays on the thread until its owner clears it.
    let words = match &share.guest_name {
        _ if expired => t(app, "Guest link expired", &[]),
        Some(name) => t3_prefs::t!(app, "{guestName} is a guest", guestName = name.clone()),
        None => t(app, "Guest link active", &[]),
    };
    let of = thread.clone();
    let stop = t(app, "Stop sharing", &[]);
    let stop = if compact { Button::icon(Icon::X, stop) } else { Button::new(stop) };
    let stop = stop
        .key("guest-stop")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .disabled(app.get::<Guests>().ending.contains(thread))
        .on_press(move |app, tx| {
            app.get_mut::<Guests>().ending.insert(of.clone());
            let ended = of.clone();
            t3_store::close_guest_share(app, tx, &of, move |app, tx, result| {
                app.get_mut::<Guests>().ending.remove(&ended);
                if let Err(error) = result {
                    let title = t(app, "Failed to stop guest share", &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                }
            });
        });
    let color = app.colors.text_muted;
    let who = icon(Icon::User, 14.0).color(if expired { color } else { app.colors.link });
    let line = row().key("guest-share").gap(4.0).items_center();
    let line = if compact {
        line.child(el().key("guest-who").label(words.clone()).help(words).child(who))
    } else {
        line.child(who).child(text(words).font(font::SMALL).color(color))
    };
    Some(line.child(stop.build(app)))
}
