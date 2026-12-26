//! The environment variables of an instance. The server never returns a sensitive value, so a saved
//! one is sent back as "still redacted" until a new value replaces it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, FieldSize, Icon, SettingsRow, font, input, motion};

use crate::catalog::find;
use crate::instances::{self, Row, Target};
use crate::secret::{Done, SecretEdit, SecretInput, Typed};

#[derive(Default)]
pub struct Variables {
    by_instance: HashMap<Target, Table>,
    next_id: u64,
}

#[derive(Clone, Default)]
pub struct Table {
    /// What the server had when these rows were last matched to it.
    saved: Vec<Value>,
    rows: Vec<Variable>,
}

#[derive(Clone)]
struct Variable {
    id: u64,
    name: TextEdit,
    value: SecretEdit,
    plain: TextEdit,
    sensitive: bool,
    /// Saved, and its value stays on the server.
    redacted: bool,
}

impl Variable {
    fn read(id: u64, saved: &Value) -> Self {
        let name = saved["name"].as_str().unwrap_or_default();
        let sensitive = saved["sensitive"].as_bool().unwrap_or(true);
        let redacted = saved["valueRedacted"] == Value::Bool(true);
        let value = &saved["value"];
        let plain = value.as_str().filter(|_| !sensitive).unwrap_or_default();
        Self {
            id,
            name: TextEdit::new(name),
            value: if value.is_object() { SecretEdit::of(value) } else { SecretEdit::default() },
            plain: TextEdit::new(plain),
            sensitive,
            redacted,
        }
    }

    fn wire(&self) -> Option<Value> {
        let name = self.name.text.trim();
        if name.is_empty() {
            return None;
        }
        let typed = if self.sensitive { self.value.typed() } else { Typed::Unchanged };
        if self.redacted && self.sensitive && typed == Typed::Unchanged {
            return Some(json!({
                "name": name, "value": "", "sensitive": self.sensitive, "valueRedacted": true
            }));
        }
        let value =
            if self.sensitive { self.value.value() } else { self.plain.text.as_str().into() };
        let value = if value.is_null() { "".into() } else { value };
        Some(json!({ "name": name, "value": value, "sensitive": self.sensitive }))
    }

    fn is_editing(&self) -> bool {
        self.name.focused || self.plain.focused
    }
}

pub fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Table {
    /// Takes over what the server has, keeping rows that are not saved yet where they are.
    fn follow(&mut self, saved: Vec<Value>, next_id: &mut u64) {
        if self.saved == saved {
            return;
        }
        let known: HashSet<String> = names(&self.saved).collect();
        let current: HashSet<String> = names(&saved).collect();
        self.rows.retain(|row| {
            let name = row.name.text.trim();
            row.is_editing() || current.contains(name) || !known.contains(name)
        });
        for value in &saved {
            let name = value["name"].as_str().unwrap_or_default();
            match self.rows.iter_mut().find(|row| row.name.text.trim() == name) {
                Some(row) if row.is_editing() => {}
                Some(row) => *row = Variable::read(row.id, value),
                None => {
                    *next_id += 1;
                    self.rows.push(Variable::read(*next_id, value));
                }
            }
        }
        self.saved = saved;
    }

    /// Nothing is saved while a row has a problem, so a half-typed name never reaches the server.
    fn is_valid(&self) -> bool {
        let mut seen = HashSet::new();
        self.rows.iter().all(|row| {
            let name = row.name.text.trim();
            let blank = !row.redacted && row.plain.text.is_empty() && row.value.is_empty();
            if name.is_empty() {
                return blank;
            }
            is_name(name) && seen.insert(name) && row.value.typed() != Typed::InvalidReference
        })
    }

    fn wire(&self) -> Vec<Value> {
        self.rows.iter().filter_map(Variable::wire).collect()
    }
}

fn names(saved: &[Value]) -> impl Iterator<Item = String> + '_ {
    saved.iter().filter_map(|value| value["name"].as_str()).map(str::to_owned)
}

fn saved(row: &Row) -> Vec<Value> {
    row.instance.rest.get("environment").and_then(Value::as_array).cloned().unwrap_or_default()
}

/// Variables that have a row of their own elsewhere on the page.
fn is_named_field(driver: &str, variable: &Value) -> bool {
    find(driver).is_some_and(|d| d.environment.iter().any(|field| variable["name"] == field.name))
}

/// Brings the rows of the shown instance in line with its settings.
pub fn sync(app: &mut App, target: &Target) {
    let Some(row) = instances::row(app, target) else { return };
    let mut saved = saved(&row);
    saved.retain(|variable| !is_named_field(row.driver(), variable));
    let state = app.get_mut::<Variables>();
    let table = state.by_instance.entry(target.clone()).or_default();
    table.follow(saved, &mut state.next_id);
}

/// The saved value of a variable, for a field that owns it.
pub fn stored(row: &Row, name: &str) -> Value {
    let variable = saved(row).into_iter().find(|variable| variable["name"] == name);
    match variable {
        Some(variable) if variable["valueRedacted"] == Value::Bool(true) => "redacted".into(),
        Some(mut variable) => variable["value"].take(),
        None => Value::Null,
    }
}

/// Sets one variable, or removes it when the value is empty.
pub fn set(app: &mut App, tx: &mut Tx, target: &Target, name: &str, value: Value) {
    let Some(row) = instances::row(app, target) else { return };
    let mut variables = saved(&row);
    variables.retain(|variable| variable["name"] != name);
    if value.as_str() != Some("") {
        variables.push(json!({ "name": name, "value": value, "sensitive": true }));
    }
    write(app, tx, target, variables);
}

fn write(app: &mut App, tx: &mut Tx, target: &Target, variables: Vec<Value>) {
    instances::edit(app, tx, target, |instance| {
        if variables.is_empty() {
            instance.rest.remove("environment");
        } else {
            instance.rest.insert("environment".into(), variables.into());
        }
    });
}

/// The rows of an instance that is not saved yet; rows with a problem are left out.
pub fn unsaved(app: &App, target: &Target) -> Vec<Value> {
    let table = app.get::<Variables>().by_instance.get(target);
    let rows = table.map(Table::wire).unwrap_or_default();
    rows.into_iter().filter(|row| row["name"].as_str().is_some_and(is_name)).collect()
}

pub fn clear(app: &mut App, target: &Target) {
    app.get_mut::<Variables>().by_instance.remove(target);
}

fn table<'a>(app: &'a mut App, target: &Target) -> &'a mut Table {
    app.get_mut::<Variables>().by_instance.entry(target.clone()).or_default()
}

fn variable<'a>(app: &'a mut App, target: &Target, id: u64) -> &'a mut Variable {
    let state = app.get_mut::<Variables>();
    let rows = &mut state.by_instance.entry(target.clone()).or_default().rows;
    // A field can still be told about lost focus after its row is gone.
    let index = rows.iter().position(|row| row.id == id).unwrap_or_else(|| {
        rows.push(Variable::read(id, &Value::Null));
        rows.len() - 1
    });
    &mut rows[index]
}

fn save(app: &mut App, tx: &mut Tx, target: &Target) {
    let Some(row) = instances::row(app, target) else { return };
    let rows = table(app, target);
    if !rows.is_valid() || rows.wire() == rows.saved {
        return;
    }
    let mut variables = rows.wire();
    rows.saved = variables.clone();
    let has = |name: &Value| variables.iter().any(|variable| variable["name"] == *name);
    let mut fields = saved(&row);
    fields.retain(|field| is_named_field(row.driver(), field) && !has(&field["name"]));
    variables.splice(0..0, fields);
    write(app, tx, target, variables);
}

pub fn view(app: &App, target: &Target) -> El {
    let c = &app.colors;
    let empty = Table::default();
    let table_now = app.get::<Variables>().by_instance.get(target).unwrap_or(&empty);
    let lines: Vec<El> =
        table_now.rows.iter().map(|row| line(app, target, table_now, row)).collect();
    let mut notes = Vec::new();
    if !table_now.is_valid() {
        notes.push(crate::fields::error_line(
            app,
            t!(app, "Changes to the other variables are saved once the marked one is fixed."),
        ));
    }
    if table_now.rows.iter().any(|row| row.redacted) {
        let note =
            t!(app, "To rename a saved secret or make it plain text, enter its value again.");
        notes.push(text(note).font(font::SMALL).color(c.text_muted).wrap());
    }
    let to = target.clone();
    let add = Button::new(t!(app, "Add variable"))
        .key(target.key("add-variable"))
        .size(ButtonSize::Sm)
        .lead(Icon::Plus)
        .on_press(move |app, tx| {
            let state = app.get_mut::<Variables>();
            state.next_id += 1;
            let id = state.next_id;
            table(app, &to).rows.push(Variable::read(id, &Value::Null));
            tx.focus(name_key(&to, id), true);
        });
    let row = SettingsRow::new(target.key("variables"), t!(app, "Environment variables"))
        .description(t!(
            app,
            "Set each time this provider starts, for example an API key or a base URL."
        ))
        .control(add.build(app));
    if lines.is_empty() {
        return row.build(app);
    }
    row.below(col().w_full().pt(4.0).gap(6.0).children(lines).children(notes)).build(app)
}

fn name_key(target: &Target, id: u64) -> String {
    target.key(&format!("variable-{id}-name"))
}

fn line(app: &App, target: &Target, table_now: &Table, variable_now: &Variable) -> El {
    let id = variable_now.id;
    let name = variable_now.name.text.trim();
    let twice = table_now.rows.iter().filter(|row| row.name.text.trim() == name).count() > 1;
    let problem = if name.is_empty() {
        (variable_now.redacted
            || !variable_now.plain.text.is_empty()
            || !variable_now.value.is_empty())
        .then_some("Not saved yet. Enter a name.")
    } else if !is_name(name) {
        Some("Use letters, digits and underscores. Start with a letter or underscore.")
    } else if twice {
        Some("Another variable has this name.")
    } else {
        None
    };
    let done: Done = {
        let target = target.clone();
        Rc::new(move |app, tx| save(app, tx, &target))
    };
    let (on_return, on_leave, to) = (done.clone(), done.clone(), target.clone());
    let stored = variable_now.redacted && variable_now.value.typed() == Typed::Unchanged;
    let name_field = input(&variable_now.name, t!(app, "Variable name"), FieldSize::Sm)
        .placeholder("VARIABLE_NAME")
        .text_style(font::MONO)
        .invalid(problem.is_some() && !variable_now.name.focused)
        .disabled(stored)
        .on_edit(move |app: &mut App| &mut variable(app, &to, id).name)
        .on_submit(move |app: &mut App, tx: &mut Tx| on_return(app, tx))
        .on_blur(move |app: &mut App, tx: &mut Tx| on_leave(app, tx))
        .build(&app.kit)
        .key(name_key(target, id));

    let value_key = target.key(&format!("variable-{id}-value"));
    let to = target.clone();
    let value_field = if variable_now.sensitive {
        let placeholder = if variable_now.redacted {
            t!(app, "Stored secret, enter a new value to replace")
        } else {
            t!(app, "value")
        };
        let label = t!(app, "Variable value");
        SecretInput { key: value_key, label, env: &target.env, placeholder }.build(
            app,
            &variable_now.value,
            move |app: &mut App| &mut variable(app, &to, id).value,
            Some(done.clone()),
        )
    } else {
        let (on_return, on_leave) = (done.clone(), done.clone());
        input(&variable_now.plain, t!(app, "Variable value"), FieldSize::Sm)
            .placeholder(t!(app, "value"))
            .on_edit(move |app: &mut App| &mut variable(app, &to, id).plain)
            .on_submit(move |app: &mut App, tx: &mut Tx| on_return(app, tx))
            .on_blur(move |app: &mut App, tx: &mut Tx| on_leave(app, tx))
            .build(&app.kit)
            .key(value_key)
    };

    let (mark, tip) = if variable_now.sensitive {
        (Icon::Lock, t!(app, "Secret. Click to make it plain text that stays visible."))
    } else {
        (
            Icon::LockOpen,
            t!(app, "Plain text. Click to make it a secret that is hidden once saved."),
        )
    };
    let (to, after) = (target.clone(), done.clone());
    let lock = Button::icon(mark, tip.clone())
        .key(target.key(&format!("variable-{id}-lock")))
        .size(ButtonSize::Sm)
        .tooltip(tip)
        // The app does not have the value, so it cannot turn it into plain text.
        .disabled(stored || variable_now.value.value().is_object())
        .on_press(move |app, tx| {
            let row = variable(app, &to, id);
            row.sensitive = !row.sensitive;
            if row.sensitive {
                row.value = SecretEdit::typing(&row.plain.text);
            } else if let Typed::Value(Value::String(value)) = row.value.typed() {
                row.plain = TextEdit::new(value);
                row.redacted = false;
            }
            after(app, tx);
        });
    let to = target.clone();
    let remove = Button::icon(Icon::X, t!(app, "Remove variable"))
        .key(target.key(&format!("variable-{id}-remove")))
        .size(ButtonSize::Sm)
        .on_press(move |app, tx| {
            table(app, &to).rows.retain(|row| row.id != id);
            save(app, tx, &to);
        });
    let key = target.key(&format!("variable-{id}"));
    let narrow = rune::memo::layout_size(&key).is_some_and(|size| size[0] < 400.0);
    let controls = row().w_full().gap(6.0).items_start();
    let fields = if narrow {
        let controls = controls
            .child(col().grow(1.0).w(0.0).child(name_field))
            .child(lock.build(app))
            .child(remove.build(app));
        col().w_full().gap(4.0).child(controls).child(value_field)
    } else {
        controls
            .child(col().grow(2.0).w(0.0).child(name_field))
            .child(col().grow(3.0).w(0.0).child(value_field))
            .child(lock.build(app))
            .child(remove.build(app))
    };
    let error = problem.map(|why| crate::fields::error_line(app, t!(app, why)));
    motion::list_item(col().key(key).w_full().gap(4.0).child(fields).children(error), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(name: &str) -> Value {
        json!({ "name": name, "value": "", "sensitive": true, "valueRedacted": true })
    }

    #[test]
    fn saved_secrets_go_back_unread() {
        let mut table = Table::default();
        table.follow(
            vec![secret("KEY"), json!({"name":"URL","value":"x","sensitive":false})],
            &mut 0,
        );
        assert!(table.is_valid());
        assert_eq!(table.wire(), table.saved);
    }

    #[test]
    fn unsaved_rows_stay_when_the_server_answers() {
        let mut id = 0;
        let mut table = Table::default();
        table.follow(vec![secret("KEY"), secret("OLD")], &mut id);
        table.rows.push(Variable::read(99, &json!({ "name": "NEW" })));
        table.follow(vec![secret("KEY")], &mut id);
        let names: Vec<&str> = table.rows.iter().map(|row| row.name.text.as_str()).collect();
        assert_eq!(names, ["KEY", "NEW"]);
    }

    #[test]
    fn a_bad_or_repeated_name_holds_everything_back() {
        let row = |id, name: &str| {
            Variable::read(id, &json!({ "name": name, "value": "v", "sensitive": false }))
        };
        let table = |rows| Table { saved: Vec::new(), rows };
        assert!(table(vec![row(1, "A_1"), row(2, "")]).wire().len() == 1);
        assert!(!table(vec![row(1, "1A")]).is_valid());
        assert!(!table(vec![row(1, "A"), row(2, "A")]).is_valid());
        assert!(!table(vec![row(1, "")]).is_valid(), "a value without a name");
    }
}
