//! Everything that can be done to the open thread, and the shortcuts for it.

use rune::{TextEdit, Tx};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{client, server, t, t_in};
use t3_store::{Store, Thread, ThreadGroup, Timestamp, new_id};
use t3_ui::{
    Button, Confirm, Dialog, FieldSize, Icon, Menu, MenuItem, Toast, confirm, copy, input, toast,
};

use crate::{Header, current, folder, report, shortcut, snooze, thread_and_project, title};

pub const MENU: &str = "thread-menu";
const GROUP: &str = "thread-group";
const GROUP_NAME: usize = 80;

pub fn register(app: &mut App) {
    fn on_current(app: &mut App, tx: &mut Tx, run: fn(&mut App, &mut Tx, &ThreadRef)) {
        if let Some(thread) = current(app).cloned() {
            run(app, tx, &thread);
        }
    }
    app.command("thread.settle", |app, tx| on_current(app, tx, toggle_settled));
    app.command("thread.pin", |app, tx| on_current(app, tx, toggle_pinned));
    app.command("thread.regenerateTitle", |app, tx| on_current(app, tx, regenerate_title));
    app.command("thread.copyReference", |app, tx| on_current(app, tx, copy_link));
}

pub fn fill(app: &App, menu: Menu, reference: &ThreadRef, thread: &Thread) -> Menu {
    let say = |text: &str| t(app, text, &[]);
    let act = |run: fn(&mut App, &mut Tx, &ThreadRef)| {
        let reference = reference.clone();
        move |app: &mut App, tx: &mut Tx| run(app, tx, &reference)
    };
    let pin = if thread.is_pinned() {
        MenuItem::new(say("Unpin thread")).icon(Icon::PinOff)
    } else {
        MenuItem::new(say("Pin thread")).icon(Icon::Pin)
    };
    let settle = if thread.is_settled() {
        MenuItem::new(say("Un-settle thread")).icon(Icon::Undo2)
    } else {
        MenuItem::new(say("Settle thread")).icon(Icon::CircleCheck)
    };
    let titling = thread.title_regeneration.is_some();
    let regenerate = if titling { "Regenerating…" } else { "Regenerate title" };

    // The way back leads the menu of a thread that has its own window.
    let window = t3_popout::menu_item(app, reference);
    let (back, pop_out) =
        if t3_popout::is_open(app, reference) { (window, None) } else { (None, window) };

    menu.min_width(220.0)
        .maybe(back)
        .item(
            MenuItem::new(say("Find in thread"))
                .icon(Icon::TextSearch)
                .shortcut(shortcut(app, "chat.find"))
                .on_select(|app, tx| {
                    app.run_command("chat.find", tx);
                }),
        )
        .maybe(pop_out)
        .maybe(thread.branch.as_deref().map(|branch| {
            MenuItem::new(t(app, "New thread on {branch}", &[("branch", branch.into())]))
                .icon(Icon::MessageSquarePlus)
                .on_select(act(t3_composer::new_thread_on_branch))
        }))
        .item(pin.shortcut(shortcut(app, "thread.pin")).on_select(act(toggle_pinned)))
        .item(settle.shortcut(shortcut(app, "thread.settle")).on_select(act(toggle_settled)))
        .item(snooze_item(app, reference, thread))
        .items(group_items(app, reference, thread))
        .separator()
        .item(
            MenuItem::new(say("Rename thread"))
                .icon(Icon::Pencil)
                .on_select(act(title::start_rename)),
        )
        .item(
            MenuItem::new(say(regenerate))
                .icon(Icon::RefreshCw)
                .shortcut(shortcut(app, "thread.regenerateTitle"))
                .disabled(titling)
                .on_select(act(regenerate_title)),
        )
        .item(
            MenuItem::new(say("Mark unread"))
                .icon(Icon::MailOpen)
                .disabled(thread.latest_run_completed_at.is_none())
                .on_select(act(|app, tx, thread| {
                    t3_store::mark_unread(app, tx, thread, report("Failed to mark thread unread"));
                })),
        )
        .maybe(t3_guest_share::can_share(app, &reference.environment).then(|| {
            MenuItem::new(say("Share with guest"))
                .icon(Icon::UserPlus)
                .on_select(act(t3_guest_share::open))
        }))
        .maybe(t3_bots::can_watch(app, reference).then(|| {
            MenuItem::new(say("Watch with a bot…"))
                .icon(Icon::Eye)
                .on_select(act(t3_bots::open_watch))
        }))
        .item(auto_settle_item(app, reference, thread))
        .separator()
        .maybe(t3_machines::can_change_project(app, &reference.environment, thread).then(|| {
            MenuItem::new(say("Move to project…"))
                .icon(Icon::Folder)
                .disabled(thread.is_working())
                .on_select(act(t3_machines::open_change_project))
        }))
        .maybe(t3_machines::can_move(app, reference, thread).then(|| {
            // The server refuses to move a thread whose turn still runs.
            MenuItem::new(say("Continue on another machine…"))
                .icon(Icon::MonitorUp)
                .disabled(thread.is_working())
                .on_select(act(t3_machines::open_move))
        }))
        .item(MenuItem::new(say("Copy link")).icon(Icon::Link).on_select(act(copy_link)))
        .item(copy_item(app, reference, thread))
        .item(MenuItem::new(say("Project settings")).icon(Icon::Settings).on_select(|app, tx| {
            app.emit(tx, Navigate(Route::Settings("projects")));
        }))
        .separator()
        .item(
            MenuItem::new(say("Archive thread"))
                .icon(Icon::Archive)
                .disabled(!thread.can_archive())
                .on_select(act(archive)),
        )
        .item(MenuItem::new(say("Delete")).icon(Icon::Trash2).danger().on_select(act(delete)))
}

fn snooze_item(app: &App, reference: &ThreadRef, thread: &Thread) -> MenuItem {
    let say = |text: &str| t(app, text, &[]);
    let now = Timestamp::now();
    let shell = app.get::<Store>().shell(&reference.environment);
    if shell.is_some_and(|shell| shell.is_snoozed(thread, now)) {
        let reference = reference.clone();
        let wake = MenuItem::new(say("Wake thread")).icon(Icon::Clock);
        return wake.on_select(move |app, tx| {
            t3_store::unsnooze(app, tx, &reference, report("Failed to wake thread"));
        });
    }
    let item = MenuItem::new(say("Snooze")).icon(Icon::Clock);
    if !shell.is_some_and(|shell| shell.can_snooze(thread, now)) {
        return item.disabled(true);
    }
    let choices = snooze::choices(app, &reference.environment);
    item.submenu(|menu| {
        let choices = choices.into_iter().map(|choice| {
            let (label, when) = (choice.label.clone(), choice.when.clone());
            let item = MenuItem::new(label);
            let item = if when.is_empty() { item } else { item.detail(when) };
            let reference = reference.clone();
            item.on_select(move |app, tx| match choice.until() {
                Some(until) => snooze(app, tx, &reference, until),
                None => too_late(app, tx),
            })
        });
        let reference = reference.clone();
        menu.min_width(200.0).items(choices).separator().item(
            MenuItem::new(say("Custom…"))
                .on_select(move |app, tx| snooze::open_custom(app, tx, &reference)),
        )
    })
}

pub fn snooze(app: &mut App, tx: &mut Tx, thread: &ThreadRef, until: Timestamp) {
    t3_store::snooze(app, tx, thread, until, report("Failed to snooze thread"));
}

fn too_late(app: &mut App, tx: &mut Tx) {
    let title = t(app, "Could not snooze thread", &[]);
    let why = t(app, "That snooze time has passed. Choose another time.", &[]);
    toast(app, tx, Toast::error(title).description(why));
}

fn auto_settle_item(app: &App, reference: &ThreadRef, thread: &Thread) -> MenuItem {
    let never = thread.auto_settle_disabled_at.is_some();
    let choice = |label: &str, enabled: bool| {
        let reference = reference.clone();
        MenuItem::new(t(app, label, &[])).radio(never != enabled).on_select(move |app, tx| {
            let done = report("Failed to update auto-settle");
            t3_store::set_auto_settle(app, tx, &reference, enabled, done);
        })
    };
    let item = MenuItem::new(t(app, "Auto-settle behavior", &[])).icon(Icon::Timer);
    item.submenu(|menu| menu.item(choice("Follow settings", true)).item(choice("Never", false)))
}

fn copy_item(app: &App, reference: &ThreadRef, thread: &Thread) -> MenuItem {
    let value = |label: String, icon: Icon, value: Option<String>| {
        let item = MenuItem::new(label).icon(icon).disabled(value.is_none());
        item.on_select(move |_, tx| copy(tx, value.clone().unwrap_or_default()))
    };
    let path = thread_and_project(app, reference).map(|(thread, project)| folder(thread, project));
    let path = path.filter(|path| !path.is_empty());
    let id = reference.thread.to_string();
    let branch = t_in(app, "copy the git branch name", "Branch", &[]);
    let folder = t_in(app, "copy the file path", "Path", &[]);
    MenuItem::new(t(app, "Copy other", &[])).icon(Icon::Copy).submenu(|menu| {
        menu.item(value(t(app, "Thread ID", &[]), Icon::Hash, Some(id)))
            .separator()
            .item(value(branch, Icon::GitBranch, thread.branch.clone()))
            .item(value(folder, Icon::Folder, path))
    })
}

fn copy_link(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let (environment, id) = (encoded(&thread.environment), encoded(&thread.thread));
    copy(tx, format!("https://app.t3.codes/threads/{environment}/{id}"));
    let copied = t(app, "Thread copied", &[]);
    toast(app, tx, Toast::success(copied).key("thread-copied"));
}

/// Percent-encodes one part of a URL path.
pub fn encoded(part: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    let encode = |byte: u8| {
        if plain(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }
    };
    part.bytes().map(encode).collect()
}

fn toggle_settled(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    match app.get::<Store>().thread(thread).map(|thread| thread.is_settled()) {
        Some(true) => t3_store::unsettle(app, tx, thread, report("Failed to un-settle thread")),
        Some(false) => t3_store::settle(app, tx, thread, report("Failed to settle thread")),
        None => {}
    }
}

fn toggle_pinned(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    fn unpin(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
        t3_store::unpin(app, tx, thread, report("Failed to unpin thread"));
    }
    let Some(found) = app.get::<Store>().thread(thread) else { return };
    if !found.is_pinned() {
        return t3_store::pin(app, tx, thread, None, report("Failed to pin thread"));
    }
    if !client::settings(app).confirm_thread_unpin {
        return unpin(app, tx, thread);
    }
    let question =
        Confirm::new(t3_prefs::t!(app, "Unpin thread \"{title}\"?", title = found.title.clone()))
            .body(t(app, "This will move the thread out of your pinned section.", &[]))
            .action(t(app, "Unpin", &[]));
    let thread = thread.clone();
    confirm(app, tx, question.on_confirm(move |app, tx| unpin(app, tx, &thread)));
}

fn regenerate_title(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    t3_store::regenerate_title(app, tx, thread, report("Failed to regenerate title"));
}

/// Leaves a thread that is gone, unless the person has moved on already.
fn leave(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if current(app) == Some(thread) {
        app.emit(tx, Navigate(Route::Home));
    }
}

fn archive(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    fn run(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
        let archived = thread.clone();
        t3_store::archive(app, tx, thread, move |app, tx, result| {
            if result.is_ok() {
                leave(app, tx, &archived);
            }
            report("Failed to archive thread")(app, tx, result);
        });
    }
    let Some(found) = app.get::<Store>().thread(thread) else { return };
    if !client::settings(app).confirm_thread_archive {
        return run(app, tx, thread);
    }
    let title = t3_prefs::t!(app, "Archive thread \"{title}\"?", title = found.title.clone());
    let question = Confirm::new(title).action(t(app, "Archive", &[]));
    let thread = thread.clone();
    confirm(app, tx, question.on_confirm(move |app, tx| run(app, tx, &thread)));
}

fn delete(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    fn run(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
        let deleted = thread.clone();
        t3_store::delete_thread(app, tx, thread, move |app, tx, result| {
            if result.is_ok() {
                leave(app, tx, &deleted);
            }
            report("Failed to delete thread")(app, tx, result);
        });
    }
    let Some(found) = app.get::<Store>().thread(thread) else { return };
    if !client::settings(app).confirm_thread_delete {
        return run(app, tx, thread);
    }
    let title = t3_prefs::t!(app, "Delete thread \"{title}\"?", title = found.title.clone());
    let question = Confirm::new(title)
        .body(t(app, "This permanently clears conversation history for this thread.", &[]))
        .action(t(app, "Delete", &[]))
        .danger();
    let thread = thread.clone();
    confirm(app, tx, question.on_confirm(move |app, tx| run(app, tx, &thread)));
}

/// Every group in use on the thread's server, by name.
fn groups(app: &App, environment: &str) -> Vec<ThreadGroup> {
    let shell = app.get::<Store>().shell(environment);
    let threads = shell.into_iter().flat_map(|shell| shell.threads());
    let open = threads.filter(|thread| !thread.is_archived());
    let mut groups: Vec<ThreadGroup> = open.filter_map(|thread| thread.group.clone()).collect();
    groups.sort_by_cached_key(|group| (group.name.to_lowercase(), group.id.clone()));
    groups.dedup_by(|a, b| a.id == b.id);
    groups
}

fn group_items(app: &App, reference: &ThreadRef, thread: &Thread) -> Vec<MenuItem> {
    if !server::settings(app, &reference.environment).thread_groups_enabled {
        return Vec::new();
    }
    let say = |text: &str| t(app, text, &[]);
    let name = |label: String| {
        let reference = reference.clone();
        MenuItem::new(label).on_select(move |app, tx| {
            app.get_mut::<Header>().group = Some((reference.clone(), TextEdit::default()));
            t3_ui::open(app, tx, GROUP);
        })
    };
    let own = thread.group.as_ref();
    let groups = groups(app, &reference.environment);
    let choose = if groups.is_empty() {
        name(say(if own.is_some() { "Move to group…" } else { "Add to group…" }))
    } else {
        let label = say(if own.is_some() { "Move to group" } else { "Add to group" });
        MenuItem::new(label).submenu(|menu| {
            let groups = groups.into_iter().map(|group| {
                let mine = own.is_some_and(|own| own.id == group.id);
                let reference = reference.clone();
                MenuItem::new(group.name.clone())
                    .key(format!("group-{}", group.id))
                    .checked(mine)
                    .on_select(move |app, tx| set_group(app, tx, &reference, Some(group.clone())))
            });
            menu.items(groups).separator().item(name(say("New group…")))
        })
    };
    let leave = own.map(|_| {
        let reference = reference.clone();
        MenuItem::new(say("Remove from group"))
            .icon(Icon::Ungroup)
            .on_select(move |app, tx| set_group(app, tx, &reference, None))
    });
    std::iter::once(choose.icon(Icon::ListTree)).chain(leave).collect()
}

fn set_group(app: &mut App, tx: &mut Tx, thread: &ThreadRef, group: Option<ThreadGroup>) {
    t3_store::set_group(app, tx, thread, group, report("Failed to update group"));
}

fn save_group(app: &mut App, tx: &mut Tx) {
    let Some((thread, name)) = &app.get::<Header>().group else { return };
    let name: String = name.text.trim().chars().take(GROUP_NAME).collect();
    if name.is_empty() {
        return;
    }
    let thread = thread.clone();
    let named = groups(app, &thread.environment)
        .into_iter()
        .find(|group| group.name.to_lowercase() == name.to_lowercase());
    let group = named.unwrap_or_else(|| ThreadGroup { id: new_id(), name, icon: None });
    t3_ui::close(app, tx, GROUP);
    set_group(app, tx, &thread, Some(group));
}

pub fn group_dialog(app: &App) {
    let Some((_, name)) = &app.get::<Header>().group else { return };
    let say = |text: &str| t(app, text, &[]);
    Dialog::new(GROUP, say("Add to group")).width(448.0).build(app, |dialog| {
        let field = input(name, say("Group name"), FieldSize::Md)
            .placeholder(say("Group name"))
            .on_edit_opt(|app: &mut App| {
                app.get_mut::<Header>().group.as_mut().map(|(_, name)| name)
            })
            .on_submit(save_group)
            .autofocus()
            .build(&app.kit);
        let create = Button::new(say("Create group")).key("group-save").primary();
        dialog
            .child(field)
            .cancel(say("Cancel"))
            .action(create.disabled(name.text.trim().is_empty()).on_press(save_group))
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn link_parts_are_safe_in_a_path() {
        assert_eq!(super::encoded("local:a/b (1)"), "local%3Aa%2Fb%20%281%29");
        assert_eq!(super::encoded("a-b_c.é"), "a-b_c%2E%C3%A9");
    }
}
