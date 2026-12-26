//! What a person can do to a thread from its row or menu.

use rune::{TextEdit, Tx};
use t3_core::intent::{Navigate, OpenPanel, Panel};
use t3_core::{App, Route, RpcError, ThreadRef};
use t3_prefs::{client, t};
use t3_store::{Store, Timestamp};
use t3_ui::{Confirm, Toast, confirm, copy, open_link, open_menu_at, toast};

use crate::state::{Renaming, Rows, SNOOZE_MENU, THREAD_MENU, close_card, is_renaming};
use crate::{Leaving, SelectThread, ThreadChange};

const HOSTED_APP: &str = "https://app.t3.codes";

/// Says what went wrong under `title`. What the action showed has gone back by then.
pub fn or_toast(
    title: &'static str,
) -> impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + 'static {
    move |app, tx, result| {
        if let Err(error) = result {
            let title = t(app, title, &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
    }
}

pub fn is_open(app: &App, thread: &ThreadRef) -> bool {
    matches!(&app.route, Route::Thread(open) if open == thread)
}

fn title(app: &App, thread: &ThreadRef) -> String {
    app.get::<Store>().thread(thread).map(|it| it.title.clone()).unwrap_or_default()
}

/// A click on a row. With Shift or Ctrl held it selects, which the list that owns the rows hears.
pub fn press(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let mods = tx.mods();
    close_card(app);
    if mods.shift || mods.cmd {
        app.emit(tx, SelectThread { thread: thread.clone(), range: mods.shift });
    } else {
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
    }
}

/// Turns the row's title into a field.
pub fn rename(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let title = title(app, thread);
    close_card(app);
    app.get_mut::<Rows>().renaming =
        Some(Renaming { thread: thread.clone(), edit: TextEdit::new(&title) });
    tx.focus_when_shown(rename_key(thread), false);
    tx.animated();
}

pub fn rename_key(thread: &ThreadRef) -> String {
    format!("{}-title", crate::row_key(thread))
}

/// Leaves the field, saving unless `keep` is false or nothing changed.
pub fn end_rename(app: &mut App, tx: &mut Tx, thread: &ThreadRef, keep: bool) {
    if !is_renaming(app, thread) {
        return;
    }
    let Some(renaming) = app.get_mut::<Rows>().renaming.take() else { return };
    let new = renaming.edit.text.trim().to_owned();
    if keep && !new.is_empty() && new != title(app, thread) {
        t3_store::rename(app, tx, thread, &new, or_toast("Failed to rename thread"));
    }
    tx.animated();
}

fn changed(change: ThreadChange, failure: &'static str) -> impl t3_store::Done {
    move |app: &mut App, tx: &mut Tx, result: Result<(), RpcError>| match result {
        Ok(()) => app.emit(tx, change),
        Err(error) => or_toast(failure)(app, tx, Err(error)),
    }
}

pub fn toggle_settled(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(row) = app.get::<Store>().thread(thread) else { return };
    let run = if row.is_settled() { unsettle } else { settle };
    run(app, tx, std::slice::from_ref(thread));
}

pub fn toggle_pinned(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(row) = app.get::<Store>().thread(thread) else { return };
    let run = if row.is_pinned() { unpin } else { pin };
    run(app, tx, std::slice::from_ref(thread));
}

pub fn settle(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    app.emit(tx, Leaving(threads.to_vec()));
    for thread in threads {
        t3_store::settle(
            app,
            tx,
            thread,
            changed(ThreadChange::Settled(thread.clone()), "Could not settle thread"),
        );
    }
}

pub fn unsettle(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        t3_store::unsettle(app, tx, thread, or_toast("Could not un-settle thread"));
    }
}

pub fn pin(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        t3_store::pin(app, tx, thread, None, or_toast("Could not pin thread"));
    }
}

pub fn unpin(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    let pinned: Vec<_> = threads
        .iter()
        .filter(|thread| app.get::<Store>().thread(thread).is_some_and(|it| it.is_pinned()))
        .cloned()
        .collect();
    let count = pinned.len();
    if count == 0 {
        return;
    }
    let run = move |app: &mut App, tx: &mut Tx| {
        for thread in &pinned {
            unpin_confirmed(app, tx, thread);
        }
    };
    if !client::settings(app).confirm_thread_unpin {
        return run(app, tx);
    }
    let title = if count == 1 {
        t(app, "Unpin this thread?", &[])
    } else {
        t!(app, "Unpin {count} threads?", count = count)
    };
    let ask = Confirm::new(title).action(t(app, "Unpin", &[])).cancel_label(t(app, "Cancel", &[]));
    confirm(app, tx, ask.on_confirm(run));
}

pub fn unpin_confirmed(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let Some(row) = app.get::<Store>().thread(thread).filter(|row| row.is_pinned()) else { return };
    let change = ThreadChange::Unpinned(thread.clone(), row.pin_order_key.clone());
    t3_store::unpin(app, tx, thread, changed(change, "Could not unpin thread"));
}

pub fn wake(app: &mut App, tx: &mut Tx, threads: &[ThreadRef]) {
    for thread in threads {
        t3_store::unsnooze(app, tx, thread, or_toast("Could not wake thread"));
    }
}

pub fn snooze(app: &mut App, tx: &mut Tx, threads: &[ThreadRef], until: Option<Timestamp>) {
    let Some(until) = until.filter(|until| *until > Timestamp::now()) else {
        let title = t(app, "Could not snooze thread", &[]);
        let body = t(app, "That snooze time has passed. Choose another time.", &[]);
        return toast(app, tx, Toast::error(title).description(body));
    };
    app.emit(tx, Leaving(threads.to_vec()));
    for thread in threads {
        t3_store::snooze(
            app,
            tx,
            thread,
            until,
            changed(ThreadChange::Snoozed(thread.clone()), "Could not snooze thread"),
        );
    }
}

/// Leaves the thread's page if it is open, so the window does not stay on something that is gone.
fn leave(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    app.emit(tx, Leaving(vec![thread.clone()]));
    if is_open(app, thread) {
        app.emit(tx, Navigate(Route::Home));
    }
}

pub fn archive(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let title = title(app, thread);
    let thread = thread.clone();
    let run = move |app: &mut App, tx: &mut Tx| {
        leave(app, tx, &thread);
        let change = ThreadChange::Archived(thread.clone());
        t3_store::archive(app, tx, &thread, changed(change, "Failed to archive thread"));
    };
    if !client::settings(app).confirm_thread_archive {
        return run(app, tx);
    }
    let ask = Confirm::new(t!(app, "Archive thread \"{title}\"?", title = title))
        .action(t(app, "Archive", &[]))
        .cancel_label(t(app, "Cancel", &[]));
    confirm(app, tx, ask.on_confirm(run));
}

pub fn delete(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let title = title(app, thread);
    let thread = thread.clone();
    let run = move |app: &mut App, tx: &mut Tx| {
        leave(app, tx, &thread);
        t3_store::delete_thread(app, tx, &thread, or_toast("Failed to delete thread"));
    };
    if !client::settings(app).confirm_thread_delete {
        return run(app, tx);
    }
    let body = "This permanently clears conversation history for this thread.";
    let ask = Confirm::new(t!(app, "Delete thread \"{title}\"?", title = title))
        .body(t(app, body, &[]))
        .action(t(app, "Delete", &[]))
        .cancel_label(t(app, "Cancel", &[]))
        .danger();
    confirm(app, tx, ask.on_confirm(run));
}

/// The address that opens the thread from anywhere.
pub fn link(thread: &ThreadRef) -> String {
    let segment = |text: &str| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
        text.bytes().fold(String::new(), |mut out, byte| {
            if plain(byte) {
                out.push(byte.into());
            } else {
                out += &format!("%{byte:02X}");
            }
            out
        })
    };
    format!("{HOSTED_APP}/threads/{}/{}", segment(&thread.environment), segment(&thread.thread))
}

pub fn copy_path(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let store = app.get::<Store>();
    let path = store.thread(thread).and_then(|it| {
        let own = it.worktree_path.clone();
        own.or_else(|| {
            Some(store.project(&thread.environment, &it.project_id)?.workspace_root.clone())
        })
    });
    match path.filter(|path| !path.is_empty()) {
        Some(path) => copy(tx, path),
        None => {
            let title = t(app, "Path unavailable", &[]);
            let body = t(app, "This thread does not have a workspace path to copy.", &[]);
            toast(app, tx, Toast::error(title).description(body));
        }
    }
}

/// Beside the conversation, or in the browser when the person prefers that.
pub fn open_pull_request(app: &mut App, tx: &mut Tx, thread: &ThreadRef, url: &str) {
    if !client::settings(app).pull_request_links_open_in_app {
        return open_link(app, tx, url);
    }
    let environment = thread.environment.clone();
    open_beside(app, tx, thread, Panel::PullRequest { environment, url: url.into() });
}

pub fn open_beside(app: &mut App, tx: &mut Tx, thread: &ThreadRef, panel: Panel) {
    close_card(app);
    if !is_open(app, thread) {
        app.emit(tx, Navigate(Route::Thread(thread.clone())));
    }
    app.emit(tx, OpenPanel { thread: thread.clone(), panel });
}

/// Opens the full menu for a thread at a window point.
pub fn open_thread_menu(app: &mut App, tx: &mut Tx, thread: &ThreadRef, point: [f32; 2]) {
    close_card(app);
    app.get_mut::<Rows>().menu = vec![thread.clone()];
    open_menu_at(app, tx, THREAD_MENU, point);
}

/// Opens the snooze choices under the button with `button` as its key.
pub fn open_snooze_menu(app: &mut App, tx: &mut Tx, thread: &ThreadRef, button: String) {
    close_card(app);
    app.get_mut::<Rows>().menu = vec![thread.clone()];
    tx.read_layout(button, |app: &mut App, rect, tx: &mut Tx| {
        if let Some([x, y, _, height]) = rect {
            open_menu_at(app, tx, SNOOZE_MENU, [x, y + height + 4.0]);
        }
    });
}
