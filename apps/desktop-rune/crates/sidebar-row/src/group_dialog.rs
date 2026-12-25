//! Putting threads in groups: the dialogs that name, rename and dissolve one.

use std::sync::Arc;

use rune::{El, TextEdit, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{Store, Thread, ThreadGroup};
use t3_ui::{
    Button, Confirm, Dialog, FieldSize, close, confirm, font, input, labelled, open, project_icon,
};

use crate::actions::or_toast;
use crate::group::mark;
use crate::state::{Rows, rows};

const DIALOG: &str = "sidebar-thread-group";
const NAME_LIMIT: usize = 80;
const FAILED: &str = "Some threads could not be updated";

/// What the dialog holds. It outlives the dialog so that can fade out as it was.
pub struct GroupDialog {
    task: Task,
    name: TextEdit,
}

enum Task {
    Add(Vec<ThreadRef>),
    Edit(ThreadGroup),
}

/// The name as a server stores it, `None` when nothing is left of it.
fn clean_name(name: &str) -> Option<String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name: String = name.trim().chars().take(NAME_LIMIT).collect();
    let name = name.trim_end();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Every group with a thread still in play, by name.
fn listed(app: &App) -> Vec<ThreadGroup> {
    let mut groups: Vec<ThreadGroup> = Vec::new();
    for (_, thread) in app.get::<Store>().threads() {
        let Some(group) = &thread.group else { continue };
        if thread.is_settled() {
            continue;
        }
        match groups.iter_mut().find(|known| known.id == group.id) {
            Some(known) if known.icon.is_none() => known.icon.clone_from(&group.icon),
            Some(_) => {}
            None => groups.push(group.clone()),
        }
    }
    groups.sort_by_cached_key(|group| group.name.to_lowercase());
    groups
}

/// Opens the dialog that puts threads in a new group or one that exists.
pub fn add(app: &mut App, tx: &mut Tx, threads: Vec<ThreadRef>) {
    show(app, tx, GroupDialog { task: Task::Add(threads), name: TextEdit::default() });
}

/// Opens the dialog that renames a group.
pub fn edit(app: &mut App, tx: &mut Tx, group: ThreadGroup) {
    let name = TextEdit::new(&group.name);
    show(app, tx, GroupDialog { task: Task::Edit(group), name });
}

fn show(app: &mut App, tx: &mut Tx, dialog: GroupDialog) {
    app.get_mut::<Rows>().group_dialog = Some(dialog);
    open(app, tx, DIALOG);
}

/// Asks, then takes every member out of the group.
pub fn dissolve(app: &mut App, tx: &mut Tx, group: &str) {
    let group = group.to_owned();
    let ask = Confirm::new(t(app, "Ungroup threads", &[]))
        .body(t(app, "Threads stay in their current lists.", &[]))
        .action(t(app, "Ungroup threads", &[]))
        .cancel_label(t(app, "Cancel", &[]));
    confirm(
        app,
        tx,
        ask.on_confirm(move |app, tx| {
            let members = members(app, &group);
            set(app, tx, &members, None);
        }),
    );
}

/// Every thread of the group on every machine, including those no list shows.
fn members(app: &App, group: &str) -> Vec<ThreadRef> {
    let mut members = Vec::new();
    for (environment, shell) in app.get::<Store>().shells() {
        let inside = |it: &&Arc<Thread>| it.group.as_ref().is_some_and(|it| &*it.id == group);
        members.extend(shell.threads().filter(inside).map(|thread| ThreadRef {
            environment: environment.clone(),
            thread: thread.id.clone(),
        }));
    }
    members
}

pub fn set(app: &mut App, tx: &mut Tx, threads: &[ThreadRef], group: Option<ThreadGroup>) {
    for thread in threads {
        t3_store::set_group(app, tx, thread, group.clone(), or_toast(FAILED));
    }
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(dialog) = &rows(app).group_dialog else { return };
    let Some(name) = clean_name(&dialog.name.text) else { return };
    match &dialog.task {
        Task::Add(threads) => {
            let threads = threads.clone();
            let known = named(&listed(app), &name).cloned();
            let new = || ThreadGroup { id: t3_store::new_id().into(), name, icon: None };
            set(app, tx, &threads, Some(known.unwrap_or_else(new)));
        }
        Task::Edit(group) => {
            let members = members(app, &group.id);
            let icon = group.icon.clone().or_else(|| {
                listed(app).into_iter().find(|it| it.id == group.id).and_then(|it| it.icon)
            });
            let group = ThreadGroup { id: group.id.clone(), name, icon };
            set(app, tx, &members, Some(group));
        }
    }
    close(app, tx, DIALOG);
}

fn named<'a>(groups: &'a [ThreadGroup], name: &str) -> Option<&'a ThreadGroup> {
    let name = name.to_lowercase();
    groups.iter().find(|group| group.name.to_lowercase() == name)
}

pub fn dialog(app: &App) {
    let Some(state) = &rows(app).group_dialog else { return };
    let title = match state.task {
        Task::Add(_) => "Add to group",
        Task::Edit(_) => "Edit group",
    };
    Dialog::new(DIALOG, t(app, title, &[])).width(448.0).build(app, |dialog| {
        let name = clean_name(&state.name.text);
        let label = t(app, "Group name", &[]);
        let field = input(&state.name, label.clone(), FieldSize::Md)
            .on_edit_opt(|app: &mut App| {
                app.get_mut::<Rows>().group_dialog.as_mut().map(|dialog| &mut dialog.name)
            })
            .on_submit(submit)
            .autofocus()
            .build(&app.kit)
            .key("group-name");
        let mut dialog = dialog.child(labelled(app, label, field, None));
        let action = match &state.task {
            Task::Edit(_) => "Save",
            Task::Add(threads) => {
                let groups = listed(app);
                let matching = matching(app, &groups, &state.name.text, threads);
                if !matching.is_empty() {
                    dialog = dialog.child(col().w_full().gap(2.0).children(matching));
                }
                let exists = name.as_deref().is_some_and(|name| named(&groups, name).is_some());
                if exists { "Add to group" } else { "Create group" }
            }
        };
        dialog.cancel(t(app, "Cancel", &[])).action(
            Button::new(t(app, action, &[]))
                .key("group-submit")
                .primary()
                .disabled(name.is_none())
                .on_press(submit),
        )
    });
}

/// The groups the typed name could mean. Picking one puts the threads in it.
fn matching(app: &App, groups: &[ThreadGroup], typed: &str, threads: &[ThreadRef]) -> Vec<El> {
    let c = &app.colors;
    let typed = typed.trim().to_lowercase();
    let store = app.get::<Store>();
    let holds_all = |group: &ThreadGroup| {
        let inside = |thread| {
            store
                .thread(thread)
                .and_then(|it| it.group.as_ref())
                .is_some_and(|it| it.id == group.id)
        };
        threads.iter().all(inside)
    };
    let shown = groups
        .iter()
        .filter(|group| group.name.to_lowercase().contains(&typed) && !holds_all(group));
    shown
        .map(|group| {
            let (group, threads) = (group.clone(), threads.to_vec());
            row()
                .key(format!("group-{}", group.id))
                .w_full()
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .hover_fill(c.row_highlight)
                .focusable(true)
                .press_on_return()
                .role("button")
                .label(group.name.clone())
                .children(
                    group
                        .icon
                        .as_ref()
                        .map(|icon| project_icon(app, &group.name, mark(icon).as_ref(), 16.0)),
                )
                .child(text(group.name.clone()).font(font::BODY).color(c.text).truncate().shrink())
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    set(app, tx, &threads, Some(group.clone()));
                    close(app, tx, DIALOG);
                })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::clean_name;

    #[test]
    fn names_are_stored_as_one_short_line() {
        assert_eq!(clean_name("  Release\n4.2 ").as_deref(), Some("Release 4.2"));
        assert_eq!(clean_name(" \t"), None);
        assert_eq!(clean_name(&"é".repeat(90)).map(|name| name.chars().count()), Some(80));
    }
}
