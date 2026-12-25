//! Moving a thread to another project on its machine.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Id, Project, Relationship, Store, Thread};
use t3_ui::{Button, Dialog, FieldSize, Icon, Toast, close, font, icon, open, search_input, toast};

use crate::handoff::radio_row;

const DIALOG: &str = "thread-workspace";

#[derive(Default)]
pub struct Moving {
    thread: Option<ThreadRef>,
    search: TextEdit,
    picked: Option<Target>,
    saving: bool,
    error: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Target {
    Project(Id),
    /// An empty folder of its own.
    Scratch,
}

fn moving(app: &mut App) -> &mut Moving {
    app.get_mut::<Moving>()
}

/// Whether to offer another project: the thread stands on its own and is not on its way elsewhere.
pub fn can_change_project(app: &App, environment: &str, thread: &Thread) -> bool {
    let lineage = &thread.lineage;
    let free = thread.handoff.as_ref().is_none_or(|it| &*it.state == "failed");
    free && !lineage.side_chat
        && lineage.relationship_to_parent != Some(Relationship::Subagent)
        && app.environments.contains_key(environment)
        && server::capability(app, environment, "threadWorkspaceMoves")
}

/// Asks which project the thread goes to.
pub fn open_change_project(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    *moving(app) = Moving { thread: Some(thread.clone()), ..Moving::default() };
    open(app, tx, DIALOG);
}

/// The projects that match the search. The thread's own is there only while the thread works in a
/// worktree, which it would then leave.
fn choices<'a>(app: &'a App, at: &EnvironmentId, thread: &Thread, query: &str) -> Vec<&'a Project> {
    let query = query.trim().to_lowercase();
    let has = |words: &str| words.to_lowercase().contains(&query);
    let projects = app.get::<Store>().projects().filter(|(environment, project)| {
        *environment == at
            && project.archived_at.is_none()
            && !server::is_scratch(app, at, &project.workspace_root)
            && (project.id != thread.project_id || thread.worktree_path.is_some())
            && (has(&project.title) || has(&project.workspace_root))
    });
    projects.map(|(_, project)| &**project).collect()
}

pub fn dialog(app: &App) {
    let c = &app.colors;
    let state = app.get::<Moving>();
    let words = "The conversation stays with the thread. Files stay in their current folder.";
    let dialog = Dialog::new(DIALOG, t(app, "Move thread to project", &[]))
        .description(t(app, words, &[]))
        .width(512.0)
        .locked(state.saving);
    dialog.build(app, |dialog| {
        let store = app.get::<Store>();
        let Some(at) = &state.thread else { return dialog };
        let Some(thread) = store.thread(at) else { return dialog };
        let own = store.project(&at.environment, &thread.project_id);
        let label = t(app, "Search projects", &[]);
        let search = search_input(&state.search, label, FieldSize::Md)
            .on_edit(|app: &mut App| &mut moving(app).search)
            .disabled(state.saving)
            .autofocus()
            .build(&app.kit);
        let root = own.map(|own| own.workspace_root.as_str());
        let source = thread.worktree_path.as_deref().or(root).map(|path| {
            let path = text(path.to_owned()).font(font::MONO).color(c.text_muted).wrap();
            let label = t(app, "Current folder", &[]);
            let label = text(label).font(font::BODY_MEDIUM).color(c.text);
            col().w_full().gap(4.0).child(label).child(path)
        });

        let projects = choices(app, &at.environment, thread, &state.search.text);
        let is_scratch =
            |own: &Project| server::is_scratch(app, &at.environment, &own.workspace_root);
        let offers_scratch =
            state.search.text.trim().is_empty() && !own.is_some_and(|own| is_scratch(own));
        // A choice the search hides does not count.
        let picked = state.picked.as_ref().filter(|picked| match picked {
            Target::Project(id) => projects.iter().any(|project| project.id == *id),
            Target::Scratch => offers_scratch,
        });
        let option = |target: Target, label: String, content: El| {
            let on = picked == Some(&target);
            let key = match &target {
                Target::Project(id) => format!("move-to-{id}"),
                Target::Scratch => "move-to-none".into(),
            };
            let line = radio_row(app, key, label, (on, !state.saving), content);
            if state.saving {
                return line;
            }
            line.on_press(move |app: &mut App, tx: &mut Tx| {
                moving(app).picked = Some(target.clone());
                tx.animated();
            })
        };
        let name = |mark: El, name: String| {
            let name = text(name).font(font::BODY_MEDIUM).color(c.text).truncate();
            row().w_full().gap(6.0).items_center().child(mark).child(name)
        };
        let rows = projects.iter().map(|project| {
            let mark = t3_images::project(app, &at.environment, project, 16.0);
            let path = text(project.workspace_root.clone()).font(font::MONO).color(c.text_muted);
            let content = col()
                .w_full()
                .gap(2.0)
                .child(name(mark, project.title.clone()))
                .child(path.truncate().elide_middle());
            option(Target::Project(project.id.clone()), project.title.clone(), content)
        });
        let scratch = offers_scratch.then(|| {
            let mark = icon(Icon::MessageSquareDashed, 16.0).color(c.text_faint);
            let label = t(app, "No project", &[]);
            option(Target::Scratch, label.clone(), name(mark, label))
        });
        let list = if projects.is_empty() && !offers_scratch {
            text(t(app, "No matching projects.", &[])).font(font::BODY).color(c.text_muted)
        } else {
            col()
                .w_full()
                .gap(2.0)
                .role("radiogroup")
                .label(t(app, "Destination project", &[]))
                .children(rows)
                .children(scratch)
        };
        let error = state.error.clone();
        let error =
            error.map(|error| text(error).font(font::BODY).color(c.error).wrap().role("alert"));

        let label = if state.saving { "Saving…" } else { "Move thread" };
        let start = Button::new(t(app, label, &[]))
            .key("move-thread")
            .primary()
            .disabled(state.saving || picked.is_none());
        let (thread, target) = (at.clone(), picked.cloned());
        let start = start.on_press(move |app, tx| {
            if let Some(target) = &target {
                start_move(app, tx, &thread, target);
            }
        });
        dialog
            .child(col().w_full().gap(16.0).child(search).children(source).child(list))
            .child(col().key("error").w_full().children(error))
            .cancel(t(app, "Cancel", &[]))
            .action(start)
    });
}

fn start_move(app: &mut App, tx: &mut Tx, thread: &ThreadRef, target: &Target) {
    if !app.environments.contains_key(&thread.environment) {
        moving(app).error = Some(t(app, "This environment is not connected.", &[]));
        tx.animated();
        return;
    }
    let state = moving(app);
    (state.saving, state.error) = (true, None);
    tx.animated();
    let target = match target {
        Target::Project(id) => json!({ "type": "project", "projectId": id }),
        Target::Scratch => json!({ "type": "scratch" }),
    };
    let payload = json!({ "threadId": thread.thread, "target": target });
    let method = "threads.moveWorkspace";
    let done = move |app: &mut App, tx: &mut Tx, answer: Result<Value, t3_core::RpcError>| {
        let state = moving(app);
        state.saving = false;
        match answer {
            Ok(_) => {
                close(app, tx, DIALOG);
                let title = t(app, "Thread workspace updated", &[]);
                toast(app, tx, Toast::success(title));
            }
            Err(error) => state.error = Some(error.to_string()),
        }
        tx.animated();
    };
    app.call(&thread.environment, method, payload, done);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnect_before_confirmation_leaves_the_dialog_usable() {
        let mut app = App::default();
        app.insert(Moving::default());
        let thread = ThreadRef { environment: "gone".into(), thread: "t".into() };
        start_move(&mut app, &mut Tx::default(), &thread, &Target::Scratch);
        assert!(!moving(&mut app).saving);
        assert!(moving(&mut app).error.is_some());
    }
}
