//! A field for a secret: typed in, or read from a secret provider.

use rune::{El, TextEdit, Tx, col, row};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{server, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, Select, font, input};

use super::logic::{ONE_PASSWORD, is_reference, reference};
use crate::common::{problem, t};

#[derive(Clone, Debug, Default, PartialEq)]
enum Check {
    #[default]
    None,
    Checking,
    Resolved,
    Failed(String),
}

/// What is typed into one secret setting. A saved value itself never reaches this app.
#[derive(Default)]
pub struct SecretField {
    value: TextEdit,
    /// Reads from this secret provider instead of holding a value.
    provider: Option<String>,
    reference: TextEdit,
    /// The server holds a value for it.
    stored: bool,
    saved: Option<(String, String)>,
    check: Check,
}

impl SecretField {
    pub fn new(saved: &Value) -> Self {
        let from = reference(saved).map(|(from, at)| (from.to_owned(), at.to_owned()));
        Self {
            stored: from.is_none() && saved.as_str().is_some_and(|text| !text.is_empty()),
            provider: from.as_ref().map(|(from, _)| from.clone()),
            reference: TextEdit::new(from.as_ref().map_or("", |(_, at)| at)),
            saved: from,
            ..Self::default()
        }
    }

    /// What to save, `None` while nothing changed.
    pub fn change(&self) -> Option<Value> {
        match &self.provider {
            Some(provider) => {
                let at = self.reference.text.trim();
                let same =
                    self.saved.as_ref().is_some_and(|(from, was)| from == provider && was == at);
                (!same).then(|| json!({"provider": provider, "reference": at}))
            }
            None if !self.value.text.trim().is_empty() => Some(json!(self.value.text.trim())),
            // Turning away from a provider without typing a value leaves nothing set.
            None => self.saved.is_some().then(|| json!("")),
        }
    }

    pub fn is_filled(&self) -> bool {
        match self.provider {
            Some(_) => is_reference(self.reference.text.trim()),
            None => !self.value.text.trim().is_empty(),
        }
    }

    fn is_wrong(&self) -> bool {
        let at = self.reference.text.trim();
        self.provider.is_some() && !at.is_empty() && !is_reference(at)
    }

    /// Whether what is typed can be saved.
    pub fn is_valid(&self) -> bool {
        self.provider.is_none() || is_reference(self.reference.text.trim())
    }

    pub fn typed(&self) -> Vec<String> {
        vec![self.value.text.trim().to_owned()]
    }
}

/// Where the draft that holds a field lives. `None` once it closed.
pub trait Access: Fn(&mut App) -> Option<&mut SecretField> + Clone + Send + 'static {}
impl<F: Fn(&mut App) -> Option<&mut SecretField> + Clone + Send + 'static> Access for F {}

fn sources(app: &App, environment: &str) -> Vec<(String, String)> {
    let config = server::config(app, environment);
    let reads = config.is_some_and(|config| {
        let on = |value: Option<&Value>| value.is_some_and(|value| value == true);
        let flag = config.get("featureFlags").and_then(|flags| flags.get("secretProviders"));
        on(flag) && on(config.get("secretReferences"))
    });
    let providers = &server::settings(app, environment).secret_providers;
    let known = providers.iter().filter(|(_, provider)| reads && provider["kind"] == ONE_PASSWORD);
    known.map(|(id, provider)| (id.clone(), crate::common::string(provider, "label"))).collect()
}

const TYPED: &str = "";

/// `key` tells the field apart from others on the page.
pub fn secret_field(
    app: &App,
    environment: &str,
    (key, label): (&str, &str),
    field: &SecretField,
    disabled: bool,
    access: impl Access,
    submit: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let sources = sources(app, environment);
    let source = (!sources.is_empty() || field.provider.is_some()).then(|| {
        let access = access.clone();
        let typed = t_in(app, "secret source: a value typed in directly", "Value", &[]);
        let name = t(app, "{label} source", &[("label", label)]);
        let mut select = Select::new(format!("{key}-source"), name)
            .size(FieldSize::Md)
            .width(140.0)
            .disabled(disabled)
            .option(TYPED, typed)
            .current(field.provider.as_deref().unwrap_or(TYPED));
        for (id, label) in &sources {
            select = select.option(id, label);
        }
        if let Some(gone) =
            field.provider.as_ref().filter(|id| !sources.iter().any(|(s, _)| s == *id))
        {
            select = select.option(gone, gone);
        }
        select
            .on_change(move |app, chosen, tx| {
                if let Some(field) = access(app) {
                    field.provider = (chosen != TYPED).then(|| chosen.to_owned());
                    field.value = TextEdit::default();
                    field.check = Check::None;
                    let saved = field.saved.as_ref().filter(|(from, _)| from == chosen);
                    field.reference = TextEdit::new(saved.map_or("", |(_, at)| at));
                    tx.animated();
                }
            })
            .build(app)
    });
    let edit = access.clone();
    let text = if field.provider.is_some() {
        let changed = access.clone();
        input(&field.reference, t(app, "{label} reference", &[("label", label)]), FieldSize::Md)
            .placeholder("op://vault/item/field")
            .text_style(font::MONO)
            .invalid(field.is_wrong())
            .on_edit_opt(move |app: &mut App| edit(app).map(|field| &mut field.reference))
            .on_change(move |app: &mut App, _: &mut Tx| {
                if let Some(field) = changed(app) {
                    field.check = Check::None;
                }
            })
    } else {
        let placeholder =
            if field.stored { "Stored secret, enter a new value to replace" } else { "Not set" };
        input(&field.value, label.to_owned(), FieldSize::Md)
            .secure()
            .placeholder(t(app, placeholder, &[]))
            .on_edit_opt(move |app: &mut App| edit(app).map(|field| &mut field.value))
    };
    let text = text.disabled(disabled).on_submit(submit).build(&app.kit).key(key.to_owned());
    let check = check_button(app, environment, (key, label), field, access);
    let wrong = field.is_wrong().then(|| {
        problem(app, t(app, "Use a 1Password reference like op://vault/item/field.", &[]))
    });
    let line = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .children(source)
        .child(row().grow(1.0).w(0.0).child(text))
        .children(check);
    col().w_full().gap(4.0).child(line).children(wrong)
}

/// Asks the server to read the secret, so a typo shows here and not when something needs it. The
/// answer says only whether it worked.
fn check_button(
    app: &App,
    environment: &str,
    (key, label): (&str, &str),
    field: &SecretField,
    access: impl Access,
) -> Option<El> {
    let provider = field.provider.clone()?;
    let at = field.reference.text.trim().to_owned();
    if !is_reference(&at) || !server::capability(app, environment, "secretSourceCheck") {
        return None;
    }
    let (mark, said) = match &field.check {
        Check::None => (Icon::RefreshCw, t(app, "Check that the secret resolves", &[])),
        Check::Checking => (Icon::Ellipsis, t(app, "Checking the secret", &[])),
        Check::Resolved => (Icon::Check, t(app, "Secret resolved", &[])),
        Check::Failed(why) => (Icon::TriangleAlert, why.clone()),
    };
    let environment = environment.to_owned();
    let button = Button::icon(mark, t(app, "Check {label}", &[("label", label)]))
        .key(format!("{key}-check"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip(said)
        .disabled(field.check == Check::Checking)
        .on_press(move |app, tx| {
            let Some(field) = access(app) else { return };
            field.check = Check::Checking;
            tx.animated();
            let input = json!({"source": {"provider": provider, "reference": at}});
            let (access, asked) = (access.clone(), at.clone());
            app.call(&environment, "server.checkSecretSource", input, move |app, tx, answer| {
                let lost = t(app, "Could not reach the server", &[]);
                let current = access(app).filter(|field| {
                    field.check == Check::Checking && field.reference.text.trim() == asked
                });
                let Some(field) = current else { return };
                field.check = match answer {
                    Ok(answer) if answer["_tag"] == "Resolved" => Check::Resolved,
                    Ok(answer) => Check::Failed(crate::common::string(&answer, "detail")),
                    Err(_) => Check::Failed(lost),
                };
                tx.animated();
            });
        })
        .build(app);
    Some(button)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_saves_only_what_changed() {
        let mut field = SecretField::new(&json!("redacted"));
        assert!(field.stored && field.change().is_none());
        field.value.text = " abc ".into();
        assert_eq!(field.change(), Some(json!("abc")));

        let saved = json!({"provider": "team", "reference": "op://v/i/f"});
        let mut field = SecretField::new(&saved);
        assert!(field.change().is_none());
        field.reference.text = "op://v/i/g".into();
        assert_eq!(field.change(), Some(json!({"provider": "team", "reference": "op://v/i/g"})));
        field.provider = None;
        assert_eq!(field.change(), Some(json!("")));
    }
}
