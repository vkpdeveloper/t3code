//! A thread's right-click menu.

use rune::Tx;
use t3_core::{App, ThreadRef};
use t3_prefs::{client, server, t, t_in};
use t3_store::{Shell, Status, Store, Thread, Timestamp};
use t3_ui::{Icon, Menu, MenuItem, copy};

use crate::{actions, group_dialog, snooze};

fn item(
    label: String,
    thread: &ThreadRef,
    run: impl Fn(&mut App, &mut Tx, &ThreadRef) + 'static,
) -> MenuItem {
    let target = thread.clone();
    MenuItem::new(label).on_select(move |app, tx| run(app, tx, &target))
}

pub fn fill(app: &App, menu: Menu, target: &ThreadRef) -> Menu {
    let store = app.get::<Store>();
    let (Some(shell), Some(thread)) = (store.shell(&target.environment), store.thread(target))
    else {
        return menu;
    };
    let menu = place(app, menu, target, shell, thread).separator();
    let menu = organise(app, menu, target, thread).separator();
    let menu = menu.maybe(t3_popout::menu_item(app, target)).maybe(elsewhere(app, target, thread));
    let menu = copies(app, menu, target, thread).separator();
    remove(app, menu, target, thread)
}

pub fn can_mark_unread(thread: &Thread) -> bool {
    thread.latest_run_completed_at.is_some()
        && !matches!(thread.status, Status::Interrupted | Status::Cancelled)
        && thread.latest_run_quiet != Some(true)
        && thread.can_archive()
}

fn place(app: &App, menu: Menu, target: &ThreadRef, shell: &Shell, thread: &Thread) -> Menu {
    let now = Timestamp::now();
    let menu = if thread.is_pinned() {
        menu.item(item(t(app, "Unpin", &[]), target, |app, tx, thread| {
            actions::unpin(app, tx, std::slice::from_ref(thread));
        }))
    } else {
        menu.item(item(t(app, "Pin", &[]), target, |app, tx, thread| {
            actions::pin(app, tx, std::slice::from_ref(thread));
        }))
    };
    let menu = if shell.is_snoozed(thread, now) {
        menu.item(item(t(app, "Wake", &[]), target, move |app, tx, thread| {
            actions::wake(app, tx, std::slice::from_ref(thread));
        }))
    } else {
        let choices = |menu| snooze::choices(app, menu, vec![target.clone()]);
        let label = t_in(app, "verb", "Snooze", &[]);
        let can = shell.can_snooze(thread, now);
        menu.item(if can {
            MenuItem::new(label).submenu(choices)
        } else {
            MenuItem::new(label).disabled(true)
        })
    };
    let menu = if thread.is_settled() {
        menu.item(item(t(app, "Un-settle", &[]), target, move |app, tx, thread| {
            actions::unsettle(app, tx, std::slice::from_ref(thread));
        }))
    } else {
        menu.item(item(t(app, "Settle", &[]), target, move |app, tx, thread| {
            actions::settle(app, tx, std::slice::from_ref(thread));
        }))
    };
    menu.maybe(can_mark_unread(thread).then(|| {
        item(t(app, "Mark unread", &[]), target, |app, tx, thread| {
            let failed = actions::or_toast("Could not mark thread unread");
            t3_store::mark_unread(app, tx, thread, failed);
        })
    }))
    .maybe(t3_prefs::server::can_share_with_guests(app, &target.environment).then(|| {
        item(t(app, "Share with guest", &[]), target, |app, tx, thread| {
            app.emit(tx, t3_core::intent::ShareWithGuest(thread.clone()));
        })
    }))
}

fn organise(app: &App, menu: Menu, target: &ThreadRef, thread: &Thread) -> Menu {
    let regenerating = thread.title_regeneration.is_some();
    let title = if regenerating { "Regenerating…" } else { "Regenerate title" };
    let regenerate = item(t(app, title, &[]), target, |app, tx, thread| {
        let failed = actions::or_toast("Failed to regenerate title");
        t3_store::regenerate_title(app, tx, thread, failed);
    });
    menu.item(item(t(app, "Rename…", &[]), target, actions::rename))
        .item(regenerate.disabled(regenerating))
        .maybe(app.try_get::<crate::WatchWithBot>().and_then(|watch| (watch.0)(app, target)))
        .maybe(groups(app, target, thread))
        .maybe(t3_machines::can_change_project(app, &target.environment, thread).then(|| {
            let label = t(app, "Move to project…", &[]);
            item(label, target, t3_machines::open_change_project).disabled(thread.is_working())
        }))
}

/// The server refuses to move a thread whose turn still runs.
fn elsewhere(app: &App, target: &ThreadRef, thread: &Thread) -> Option<MenuItem> {
    let label = t(app, "Continue on another machine…", &[]);
    t3_machines::can_move(app, target, thread)
        .then(|| item(label, target, t3_machines::open_move).disabled(thread.is_working()))
}

/// Shown only where the server has thread groups turned on.
fn groups(app: &App, target: &ThreadRef, thread: &Thread) -> Option<MenuItem> {
    if !server::settings(app, &target.environment).thread_groups_enabled {
        return None;
    }
    let add = |label: &str| {
        item(t(app, label, &[]), target, |app, tx, thread| {
            group_dialog::add(app, tx, vec![thread.clone()]);
        })
    };
    if thread.group.is_none() {
        return Some(add("Add to group…"));
    }
    let label = t_in(app, "submenu, organize the thread", "Organize", &[]);
    Some(MenuItem::new(label).submenu(|menu| {
        let leave = item(t(app, "Remove from group", &[]), target, |app, tx, thread| {
            group_dialog::set(app, tx, std::slice::from_ref(thread), None);
        });
        menu.item(add("Move to group…")).item(leave)
    }))
}

fn copies(app: &App, menu: Menu, target: &ThreadRef, thread: &Thread) -> Menu {
    let branch = thread.branch.clone().map(|branch| {
        let label = t_in(app, "copy the git branch name", "Branch", &[]);
        MenuItem::new(label).icon(Icon::GitBranch).on_select(move |_, tx| copy(tx, branch.clone()))
    });
    let id = item(t(app, "Thread ID", &[]), target, |_, tx, thread| {
        copy(tx, &*thread.thread);
    });
    let path = t_in(app, "copy the file path", "Path", &[]);
    let path = item(path, target, actions::copy_path);
    let link = item(t(app, "Copy link", &[]), target, |_, tx, thread| {
        copy(tx, actions::link(thread));
    });
    let other = t_in(app, "submenu of other things to copy", "Copy other", &[]);
    menu.item(link).item(
        MenuItem::new(other).submenu(|menu| {
            menu.item(id.icon(Icon::Hash)).maybe(branch).item(path.icon(Icon::Folder))
        }),
    )
}

fn remove(app: &App, menu: Menu, target: &ThreadRef, thread: &Thread) -> Menu {
    let asks = client::settings(app).confirm_thread_delete;
    let archive = t_in(app, "verb, archive the thread", "Archive", &[]);
    let delete = if asks { "Delete…" } else { "Delete" };
    let delete = t_in(app, "verb, delete the thread", delete, &[]);
    menu.item(item(archive, target, actions::archive).disabled(!thread.can_archive()))
        .item(item(delete, target, actions::delete).danger())
}
