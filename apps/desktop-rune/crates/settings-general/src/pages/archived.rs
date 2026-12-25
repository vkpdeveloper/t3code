//! Archived threads of the chosen scope, by project.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use rune::{Cx, El, GrowthSpec, Key, KeyEvent, PointerPress, TextEdit, Tx, col, el, row, text};
use t3_core::intent::{Connected, ModalChanged};
use t3_core::{App, EnvironmentId, Route, ThreadRef};
use t3_prefs::{client, now_ms, t, t_in, tr};
use t3_rpc::RpcError;
use t3_sidebar_chrome::{self as chrome, ProjectGroup};
use t3_store::{Store, Thread, delete_thread, load_archived, unarchive};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Empty, FieldSize, Icon, MenuItem, Toast, confirm,
    context_menu, error_state, font, icon, open_menu_at, search_input, settings_card,
    settings_label, settings_line, toast,
};

use super::page;
use crate::scope::{self, ScopeChanged, Target};

const MENU: &str = "archived-thread-menu";
const ROW: f32 = 61.0;

#[derive(Default)]
struct Archive {
    query: TextEdit,
    /// Threads with a request under way.
    pending: HashSet<ThreadRef>,
    /// The thread the context menu is for.
    menu: Option<ThreadRef>,
}

pub fn register(app: &mut App) {
    app.insert(Archive::default());
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        if *route == Some(Route::Settings("archived")) {
            load(app);
        }
    });
    app.on::<ScopeChanged>(|app, _, _| load_if_shown(app));
    app.on::<Connected>(|app, _, _| load_if_shown(app));
}

fn load_if_shown(app: &mut App) {
    if app.shows(&Route::Settings("archived")) {
        load(app);
    }
}

fn load(app: &mut App) {
    for environment in environments(app) {
        load_archived(app, &environment);
    }
}

/// The connected servers in the scope.
fn environments(app: &App) -> Vec<EnvironmentId> {
    let mut found = Vec::new();
    for Target { environment, .. } in scope::scope(app).targets {
        if app.environments.contains_key(&environment) && !found.contains(&environment) {
            found.push(environment);
        }
    }
    found
}

struct Entry {
    at: ThreadRef,
    thread: Arc<Thread>,
    /// Set when the page shows more than one machine.
    machine: Option<String>,
}

struct Section<'a> {
    key: String,
    group: &'a ProjectGroup,
    entries: Vec<Entry>,
}

fn sections<'a>(app: &App, groups: &'a [ProjectGroup]) -> Vec<Section<'a>> {
    let scope = scope::scope(app);
    let store = app.get::<Store>();
    let machines = chrome::environments(app);
    let mut projects = HashMap::new();
    for group in groups {
        for member in &group.members {
            projects.insert((&*member.environment, &*member.project.id), (group, member));
        }
    }
    let wanted = |environment: &EnvironmentId, project: &str| {
        scope.targets.iter().any(|target| {
            target.environment == *environment
                && target.project.as_ref().is_none_or(|chosen| **chosen == *project)
        })
    };
    let mut found = Vec::new();
    for environment in environments(app) {
        let Some(archived) = store.shell(&environment).and_then(|shell| shell.archived()) else {
            continue;
        };
        for thread in archived.filter(|thread| wanted(&environment, &thread.project_id)) {
            if let Some(place) = projects.get(&(&*environment, &*thread.project_id)) {
                found.push((environment.clone(), *place, thread.clone()));
            }
        }
    }
    let several = found.iter().any(|(environment, ..)| *environment != found[0].0);
    let mut sections: Vec<Section<'a>> = Vec::new();
    let mut places = HashMap::new();
    for (environment, (group, member), thread) in found {
        let key = if several { group.key.clone() } else { member.key.clone() };
        let place = *places.entry(key.clone()).or_insert_with(|| {
            sections.push(Section { key, group, entries: Vec::new() });
            sections.len() - 1
        });
        let machine = several.then(|| {
            let known = machines.iter().find(|machine| machine.id == environment);
            known.map_or_else(|| environment.to_string(), |machine| machine.label.clone())
        });
        let at = ThreadRef { environment, thread: thread.id.to_string().into() };
        sections[place].entries.push(Entry { at, thread, machine });
    }
    for section in &mut sections {
        section.entries.sort_by(|left, right| {
            let when = |entry: &Entry| entry.thread.archived_at.unwrap_or(entry.thread.created_at);
            when(right).cmp(&when(left)).then_with(|| right.at.thread.cmp(&left.at.thread))
        });
    }
    sections
}

/// Keeps what matches, in the archive's order.
fn search(sections: &mut Vec<Section<'_>>, query: &str) {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return;
    }
    for section in &mut *sections {
        let root = |entry: &Entry| {
            let members = section.group.members.iter();
            let mut here = members.filter(|member| member.environment == entry.at.environment);
            let project = here.find(|member| *member.project.id == *entry.thread.project_id);
            project.map(|member| member.project.workspace_root.clone()).unwrap_or_default()
        };
        let keep = |entry: &Entry| {
            let machine = entry.machine.as_deref().unwrap_or_default();
            let all = [&*entry.thread.title, &*section.group.title, &root(entry), machine];
            let all = all.join("\n").to_lowercase();
            words.iter().all(|word| all.contains(word))
        };
        let kept: Vec<bool> = section.entries.iter().map(keep).collect();
        let mut kept = kept.into_iter();
        section.entries.retain(|_| kept.next().unwrap_or_default());
    }
    sections.retain(|section| !section.entries.is_empty());
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let sidebar = chrome::scope(app);
    let mut found = sections(app, &sidebar.groups);
    if found.is_empty() {
        return nothing(app).key("archive");
    }
    let query = &app.get::<Archive>().query;
    search(&mut found, &query.text);
    let field = search_input(query, t(app, "Search archived threads", &[]), FieldSize::Md)
        .on_edit(|app: &mut App| &mut app.get_mut::<Archive>().query)
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let query = &mut app.get_mut::<Archive>().query;
            if event.key != Key::Escape || query.text.is_empty() {
                return false;
            }
            *query = TextEdit::new("");
            tx.animated();
            true
        })
        .build(&app.kit)
        .key("archive-search")
        .w_full();
    let menu = context_menu(app, MENU, el(), |menu| {
        let Some(at) = app.get::<Archive>().menu.clone() else { return menu };
        let delete = at.clone();
        menu.items([
            MenuItem::new(t(app, "Unarchive", &[]))
                .key("unarchive")
                .icon(Icon::ArchiveX)
                .on_select(move |app, tx| restore(app, tx, &at)),
            MenuItem::new(delete_word(app))
                .key("delete")
                .icon(Icon::Trash2)
                .danger()
                .on_select(move |app, tx| ask_delete(app, tx, &delete)),
        ])
    });
    let top = col().key("archive").w_full().child(field).child(menu);
    if found.is_empty() {
        let none = Empty::new(t(app, "No matching archived threads", &[]))
            .description(t(app, "Try another title, project, or environment.", &[]))
            .icon(Icon::Search)
            .build(app);
        return page([top, none]);
    }
    page(std::iter::once(top).chain(found.into_iter().map(|section| project(app, section))))
}

/// Loading, a failure, or an archive with nothing in it.
fn nothing(app: &App) -> El {
    let store = app.get::<Store>();
    let environments = environments(app);
    let shells = || environments.iter().map(|environment| store.shell(environment));
    let missing = |shell: &Option<&t3_store::Shell>| shell.is_none_or(|s| s.archived().is_none());
    if !environments.is_empty() && shells().any(|shell| missing(&shell)) {
        let failed = shells().flatten().find_map(|shell| shell.error().map(str::to_owned));
        if let Some(reason) = failed {
            let title = t(app, "Could not load archived threads", &[]);
            return error_state(app, title, reason, |app, _| load(app));
        }
        return Empty::new(t(app, "Loading archived threads", &[]))
            .description(t(app, "Checking connected environments.", &[]))
            .icon(Icon::Archive)
            .build(app);
    }
    let empty = Empty::new(t(app, "No archived threads", &[]))
        .description(t(app, "Threads you archive stay here and can be restored at any time.", &[]))
        .icon(Icon::Archive)
        .build(app);
    let tiles = row()
        .w_full()
        .max_w(520.0)
        .gap(12.0)
        .child(tile(app, Icon::Archive, "Archive a thread", "From its menu in the sidebar."))
        .child(tile(app, Icon::CheckCheck, "Settled threads", "Cleared from Settled."));
    col().w_full().items_center().pt(80.0).gap(8.0).child(empty).child(tiles)
}

fn tile(app: &App, mark: Icon, title: &str, about: &str) -> El {
    let c = &app.colors;
    let title = text(t(app, title, &[])).font(font::BODY_MEDIUM).color(c.text);
    let about = text(t(app, about, &[])).font(font::SMALL).color(c.text_muted);
    let words = col().w_full().gap(2.0).child(title).child(about.wrap().shrink());
    let inside = col().w_full().gap(10.0).padding(16.0);
    let inside = inside.child(icon(mark, 16.0).color(c.text_faint)).child(words);
    settings_card(app).grow(1.0).flex_basis(0.0).min_w(0.0).child(inside)
}

fn project(app: &App, section: Section<'_>) -> El {
    let title = row()
        .w_full()
        .px(16.0)
        .gap(6.0)
        .items_center()
        .child(chrome::group_icon(app, section.group, 14.0))
        .child(settings_label(app, &section.group.title).shrink());
    let entries = Rc::new(section.entries);
    let keys = Rc::clone(&entries);
    let rows = col()
        .key(format!("archived-rows-{}", section.key))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            entries.len(),
            ROW,
            move |_: &App, at| keys[at].at.thread.to_string().into(),
            move |app: &App, at| {
                let line = entry(app, &entries[at]);
                let line = if at == 0 { line } else { col().child(settings_line(app)).child(line) };
                line.w_full()
            },
        );
    let card = settings_card(app).child(rows);
    col().key(format!("archived-{}", section.key)).w_full().gap(8.0).child(title).child(card)
}

fn delete_word(app: &App) -> String {
    t_in(app, "verb, deletes a thread", "Delete", &[])
}

fn entry(app: &App, entry: &Entry) -> El {
    let (c, thread) = (&app.colors, &entry.thread);
    let (now, words) = (now_ms(), tr(app));
    let archived = thread.archived_at.unwrap_or(thread.created_at);
    let times = [
        ("archived", words.ago(archived.0, now).into()),
        ("created", words.ago(thread.created_at.0, now).into()),
    ];
    let when = t(app, "Archived {archived} · Created {created}", &times);
    let about = match &entry.machine {
        Some(machine) => format!("{machine} · {when}"),
        None => when,
    };
    let busy = app.get::<Archive>().pending.contains(&entry.at);
    let action = |name: &str, mark: Icon, kind, label: String| {
        Button::icon(mark, label)
            .key(format!("archived-{name}-{}", entry.at.thread))
            .kind(kind)
            .size(ButtonSize::Sm)
            .disabled(busy)
    };
    let (at, gone, right) = (entry.at.clone(), entry.at.clone(), entry.at.clone());
    let back = action("restore", Icon::ArchiveX, ButtonKind::Outline, t(app, "Unarchive", &[]))
        .on_press(move |app, tx| restore(app, tx, &at));
    let delete = action("delete", Icon::Trash2, ButtonKind::DangerOutline, delete_word(app))
        .on_press(move |app, tx| ask_delete(app, tx, &gone));
    let title = text(&thread.title).font(font::BODY_MEDIUM).color(c.text).truncate();
    let about = text(about).font(font::SMALL).color(c.text_muted).truncate();
    row()
        .w_full()
        .min_h(ROW - 1.0)
        .px(16.0)
        .py(10.0)
        .gap(16.0)
        .items_center()
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            let archive = app.get_mut::<Archive>();
            if !archive.pending.contains(&right) {
                archive.menu = Some(right.clone());
                open_menu_at(app, tx, MENU, [press.x, press.y]);
            }
        })
        .child(col().grow(1.0).min_w(0.0).gap(2.0).child(title).child(about))
        .child(row().gap(8.0).child(back.build(app)).child(delete.build(app)))
}

fn restore(app: &mut App, tx: &mut Tx, at: &ThreadRef) {
    if begin(app, tx, at) {
        unarchive(app, tx, at, finish(at, "Failed to unarchive thread"));
    }
}

fn ask_delete(app: &mut App, tx: &mut Tx, at: &ThreadRef) {
    let run_at = at.clone();
    let run = move |app: &mut App, tx: &mut Tx| {
        if begin(app, tx, &run_at) {
            delete_thread(app, tx, &run_at, finish(&run_at, "Failed to delete thread"));
        }
    };
    if client::settings(app).confirm_thread_delete {
        let title = title(app, at).unwrap_or_default();
        let question =
            Confirm::new(t(app, r#"Delete thread "{title}"?"#, &[("title", title.into())]))
                .body(t(app, "This permanently clears conversation history for this thread.", &[]))
                .action(delete_word(app))
                .danger()
                .on_confirm(run);
        confirm(app, tx, question);
    } else {
        run(app, tx);
    }
}

fn title(app: &App, at: &ThreadRef) -> Option<String> {
    let mut archived = app.get::<Store>().shell(&at.environment)?.archived()?;
    archived.find(|thread| *thread.id == *at.thread).map(|thread| thread.title.clone())
}

fn begin(app: &mut App, tx: &mut Tx, at: &ThreadRef) -> bool {
    tx.animated();
    app.get_mut::<Archive>().pending.insert(at.clone())
}

fn finish(
    at: &ThreadRef,
    title: &'static str,
) -> impl FnOnce(&mut App, &mut Tx, Result<(), RpcError>) + Send + 'static {
    let at = at.clone();
    move |app, tx, result| {
        app.get_mut::<Archive>().pending.remove(&at);
        if let Err(error) = result {
            let title = t(app, title, &[]);
            toast(app, tx, Toast::error(title).description(error.to_string()));
        }
        tx.animated();
    }
}
