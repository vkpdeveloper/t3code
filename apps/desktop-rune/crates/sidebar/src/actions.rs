//! What menus, shortcuts and drops do to one or many threads.

use rune::Tx;
use t3_core::intent::Navigate;
use t3_core::{App, Route, RpcError, ThreadRef};
use t3_prefs::{client, t};
use t3_sidebar_chrome::{UndoAction, show_undo};
use t3_sidebar_row::Leave;
use t3_store::{self as store, Store, Timestamp};
use t3_ui::{Confirm, Toast, confirm, toast};

use crate::{select, state};

/// Reports a refused command under `title`.
pub fn or_toast(
    title: &'static str,
) -> impl Fn(&mut App, &mut Tx, Result<(), RpcError>) + Clone + Send + 'static {
    move |app, tx, result| {
        if let Err(error) = result {
            let title = t(app, title, &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    }
}

fn is_parked(app: &App, thread: &ThreadRef) -> bool {
    let store = app.get::<Store>();
    let shell = store.shell(&thread.environment);
    store.thread(thread).is_some_and(|it| {
        it.is_settled() || shell.is_some_and(|shell| shell.is_snoozed(it, Timestamp::now()))
    })
}

/// When the open thread is among `leaving`, moves to the next one still in play.
fn move_on(app: &mut App, tx: &mut Tx, leaving: &[ThreadRef]) {
    let open = match &app.route {
        Route::Thread(open) if leaving.contains(open) => open.clone(),
        _ => return,
    };
    let list = state::list(app);
    let threads: Vec<&ThreadRef> = list.threads().collect();
    let at = threads.iter().position(|thread| **thread == open).map_or(0, |at| at + 1);
    let (before, after) = threads.split_at(at);
    let stays = |thread: &&&ThreadRef| !leaving.contains(thread) && !is_parked(app, thread);
    let next = after.iter().chain(before).find(stays).map(|thread| (**thread).clone());
    app.emit(tx, Navigate(next.map_or(Route::Home, Route::Thread)));
}

pub fn settle(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    on_leaving(app, tx, threads, Leave::Settle);
    for thread in threads {
        store::settle(app, tx, thread, or_toast("Failed to settle thread"));
    }
    done(app, tx);
}

/// Follows threads out of the list: the next one opens, and all but a deletion can be undone.
pub fn on_leaving(app: &mut App, tx: &mut Tx, threads: &[ThreadRef], how: Leave) {
    move_on(app, tx, threads);
    select::clear(app);
    for thread in threads {
        let thread = thread.clone();
        match how {
            Leave::Settle => show_undo(app, tx, UndoAction::Settled, move |app, tx| {
                store::unsettle(app, tx, &thread, or_toast("Failed to un-settle thread"));
            }),
            Leave::Snooze => show_undo(app, tx, UndoAction::Snoozed, move |app, tx| {
                store::unsnooze(app, tx, &thread, or_toast("Failed to wake thread"));
            }),
            Leave::Archive => show_undo(app, tx, UndoAction::Archived, move |app, tx| {
                store::unarchive(app, tx, &thread, or_toast("Failed to unarchive thread"));
            }),
            Leave::Delete => {}
        }
    }
}

pub fn unpin(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    let pinned: Vec<ThreadRef> = threads.iter().filter(|it| is_pinned(app, it)).cloned().collect();
    let run = move |app: &mut App, tx: &mut Tx| {
        for thread in &pinned {
            let key = app.get::<Store>().thread(thread).and_then(|it| it.pin_order_key.clone());
            store::unpin(app, tx, thread, or_toast("Failed to unpin thread"));
            let thread = thread.clone();
            show_undo(app, tx, UndoAction::Unpinned, move |app, tx| {
                store::pin(app, tx, &thread, key.as_deref(), or_toast("Failed to pin thread"));
            });
        }
        done(app, tx);
    };
    if threads.len() < 2 || !client::settings(app).confirm_thread_unpin {
        return run(app, tx);
    }
    let title = t3_prefs::t!(app, "Unpin {count} threads?", count = threads.len());
    let action = t(app, "Unpin", &[]);
    confirm(app, tx, Confirm::new(title).action(action).on_confirm(run));
}

pub fn is_pinned(app: &App, thread: &ThreadRef) -> bool {
    app.get::<Store>().thread(thread).is_some_and(|thread| thread.is_pinned())
}

pub fn mark_unread(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        store::mark_unread(app, tx, thread, or_toast("Failed to mark thread unread"));
    }
    done(app, tx);
}

pub fn regenerate_titles(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        store::regenerate_title(app, tx, thread, or_toast("Failed to regenerate title"));
    }
    done(app, tx);
}

/// Takes threads out of their groups.
pub fn ungroup(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        store::set_group(app, tx, thread, None, or_toast("Failed to update the thread group"));
    }
    done(app, tx);
}

pub fn delete(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    let count = threads.len();
    let threads = threads.to_vec();
    let run = move |app: &mut App, tx: &mut Tx| {
        move_on(app, tx, &threads);
        for thread in &threads {
            store::delete_thread(app, tx, thread, or_toast("Failed to delete threads"));
        }
        done(app, tx);
    };
    if !client::settings(app).confirm_thread_delete {
        return run(app, tx);
    }
    let title = match count {
        1 => t3_prefs::t!(app, "Delete {count} thread?", count = count),
        _ => t3_prefs::t!(app, "Delete {count} threads?", count = count),
    };
    let body = t(app, "This permanently clears conversation history for these threads.", &[]);
    let action = t(app, "Delete", &[]);
    confirm(app, tx, Confirm::new(title).body(body).action(action).danger().on_confirm(run));
}

fn done(app: &mut App, tx: &mut Tx) {
    select::clear(app);
    tx.animated();
}
