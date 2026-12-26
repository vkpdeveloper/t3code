//! The conversation of the open thread: its rows, following the agent, history, jumps to a message
//! and the minimap. Opens the thread in the store when the page changes to it.
//!
//! Other features move it with `intent::RevealItem`.

mod derive;
mod footer;
mod minimap;
mod place;
mod rows;
mod state;
mod view;

use rune::{Cx, El, Tx};
use t3_core::intent::{Navigate, RevealItem};
use t3_core::{App, ChatPane, Panes, SideThread, Slot, ThreadRef};
use t3_store::{DetailChanged, MessageSending, ShellChanged};
use t3_timeline_cards::SetupChanged;
use t3_timeline_user::select;

pub use state::viewport_key;

pub fn register(app: &mut App) {
    app.insert_per_window::<Panes<state::Timeline>>();
    app.insert_per_window::<SideThread>();
    app.fill(Slot::Timeline, view::timeline);
    app.on_per_window::<Navigate>(|app, tx, Navigate(route)| place::go_to(app, tx, route));
    app.on::<MessageSending>(|app, tx, MessageSending(thread)| {
        if let Some(pane) = showing(app, thread) {
            place::jump_to_end(app, tx, pane);
        }
    });
    app.on_per_window::<DetailChanged>(|app, tx, DetailChanged(thread)| {
        if let Some(pane) = showing(app, thread) {
            place::refresh(app, tx, pane);
        }
    });
    app.on_per_window::<ShellChanged>(|app, tx, ShellChanged(environment)| {
        for pane in [ChatPane::Main, ChatPane::Side] {
            if pane
                .get::<state::Timeline>(app)
                .open
                .as_ref()
                .is_some_and(|thread| thread.environment == *environment)
            {
                place::refresh(app, tx, pane);
            }
        }
    });
    app.on_per_window::<SetupChanged>(|app, tx, SetupChanged(thread)| {
        if let Some(pane) = showing(app, thread) {
            place::refresh(app, tx, pane);
            tx.animated();
        }
    });
    app.on::<RevealItem>(|app, tx, it| place::reveal(app, tx, &it.thread, &it.item));
    app.on::<t3_timeline_work::Toggled>(|app, tx, it| {
        if it.open && showing(app, &it.thread).is_some() {
            tx.release_stick_bottom(viewport_key(&it.thread));
        }
    });
    app.command("thread.previousTurn", |app, tx| {
        place::step(app, tx, ChatPane::focused(tx), place::Step::Previous)
    });
    app.command("thread.nextTurn", |app, tx| {
        place::step(app, tx, ChatPane::focused(tx), place::Step::Next)
    });
    app.command("chat.citeSelection", select::cite_selection);
}

/// The thread the timeline shows.
pub fn current(app: &App) -> Option<&ThreadRef> {
    ChatPane::Main.get::<state::Timeline>(app).open.as_ref()
}

/// Whether the newest row is on screen, so the timeline follows the agent.
pub fn is_at_end(app: &App) -> bool {
    !ChatPane::Main.get::<state::Timeline>(app).far
}

fn showing(app: &App, thread: &ThreadRef) -> Option<ChatPane> {
    let pane = ChatPane::of(app, thread);
    (pane.get::<state::Timeline>(app).open.as_ref() == Some(thread)).then_some(pane)
}

pub fn open_side(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let pane = ChatPane::Side;
    if let Some(previous) = pane.thread(app).cloned() {
        close_side(app, &previous);
    }
    app.get_mut::<SideThread>().0 = Some(thread.clone());
    place::open(app, tx, pane, thread.clone());
}

pub fn close_side(app: &mut App, thread: &ThreadRef) {
    if ChatPane::Side.thread(app) == Some(thread) {
        t3_store::close_thread(app, thread);
        t3_thread_find::forget_side(app);
        app.get_mut::<SideThread>().0 = None;
        *ChatPane::Side.get_mut::<state::Timeline>(app) = state::Timeline::default();
    }
}

pub fn embedded(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let list =
        t3_settings_appearance::library::themed(app, cx, |cx| view::conversation(app, cx, thread));
    rune::col().w_full().grow(1.0).min_h(0.0).child(list).children(
        t3_thread_find::bar(app, ChatPane::Side)
            .map(|bar| rune::el().absolute(0.0, 12.0).w_full().px(12.0).child(bar)),
    )
}
