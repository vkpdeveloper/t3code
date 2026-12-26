//! The settings a driver takes, as rows. Shared by saved instances and the one being added.

use std::rc::Rc;

use rune::{El, Tx, col, el, row};
use serde_json::{Map, Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, CONTROL_WIDTH, FieldSize, Icon, Select, SettingsRow, font,
    settings_card, settings_line,
};

use crate::catalog::{ACP_REGISTRY, Driver, Field, FieldKind, field_value, is_visible, store};
use crate::fields::saved_field;
use crate::policy::Locks;
use crate::secret::{SecretInput, saved_secret};

pub type Config = Map<String, Value>;
/// Changes the configuration wherever it is kept.
pub type Change = Rc<dyn Fn(&mut App, &mut Tx, &dyn Fn(&mut Config))>;

pub struct Form<'a> {
    /// What the keys of the fields start with.
    pub key: String,
    pub env: &'a EnvironmentId,
    pub driver: &'static Driver,
    pub config: Option<&'a Config>,
    pub locks: &'a Locks,
    pub change: Change,
}

const WIDE: f32 = CONTROL_WIDTH;
const SECRET: f32 = 320.0;

impl Form<'_> {
    pub fn rows(&self, app: &App) -> Vec<El> {
        self.part(app, None)
    }

    pub fn part(&self, app: &App, sign_in: Option<bool>) -> Vec<El> {
        let fields = self.driver.fields;
        let shown = fields.iter().filter(|field| {
            let account = matches!(
                field.key,
                "authMethod" | "apiKey" | "gcpProject" | "gcpLocation" | "authMethodId"
            );
            if sign_in.is_some_and(|wanted| wanted != account) {
                return false;
            }
            is_visible(fields, field, self.config)
                || self.stored(field.key).is_some_and(is_set) && self.driver.id != ACP_REGISTRY
        });
        let mut rows: Vec<El> = shown.map(|field| self.row(app, field)).collect();
        if sign_in != Some(true)
            && self.driver.id == ACP_REGISTRY
            && field_value(fields, self.config, "source") == "local"
        {
            rows.push(self.arguments(app));
        }
        rows
    }

    fn stored(&self, key: &str) -> Option<&Value> {
        self.config?.get(key)
    }

    fn row(&self, app: &App, field: &'static Field) -> El {
        let key = format!("{}{}", self.key, field.key);
        let title = t!(app, field.title);
        let (control, width) = match field.kind {
            FieldKind::Text => (self.text(app, field, key.clone(), &title), WIDE),
            FieldKind::Secret => (self.secret(app, field, key.clone(), &title), SECRET),
            FieldKind::Choice(choices) => {
                let change = self.change.clone();
                let select = Select::new(key.clone(), title.clone())
                    .current(field_value(self.driver.fields, self.config, field.key))
                    .size(FieldSize::Sm)
                    .fill_width()
                    .on_change(move |app, picked, tx| {
                        let picked = picked.to_owned();
                        change(app, tx, &|config| store(field, config, picked.as_str().into()));
                    });
                let select = choices
                    .iter()
                    .fold(select, |select, (id, label)| select.option(*id, t!(app, label)));
                (select.build(app), WIDE)
            }
        };
        let row = SettingsRow::new(format!("{key}-row"), title)
            .control(el().w(width).max_w_full().child(control))
            .locked(self.locks.config(field.key));
        if field.description.is_empty() {
            return row.build(app);
        }
        row.description(t!(app, field.description)).build(app)
    }

    fn text(&self, app: &App, field: &'static Field, key: String, title: &str) -> El {
        let value = self.stored(field.key).and_then(Value::as_str).unwrap_or_default();
        let placeholder =
            if field.placeholder.is_empty() { String::new() } else { t!(app, field.placeholder) };
        let change = self.change.clone();
        saved_field(
            app,
            &key,
            title,
            value,
            |input| input.placeholder(placeholder),
            move |app, tx, typed| {
                let clears = typed.is_empty() && !field.keep_empty;
                if !clears && !(field.accepts)(typed) {
                    return Err(t!(app, "Enter a valid value. It was not saved."));
                }
                change(app, tx, &|config| store(field, config, typed.into()));
                Ok(())
            },
        )
    }

    fn secret(&self, app: &App, field: &'static Field, key: String, title: &str) -> El {
        let input = SecretInput {
            key,
            label: title.to_owned(),
            env: self.env,
            placeholder: t!(app, field.placeholder),
        };
        let change = self.change.clone();
        let stored = self.stored(field.key).unwrap_or(&Value::Null);
        saved_secret(app, input, stored, move |app, tx, value| {
            change(app, tx, &|config| store(field, config, value.clone()));
        })
    }

    /// One literal argument per row, in launch order.
    fn arguments(&self, app: &App) -> El {
        let saved = self.stored("commandArgs").and_then(Value::as_array);
        let arguments: Vec<String> = saved
            .into_iter()
            .flatten()
            .map(|argument| argument.as_str().unwrap_or_default().to_owned())
            .collect();
        let edit = |run: fn(&mut Vec<Value>, usize, &str)| {
            let change = self.change.clone();
            move |app: &mut App, tx: &mut Tx, index: usize, typed: &str| {
                change(app, tx, &|config| {
                    let saved = config.entry("commandArgs").or_insert_with(|| json!([]));
                    if let Some(arguments) = saved.as_array_mut() {
                        run(arguments, index, typed);
                    }
                });
            }
        };
        let lines = arguments.iter().enumerate().map(|(index, argument)| {
            let number = index + 1;
            let key = format!("{}argument-{index}", self.key);
            let label = t!(app, "Argument {number}", number = number);
            let write = edit(|arguments, index, typed| {
                if let Some(argument) = arguments.get_mut(index) {
                    *argument = typed.into();
                }
            });
            let field = saved_field(
                app,
                &key,
                label,
                argument,
                |input| input.text_style(font::MONO),
                move |app, tx, typed| {
                    write(app, tx, index, typed);
                    Ok(())
                },
            );
            let take = edit(|arguments, index, _| {
                if index < arguments.len() {
                    arguments.remove(index);
                }
            });
            let remove =
                Button::icon(Icon::X, t!(app, "Remove argument {number}", number = number))
                    .key(format!("{key}-remove"))
                    .size(ButtonSize::Sm)
                    .kind(ButtonKind::GhostMuted)
                    .on_press(move |app, tx| take(app, tx, index, ""));
            row()
                .w_full()
                .gap(6.0)
                .items_start()
                .child(field.grow(1.0).w(0.0))
                .child(remove.build(app))
        });
        let push = edit(|arguments, _, _| arguments.push("".into()));
        let add = Button::new(t!(app, "Add argument"))
            .key(format!("{}argument-add", self.key))
            .size(ButtonSize::Sm)
            .lead(Icon::Plus)
            .on_press(move |app, tx| push(app, tx, 0, ""));
        let lines: Vec<El> = lines.collect();
        let row = SettingsRow::new(format!("{}arguments", self.key), t!(app, "Arguments"))
            .description(t!(app, "One literal argument per row, in launch order."))
            .control(add.build(app))
            .locked(self.locks.config("commandArgs"));
        if lines.is_empty() {
            return row.build(app);
        }
        row.below(col().w_full().gap(6.0).children(lines)).build(app)
    }
}

fn is_set(value: &Value) -> bool {
    value.is_object() || value.as_str().is_some_and(|text| !text.is_empty())
}

/// Rows in a card of their own, for dialogs.
pub fn panel(app: &App, rows: impl IntoIterator<Item = El>) -> El {
    let mut panel = settings_card(app);
    for (index, row) in rows.into_iter().enumerate() {
        panel = panel.children((index > 0).then(|| settings_line(app))).child(row);
    }
    panel
}
