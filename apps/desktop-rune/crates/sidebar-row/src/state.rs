use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use rune::{Cx, TextEdit, Tx};
use t3_core::{App, ThreadRef};
use t3_prefs::client;
use t3_store::{Store, Timestamp, close_thread, open_thread};

use crate::group::GroupHeading;
use crate::group_dialog::GroupDialog;
use crate::layout::{Layout, Stored};
use crate::snooze::CustomSnooze;

/// What the rows remember between frames. Rows never draw popups themselves: they say here what
/// is open, and the crate's overlay draws it. So a row can live in a lazy list or a memo.
#[derive(Default)]
pub struct Rows {
    pub renaming: Option<Renaming>,
    /// The threads the open menu acts on. They stay after it closes, for its way out.
    pub menu: Vec<ThreadRef>,
    pub group_menu: Option<GroupHeading>,
    pub hovering: Option<ThreadRef>,
    /// Its conversation is followed before anything shows it.
    preloading: Option<ThreadRef>,
    pub card: Option<ThreadRef>,
    pub custom_snooze: Option<CustomSnooze>,
    pub group_dialog: Option<GroupDialog>,
    pub layout: RefCell<Option<(Stored, Rc<Layout>)>>,
    /// When the next label on screen changes.
    pub wake: Cell<Option<i64>>,
}

pub struct Renaming {
    pub thread: ThreadRef,
    pub edit: TextEdit,
}

pub const THREAD_MENU: &str = "sidebar-thread-menu";
pub const SNOOZE_MENU: &str = "sidebar-snooze-menu";
pub const GROUP_MENU: &str = "sidebar-group-menu";

pub fn rows(app: &App) -> &Rows {
    app.get::<Rows>()
}

pub fn is_renaming(app: &App, thread: &ThreadRef) -> bool {
    rows(app).renaming.as_ref().is_some_and(|renaming| renaming.thread == *thread)
}

/// The person's row layout, worked out again only when the setting changes.
pub fn layout(app: &App) -> Rc<Layout> {
    let stored = &client::settings(app).sidebar_row_layout;
    let mut cached = rows(app).layout.borrow_mut();
    match &*cached {
        Some((from, layout)) if from == stored => layout.clone(),
        _ => {
            let layout = Rc::new(Layout::resolve(stored));
            *cached = Some((stored.clone(), layout.clone()));
            layout
        }
    }
}

/// Asks for a new frame at `at`. Rows in a lazy list are built after the overlay has looked, so the
/// first to ask for a sooner time also asks for the frame that arms it.
pub fn wake_at(app: &App, at: i64) {
    let wake = &rows(app).wake;
    if wake.get().is_none_or(|known| at < known) {
        wake.set(Some(at));
        if let Some(handle) = &app.handle {
            handle.update(|_: &mut App, _: &mut Tx| {});
        }
    }
}

pub fn arm(app: &App, cx: &mut Cx<App>) {
    let wake = &rows(app).wake;
    match wake.get() {
        Some(at) if at <= Timestamp::now().0 => wake.set(None),
        Some(at) => cx.wake_at_unix(at),
        None => {}
    }
}

pub fn card_key(thread: &ThreadRef) -> String {
    format!("{}-card", crate::row_key(thread))
}

/// Follows the conversation under a resting pointer, so that a press shows it at once. Only one is
/// followed at a time, and not for long after the pointer left: the page that opens follows it too.
fn preload(app: &App, thread: &ThreadRef, over: bool) {
    let thread = thread.clone();
    let delay = Duration::from_millis(if over { 150 } else { 1000 });
    t3_ui::after(app, delay, move |app, _| {
        let rows = rows(app);
        let (still, held) =
            (rows.hovering.as_ref() == Some(&thread), rows.preloading.as_ref() == Some(&thread));
        if over && still && !held && !app.get::<Store>().is_in_memory(&thread) {
            open_thread(app, &thread);
            if let Some(before) = app.get_mut::<Rows>().preloading.replace(thread) {
                close_thread(app, &before);
            }
        } else if !over && !still && held {
            app.get_mut::<Rows>().preloading = None;
            close_thread(app, &thread);
        }
    });
}

/// Opens the details after a rest, and closes them late enough for the pointer to cross over.
pub fn hover(app: &mut App, tx: &mut Tx, thread: &ThreadRef, over: bool) {
    preload(app, thread, over);
    let rows = app.get_mut::<Rows>();
    if rows.renaming.is_some() {
        return;
    }
    if over {
        rows.hovering = Some(thread.clone());
        // With one card already open, the next opens at once.
        if rows.card.is_some() {
            rows.card = Some(thread.clone());
            tx.animated();
            return;
        }
    } else if rows.hovering.as_ref() == Some(thread) {
        rows.hovering = None;
    }
    let thread = thread.clone();
    let delay = Duration::from_millis(if over { 400 } else { 150 });
    t3_ui::after(app, delay, move |app, tx| {
        let rows = app.get_mut::<Rows>();
        let still = rows.hovering.as_ref() == Some(&thread);
        if over && still {
            rows.card = Some(thread);
        } else if !over && !still && rows.card.as_ref() == Some(&thread) {
            rows.card = None;
        }
        tx.animated();
    });
}

pub fn close_card(app: &mut App) {
    let rows = app.get_mut::<Rows>();
    (rows.hovering, rows.card) = (None, None);
}
