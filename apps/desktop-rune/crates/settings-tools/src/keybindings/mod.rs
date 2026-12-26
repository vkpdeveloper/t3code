//! Settings, Keybindings: every command, the keys that run it and when they apply.

mod labels;
mod row;
mod rows;
mod when_editor;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use rune::{Chord, Cx, El, Key, KeyEvent, TextEdit, Tx, el, row as across, text};
use serde_json::json;
use t3_core::{App, Route, Slot};
use t3_prefs::keys::{self, Binding, KeybindingsChanged, When};
use t3_prefs::{SaveFailed, server, ui_state};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, SettingsSection, font, search_input};

use crate::common::{failed, muted, page, t};
use crate::scope;
use rows::Row;

const PAGE: &str = "keybindings";
/// Stands in for a row's id while a new shortcut is written.
const NEW: &str = "new";
/// Where the header keeps the editor chosen last.
const FAVORITE_EDITOR: &str = "header.editor";

/// What a row holds while it differs from what is saved.
#[derive(Clone, Default)]
struct Draft {
    chord: Option<Chord>,
    when: Option<When>,
}

#[derive(Default)]
struct Keybindings {
    query: TextEdit,
    rows: Rc<[Row]>,
    drafts: HashMap<String, Draft>,
    /// The row waiting for a key press.
    recording: Option<String>,
    /// The row whose condition is open for editing.
    editing: Option<String>,
    /// The new row shows, with the command picked for it so far.
    adding: Option<Option<Arc<str>>>,
    /// The row a save is under way for.
    saving: Option<String>,
}

impl Keybindings {
    fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|row| row.id == id)
    }

    fn draft(&mut self, id: &str) -> &mut Draft {
        let saved = self.rows.iter().find(|row| row.id == id);
        self.drafts.entry(id.to_owned()).or_insert_with(|| Draft {
            chord: saved.and_then(Row::chord),
            when: saved.and_then(Row::when).cloned(),
        })
    }
}

fn state(app: &mut App) -> &mut Keybindings {
    app.get_mut::<Keybindings>()
}

pub fn register(app: &mut App) {
    app.insert(Keybindings::default());
    app.fill(Slot::Settings(PAGE), view);
    keys::suspend(app, |app, tx| {
        let shown = app.shows(&Route::Settings(PAGE));
        shown
            && app
                .get::<Keybindings>()
                .recording
                .as_deref()
                .is_some_and(|id| tx.focus_within(&row::field_key(id)))
    });
    app.on::<KeybindingsChanged>(|app, tx, _| {
        let saved = state(app).saving.take();
        if saved.as_deref() == Some(NEW) {
            stop_adding(app, tx);
        } else if let Some(saved) = saved {
            state(app).drafts.remove(&saved);
        }
        if app.shows(&Route::Settings(PAGE)) {
            load(app, tx);
            tx.animated();
        }
    });
    app.on::<SaveFailed>(|app, _, _| state(app).saving = None);
}

fn load(app: &mut App, _: &mut Tx) {
    let mut rows = rows::rows(&keys::bindings(app), &keys::defaults());
    rows.retain(|row| keys::can_change(app, &row.command));
    let keybindings = state(app);
    keybindings.drafts.retain(|id, _| id == NEW || rows.iter().any(|row| row.id == *id));
    keybindings.rows = rows.into();
}

fn start_adding(app: &mut App, tx: &mut Tx) {
    state(app).adding = Some(None);
    tx.animated();
}

fn stop_adding(app: &mut App, tx: &mut Tx) {
    let keybindings = state(app);
    keybindings.adding = None;
    keybindings.drafts.remove(NEW);
    tx.animated();
}

/// Takes the keys pressed in a capture field. Escape puts the row back as it was.
fn capture(app: &mut App, id: &str, event: &KeyEvent, tx: &mut Tx) -> bool {
    let recording = state(app).recording.as_deref() == Some(id);
    let held = event.mods.cmd || event.mods.ctrl || event.mods.alt || event.mods.shift;
    if event.key == Key::Tab && !recording {
        return false;
    }
    if event.key == Key::Escape && !held {
        let keybindings = state(app);
        keybindings.recording = None;
        let saved = keybindings.row(id).cloned();
        let draft = keybindings.draft(id);
        draft.chord = saved.as_ref().and_then(Row::chord);
        if let Some(saved) = saved.filter(|saved| saved.unassigned) {
            draft.when = saved.when().cloned();
        }
        tx.focus_when_shown(if id == NEW { row::field_key(id) } else { row::pill_key(id) }, true);
        tx.animated();
        return true;
    }
    let Some(chord) = keys::recorded(event, tx).filter(|chord| keys::wire_text(chord).is_some())
    else {
        return true;
    };
    let keybindings = state(app);
    keybindings.recording = None;
    // Giving an unassigned row a shortcut brings back its default condition.
    let restored = keybindings
        .row(id)
        .filter(|row| row.unassigned)
        .map(|row| row.default.as_ref().and_then(|default| default.when.clone()));
    let draft = keybindings.draft(id);
    draft.chord = Some(chord);
    if let Some(when) = restored.filter(|_| rows::is_never(draft.when.as_ref())) {
        draft.when = when;
    }
    tx.animated();
    true
}

fn save(app: &mut App, tx: &mut Tx, id: &str) {
    let keybindings = app.get::<Keybindings>();
    let Some(draft) = keybindings.drafts.get(id).cloned() else { return };
    let saved = keybindings.row(id).and_then(|row| row.binding.clone());
    let command = match keybindings.row(id) {
        Some(row) => Some(row.command.clone()),
        None => keybindings.adding.clone().flatten(),
    };
    let (Some(command), Some(chord)) = (command, draft.chord) else { return };
    let binding = Binding { command, chord, when: draft.when };
    send(app, tx, id, &binding, saved.as_ref());
}

fn send(app: &mut App, tx: &mut Tx, id: &str, binding: &Binding, replace: Option<&Binding>) {
    if state(app).saving.is_some() {
        return;
    }
    state(app).saving = Some(id.to_owned());
    keys::save(app, tx, binding, replace);
}

/// Keeps the default's keys on record under a condition that never holds.
fn unassign(app: &mut App, tx: &mut Tx, id: &str) {
    let Some(saved) = app.get::<Keybindings>().row(id).and_then(|row| row.binding.clone()) else {
        return;
    };
    let never = Some(When::Identifier { name: "false".into() });
    send(app, tx, id, &Binding { when: never, ..saved.clone() }, Some(&saved));
}

fn reset(app: &mut App, tx: &mut Tx, id: &str) {
    let Some(row) = app.get::<Keybindings>().row(id).cloned() else { return };
    if let Some(default) = &row.default {
        send(app, tx, id, default, row.binding.as_ref());
    }
}

fn remove(app: &mut App, tx: &mut Tx, id: &str) {
    let saved = app.get::<Keybindings>().row(id).and_then(|row| row.binding.clone());
    if let Some(saved) = saved.filter(|_| app.get::<Keybindings>().saving.is_none()) {
        state(app).saving = Some(id.to_owned());
        keys::remove(app, tx, &saved);
    }
}

/// The file on the server that holds the shortcuts, and the editor to open it in.
fn file(app: &App) -> Option<(String, String)> {
    let config = server::config(app, &server::primary_environment(app)?)?;
    let path = config.get("keybindingsConfigPath")?.as_str()?;
    let editors: Vec<_> = config.get("availableEditors")?.as_array()?.iter().collect();
    let editors: Vec<_> = editors.into_iter().filter_map(|editor| editor.as_str()).collect();
    let favorite: Option<String> = ui_state::get(app, FAVORITE_EDITOR);
    let favorite = editors.iter().find(|editor| Some(**editor) == favorite.as_deref());
    let editor = favorite.or_else(|| editors.first())?;
    Some((path.to_owned(), (*editor).to_owned()))
}

fn open_file(app: &mut App, _: &mut Tx) {
    let (Some((path, editor)), Some(environment)) = (file(app), server::primary_environment(app))
    else {
        return;
    };
    let input = json!({"cwd": path, "editor": editor, "position": {}});
    app.call(&environment, "shell.openInEditor", input, |app, tx, done| {
        if let Err(why) = done {
            let title = t(app, "Unable to open keybindings file", &[]);
            failed(app, tx, title, why.to_string());
        }
    });
}

fn blocked(app: &App) -> Option<String> {
    let line = if scope::project(app).is_some() {
        "Environment-wide setting. Select All projects to change it."
    } else {
        match server::primary_environment(app) {
            None => "Connect an environment to change keybindings.",
            Some(environment) if !server::is_loaded(app, &environment) => "Loading\u{2026}",
            Some(_) => return None,
        }
    };
    Some(t(app, line, &[]))
}

fn tools(app: &App, blocked: bool) -> El {
    let keybindings = app.get::<Keybindings>();
    let search = search_input(&keybindings.query, t(app, "Search keybindings", &[]), FieldSize::Md)
        .on_edit(|app: &mut App| &mut state(app).query)
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            if event.key != Key::Escape {
                return false;
            }
            let query = &mut state(app).query;
            if query.text.is_empty() {
                tx.blur()
            } else {
                query.clear()
            }
            true
        });
    let search = if keybindings.query.text.is_empty() { search } else { search.clear_button() };
    let search = search.build(&app.kit).key("keybindings-search");
    let add = Button::new(t(app, "Add keybinding", &[]))
        .key("add-keybinding")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Md)
        .lead(Icon::Plus)
        .disabled(blocked || keybindings.adding.is_some())
        .on_press(start_adding)
        .build(app);
    let open = Button::icon(Icon::FileJson, t(app, "Open keybindings.json", &[]))
        .key("open-keybindings")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Md)
        .disabled(file(app).is_none())
        .on_press(open_file)
        .build(app);
    across()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0).shrink().min_w(0.0).child(search))
        .child(add)
        .child(open)
}

fn view(app: &App, _: &mut Cx<App>) -> El {
    let keybindings = app.get::<Keybindings>();
    let why = blocked(app);
    let locked = why.is_some();
    when_editor::build(app);

    let bar = tools(app, locked);
    let mut sections = vec![("keybindings", bar)];
    sections.extend(why.map(|why| ("note", muted(app, why))));
    if keybindings.adding.is_some() && !locked {
        sections.push((NEW, SettingsSection::new("").plain().row(row::adding(app)).build(app)));
    }
    let query = keybindings.query.text.as_str();
    let mut named = HashSet::new();
    let mut groups: [Vec<El>; labels::GROUPS.len()] = Default::default();
    for row in &*keybindings.rows {
        let label = keys::command_label(app, &row.command);
        let web = keys::web_command_label(app, &row.command);
        if rows::matches(row, query, &[&label, &web], |source| t(app, source, &[])) {
            let line = row::build(app, row, label);
            // Search goes to a command; one with several shortcuts is found at its first.
            let first = named.insert(&row.command);
            let line = if first && *row.id != *row.command {
                el().key(format!("keybinding-{}", row.command)).w_full().child(line)
            } else {
                line
            };
            groups[labels::group_of(&row.command)].push(line);
        }
    }
    let found = groups.iter().any(|rows| !rows.is_empty());
    for (title, rows) in labels::GROUPS.into_iter().zip(groups) {
        if !rows.is_empty() {
            let section = SettingsSection::new(t(app, title, &[])).rows(rows).build(app);
            sections.push((title, section.disabled(locked)));
        }
    }
    if !found && !keybindings.rows.is_empty() {
        let line = text(t(app, "No keybindings match your search.", &[]))
            .font(font::BODY)
            .color(app.colors.text_muted);
        sections.push(("none", across().w_full().py(48.0).justify_center().child(line)));
    }
    page("keybindings-page", sections, load)
}
