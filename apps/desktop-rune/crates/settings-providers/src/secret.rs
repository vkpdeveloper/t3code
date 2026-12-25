//! Fields for secrets. The server never sends a secret back, only a mark that one is stored, and a
//! field can point at a secret manager instead of holding the value.

use std::collections::HashMap;
use std::rc::Rc;

use rune::{El, TextEdit, Tx, row};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t};
use t3_ui::{Button, ButtonSize, FieldSize, Icon, Select, font, input};

use crate::fields::error_line;

/// A secret being typed.
#[derive(Clone, Default)]
pub struct SecretEdit {
    /// Empty for a value typed here, or the id of a secret provider.
    source: String,
    text: TextEdit,
    /// What was saved when this started.
    base: Value,
    check: Option<Check>,
}

#[derive(Clone, PartialEq)]
enum Check {
    Busy,
    Resolved,
    Failed(String),
}

#[derive(Debug, PartialEq)]
pub enum Typed {
    Unchanged,
    Value(Value),
    InvalidReference,
}

impl SecretEdit {
    pub fn of(stored: &Value) -> Self {
        let part = |key: &str| stored.get(key).and_then(Value::as_str).unwrap_or_default();
        let text = TextEdit::new(part("reference"));
        Self { source: part("provider").into(), text, base: stored.clone(), check: None }
    }

    /// A value typed but not saved.
    pub fn typing(text: &str) -> Self {
        Self { text: TextEdit::new(text), ..Self::default() }
    }

    pub fn typed(&self) -> Typed {
        let text = self.text.text.trim();
        if self.source.is_empty() {
            return if text.is_empty() { Typed::Unchanged } else { Typed::Value(text.into()) };
        }
        if text.is_empty() {
            return Typed::Unchanged;
        }
        if !is_reference(text) {
            return Typed::InvalidReference;
        }
        let value = json!({ "provider": self.source, "reference": text });
        if value == self.base { Typed::Unchanged } else { Typed::Value(value) }
    }

    /// What to save: the typed secret, or what is stored already.
    pub fn value(&self) -> Value {
        match self.typed() {
            Typed::Value(value) => value,
            _ => self.base.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        !is_stored(&self.value())
    }
}

pub fn is_stored(value: &Value) -> bool {
    value.is_object() || value.as_str().is_some_and(|text| !text.is_empty())
}

/// `op://vault/item/field`, with an optional section and attribute.
fn is_reference(text: &str) -> bool {
    let (path, query) = text.split_once('?').map_or((text, None), |(path, q)| (path, Some(q)));
    let Some(path) = path.strip_prefix("op://") else { return false };
    let parts: Vec<&str> = path.split('/').collect();
    let named = |part: &&str| {
        let allowed = |c: char| c.is_ascii_alphanumeric() || " ._-".contains(c);
        !part.is_empty() && part.trim() == *part && part.chars().all(allowed)
    };
    let query = query.is_none_or(|query| {
        query.split_once('=').is_some_and(|(key, value)| {
            let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
            let key_ok = key.chars().all(|c| c.is_ascii_lowercase() || c == '-');
            !key.is_empty() && !value.is_empty() && key_ok && value.chars().all(word)
        })
    });
    text.len() <= 1024 && (3..=4).contains(&parts.len()) && parts.iter().all(named) && query
}

/// Secret managers a field on this environment can point at, as id and name.
pub fn sources(app: &App, env: &str) -> Vec<(String, String)> {
    let Some(config) = server::config(app, env) else { return Vec::new() };
    let on = |value: Option<&Value>| value == Some(&Value::Bool(true));
    let flag = config.get("featureFlags").and_then(|flags| flags.get("secretProviders"));
    if !on(flag) || !on(config.get("secretReferences")) {
        return Vec::new();
    }
    let known = |provider: &Value| {
        let account = provider.get("config").and_then(|config| config.get("account"));
        let account = account.and_then(Value::as_str).unwrap_or_default();
        provider.get("kind").and_then(Value::as_str) == Some("one_password")
            && account.starts_with(|c: char| c.is_ascii_alphanumeric())
            && account.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    let providers = &server::settings(app, env).secret_providers;
    let providers = providers.iter().filter(|(_, provider)| known(provider));
    providers
        .map(|(id, provider)| {
            let label = provider.get("label").and_then(Value::as_str).unwrap_or(id);
            (id.clone(), label.to_owned())
        })
        .collect()
}

pub struct SecretInput<'a> {
    pub key: String,
    pub label: String,
    pub env: &'a EnvironmentId,
    pub placeholder: String,
}

pub type Done = Rc<dyn Fn(&mut App, &mut Tx)>;

impl SecretInput<'_> {
    /// `done` runs when focus leaves the field or Return is pressed.
    pub fn build(
        self,
        app: &App,
        edit: &SecretEdit,
        lens: impl Fn(&mut App) -> &mut SecretEdit + Clone + 'static,
        done: Option<Done>,
    ) -> El {
        let mut choices = sources(app, self.env);
        if !edit.source.is_empty() && choices.iter().all(|(id, _)| *id != edit.source) {
            choices.push((edit.source.clone(), edit.source.clone()));
        }
        let refers = !edit.source.is_empty();
        let stored = is_stored(&edit.base) && !refers;
        let placeholder = match (refers, stored) {
            (true, _) => "op://vault/item/field".into(),
            (_, true) => t!(app, "Stored secret, enter a new value to replace"),
            _ => self.placeholder,
        };
        let invalid = edit.typed() == Typed::InvalidReference && !edit.text.focused;
        let to_text = lens.clone();
        let mut field = input(&edit.text, self.label.clone(), FieldSize::Md)
            .placeholder(placeholder)
            .invalid(invalid)
            .on_edit(move |app: &mut App| {
                let edit = to_text(app);
                edit.check = None;
                &mut edit.text
            });
        field = if refers { field.text_style(font::MONO) } else { field.secure() };
        if let Some(done) = done {
            let on_return = done.clone();
            field = field
                .on_submit(move |app: &mut App, tx: &mut Tx| on_return(app, tx))
                .on_blur(move |app: &mut App, tx: &mut Tx| done(app, tx));
        }
        let field = field.build(&app.kit).key(self.key.clone()).grow(1.0).w(0.0);
        let mut line = row().w_full().gap(6.0).items_center();
        if !choices.is_empty() {
            let choose = lens.clone();
            let select = Select::new(
                format!("{}-source", self.key),
                t!(app, "{label} source", label = &self.label),
            )
            .option("stored", t!(app, "Value"))
            .current(if refers { edit.source.as_str() } else { "stored" })
            .width(112.0)
            .on_change(move |app, id, _| {
                let edit = choose(app);
                let base = edit.base.clone();
                let source = if id == "stored" { "" } else { id };
                let back = SecretEdit::of(&base);
                *edit = if back.source == source {
                    back
                } else {
                    SecretEdit { source: source.into(), base, ..SecretEdit::default() }
                };
            });
            let select =
                choices.into_iter().fold(select, |select, (id, name)| select.option(id, name));
            line = line.child(select.build(app));
        }
        line = line.child(field);
        let can_check = server::capability(app, self.env, "secretSourceCheck");
        if refers && can_check && is_reference(edit.text.text.trim()) {
            line = line.child(check_button(app, &self.key, self.env, edit, lens));
        }
        let failed = match &edit.check {
            Some(Check::Failed(why)) => Some(why.clone()),
            _ if invalid => Some(t!(app, "Use a 1Password reference like op://vault/item/field.")),
            _ => None,
        };
        rune::col().w_full().gap(4.0).child(line).children(failed.map(|why| error_line(app, why)))
    }
}

fn check_button(
    app: &App,
    key: &str,
    env: &EnvironmentId,
    edit: &SecretEdit,
    lens: impl Fn(&mut App) -> &mut SecretEdit + Clone + 'static,
) -> El {
    let (icon, label) = match edit.check {
        None => (Icon::RefreshCw, "Check that the secret resolves"),
        Some(Check::Busy) => (Icon::LoaderCircle, "Checking the secret"),
        Some(Check::Resolved) => (Icon::Check, "Secret resolved"),
        Some(Check::Failed(_)) => (Icon::TriangleAlert, "Check that the secret resolves"),
    };
    let env = env.clone();
    let id = key.to_owned();
    Button::icon(icon, t!(app, label))
        .key(format!("{key}-check"))
        .size(ButtonSize::Sm)
        .tooltip(t!(app, label))
        .disabled(edit.check == Some(Check::Busy))
        .on_press(move |app, _| {
            let edit = lens(app);
            edit.check = Some(Check::Busy);
            let source = json!({ "provider": edit.source, "reference": edit.text.text.trim() });
            app.get_mut::<Checks>().0.insert(id.clone(), Rc::new(lens.clone()));
            let id = id.clone();
            app.call(
                &env,
                "server.checkSecretSource",
                json!({ "source": source }),
                move |app, _, reply| {
                    let Some(lens) = app.get_mut::<Checks>().0.remove(&id) else { return };
                    let result = match reply {
                        Ok(value) if value["_tag"] == "Resolved" => Check::Resolved,
                        Ok(value) => Check::Failed(
                            value["detail"].as_str().unwrap_or("Could not reach the server").into(),
                        ),
                        Err(_) => Check::Failed(t!(app, "Could not reach the server")),
                    };
                    lens(app).check = Some(result);
                },
            );
        })
        .build(app)
}

/// Where each running check puts its answer. Replies cross threads, so they carry only the key.
#[derive(Default)]
pub struct Checks(HashMap<String, Lens>);

/// Tells the compiler that the edit lives as long as the app it came from.
fn as_lens<F: Fn(&mut App) -> &mut SecretEdit>(lens: F) -> F {
    lens
}

type Lens = Rc<dyn Fn(&mut App) -> &mut SecretEdit>;

/// Secrets typed into saved settings, by field key.
#[derive(Default)]
pub struct Secrets(HashMap<String, SecretEdit>);

/// A secret that is part of saved settings. `save` gets the new value; an empty string clears it.
pub fn saved_secret(
    app: &App,
    input: SecretInput,
    stored: &Value,
    save: impl Fn(&mut App, &mut Tx, Value) + 'static,
) -> El {
    let fresh = SecretEdit::of(stored);
    let key = input.key.clone();
    let edit = app.get::<Secrets>().0.get(&key).filter(|edit| edit.base == *stored);
    let (id, base) = (key.clone(), stored.clone());
    let lens = as_lens(move |app| {
        let edits = &mut app.get_mut::<Secrets>().0;
        let edit = edits.entry(id.clone()).or_insert_with(|| SecretEdit::of(&base));
        if edit.base != base {
            *edit = SecretEdit::of(&base);
        }
        edit
    });
    let save = Rc::new(save);
    let (id, commit) = (key.clone(), save.clone());
    let done: Done = Rc::new(move |app, tx| {
        let Some(edit) = app.get::<Secrets>().0.get(&id) else { return };
        if let Typed::Value(value) = edit.typed() {
            app.get_mut::<Secrets>().0.remove(&id);
            commit(app, tx, value);
        }
    });
    let label = t!(app, "Clear {field}", field = &input.label);
    let clear = is_stored(stored).then(|| {
        let id = key.clone();
        Button::icon(Icon::X, label)
            .key(format!("{key}-clear"))
            .size(ButtonSize::Sm)
            .on_press(move |app, tx| {
                app.get_mut::<Secrets>().0.remove(&id);
                save(app, tx, "".into());
            })
            .build(app)
    });
    let field = input.build(app, edit.unwrap_or(&fresh), lens, Some(done));
    row().w_full().gap(4.0).items_start().child(field.grow(1.0).w(0.0)).children(clear)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_need_a_vault_an_item_and_a_field() {
        assert!(is_reference("op://Team vault/Key/password"));
        assert!(is_reference("op://v/i/section/field?attribute=otp"));
        for wrong in ["op://vault/item", "op://vault//field", "vault/item/field", "op://a/b/c?x"] {
            assert!(!is_reference(wrong), "{wrong}");
        }
    }

    #[test]
    fn a_stored_secret_is_kept_until_something_is_typed() {
        let mut edit = SecretEdit::of(&"redacted".into());
        assert_eq!(edit.typed(), Typed::Unchanged);
        assert_eq!(edit.value(), Value::from("redacted"));
        edit.text = TextEdit::new(" new ");
        assert_eq!(edit.value(), Value::from("new"));

        let saved = json!({ "provider": "op", "reference": "op://a/b/c" });
        let mut edit = SecretEdit::of(&saved);
        assert_eq!(edit.typed(), Typed::Unchanged);
        edit.text = TextEdit::new("op://a/b");
        assert_eq!(edit.typed(), Typed::InvalidReference);
        assert_eq!(edit.value(), saved);
    }
}
