//! A field for a secret: typed in, or read from a secret provider. Follows the one in
//! `t3-settings-tools`, which keeps its own private.

use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, row};
use serde_json::{Value, json};
use t3_core::App;
use t3_prefs::{server, t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, Select, font, input};

const TYPED: &str = "";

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
pub struct Secret {
    value: TextEdit,
    /// Reads from this secret provider instead of holding a value.
    provider: Option<String>,
    reference: TextEdit,
    /// What the server sent: a stand-in for a saved value, or a reference.
    saved: Value,
    cleared: bool,
    check: Check,
}

fn reference(value: &Value) -> Option<(&str, &str)> {
    Some((value["provider"].as_str()?, value["reference"].as_str()?))
}

impl Secret {
    pub fn new(saved: &Value) -> Self {
        let from = reference(saved);
        Self {
            provider: from.map(|(provider, _)| provider.to_owned()),
            reference: TextEdit::new(from.map_or("", |(_, at)| at)),
            saved: saved.clone(),
            ..Self::default()
        }
    }

    fn is_stored(&self) -> bool {
        !self.cleared && self.saved.as_str().is_some_and(|text| !text.is_empty())
    }

    /// What to save: something new, the saved stand-in, which keeps what is stored, or nothing.
    pub fn value(&self) -> Value {
        let typed = self.value.text.trim();
        match &self.provider {
            Some(provider) => {
                json!({"provider": provider, "reference": self.reference.text.trim()})
            }
            None if !typed.is_empty() => json!(typed),
            None if self.is_stored() => self.saved.clone(),
            None => json!(""),
        }
    }

    /// Whether it still is what the server holds.
    pub fn is_saved(&self) -> bool {
        self.value() == self.saved && self.saved != ""
    }

    /// A reference or a typed value that replaces what is saved.
    pub fn entered(&self) -> Option<Value> {
        let typed = self.provider.is_some() || !self.value.text.trim().is_empty();
        (typed && self.is_valid() && !self.is_saved()).then(|| self.value())
    }

    /// Whether it is as it was opened, empty or not.
    pub fn untouched(&self) -> bool {
        self.is_saved() || self.is_empty()
    }

    fn is_empty(&self) -> bool {
        self.value() == ""
    }

    /// Whether what is typed can be saved.
    pub fn is_valid(&self) -> bool {
        self.provider.is_none() || is_reference(self.reference.text.trim())
    }

    fn is_wrong(&self) -> bool {
        !self.is_valid() && !self.reference.text.trim().is_empty()
    }
}

/// Whether a text names a 1Password field: `op://vault/item/field`, with an optional section.
fn is_reference(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("op://").filter(|_| text.len() <= 1024) else {
        return false;
    };
    let path = rest.split('?').next().unwrap_or(rest);
    let name = |part: &str| {
        let letter = |letter: char| letter.is_ascii_alphanumeric() || " ._-".contains(letter);
        !part.is_empty() && part.trim() == part && part.chars().all(letter)
    };
    let parts: Vec<_> = path.split('/').collect();
    matches!(parts.len(), 3 | 4) && parts.into_iter().all(name)
}

/// The providers this server can read secrets from.
fn sources(app: &App, environment: &str) -> Vec<(String, String)> {
    let config = server::config(app, environment);
    let reads = config.is_some_and(|config| {
        let flag = config.get("featureFlags").and_then(|flags| flags.get("secretProviders"));
        flag == Some(&json!(true)) && config.get("secretReferences") == Some(&json!(true))
    });
    let providers = &server::settings(app, environment).secret_providers;
    let known = providers
        .iter()
        .filter(|(_, provider)| reads && provider["kind"] == "one_password")
        .map(|(id, provider)| (id.clone(), provider["label"].as_str().unwrap_or(id).to_owned()));
    known.collect()
}

/// Finds the secret in the draft that holds it. `None` once that closed.
pub trait Access: Fn(&mut App) -> Option<&mut Secret> + Clone + Send + 'static {}
impl<F: Fn(&mut App) -> Option<&mut Secret> + Clone + Send + 'static> Access for F {}

pub struct SecretField<'a> {
    pub environment: &'a str,
    /// Tells the field apart from others on the page.
    pub key: &'a str,
    pub label: String,
    /// Names the button that empties it, where the field itself can.
    pub clear: Option<String>,
    pub placeholder: String,
    pub secret: &'a Secret,
    pub disabled: bool,
    /// Runs after each edit.
    pub changed: Rc<dyn Fn(&mut App, &mut Tx)>,
    /// Runs on Return.
    pub submit: Option<fn(&mut App, &mut Tx)>,
}

impl SecretField<'_> {
    pub fn build(self, app: &App, access: impl Access) -> El {
        let (key, secret) = (self.key, self.secret);
        let source = self.source(app, access.clone());
        let named = [("label", self.label.clone().into())];
        let (edit, changed) = (access.clone(), self.changed.clone());
        let text = if secret.provider.is_some() {
            let touched = access.clone();
            input(&secret.reference, t(app, "{label} reference", &named), FieldSize::Sm)
                .placeholder("op://vault/item/field")
                .text_style(font::MONO)
                .invalid(secret.is_wrong())
                .on_edit_opt(move |app: &mut App| edit(app).map(|secret| &mut secret.reference))
                .on_change(move |app: &mut App, tx: &mut Tx| {
                    if let Some(secret) = touched(app) {
                        secret.check = Check::None;
                    }
                    changed(app, tx);
                })
        } else {
            let placeholder = if secret.is_stored() {
                t(app, "Stored secret, enter a new value to replace", &[])
            } else {
                self.placeholder.clone()
            };
            input(&secret.value, self.label.clone(), FieldSize::Sm)
                .secure()
                .placeholder(placeholder)
                .on_edit_opt(move |app: &mut App| edit(app).map(|secret| &mut secret.value))
                .on_change(move |app: &mut App, tx: &mut Tx| changed(app, tx))
        };
        let text = match self.submit {
            Some(submit) => text.on_submit(submit),
            None => text,
        };
        let text = text.disabled(self.disabled).build(&app.kit).key(key.to_owned());
        let check = self.clear.as_ref().and_then(|_| self.check_button(app, access.clone()));
        let clear = self.clear.as_ref().filter(|_| !secret.is_empty()).map(|clear| {
            let changed = self.changed.clone();
            Button::icon(Icon::X, clear.clone())
                .key(format!("{key}-clear"))
                .kind(ButtonKind::GhostDanger)
                .size(ButtonSize::Sm)
                .disabled(self.disabled)
                .on_press(move |app, tx| {
                    if let Some(secret) = access(app) {
                        let saved = std::mem::take(&mut secret.saved);
                        *secret = Secret { saved, cleared: true, ..Secret::default() };
                    }
                    changed(app, tx);
                })
                .build(app)
        });
        let wrong = secret.is_wrong().then(|| {
            let words = t(app, "Use a 1Password reference like op://vault/item/field.", &[]);
            rune::text(words).font(font::SMALL).color(app.colors.error).wrap()
        });
        let line = row()
            .w_full()
            .gap(8.0)
            .items_center()
            .children(source)
            .child(row().grow(1.0).w(0.0).child(text))
            .children(check)
            .children(clear);
        col().w_full().gap(4.0).child(line).children(wrong)
    }

    fn source(&self, app: &App, access: impl Access) -> Option<El> {
        let secret = self.secret;
        let sources = sources(app, self.environment);
        if sources.is_empty() && secret.provider.is_none() {
            return None;
        }
        let typed = t_in(app, "secret source: a value typed in directly", "Value", &[]);
        let name = t(app, "{label} source", &[("label", self.label.clone().into())]);
        let mut select = Select::new(format!("{}-source", self.key), name)
            .size(FieldSize::Sm)
            .width(120.0)
            .disabled(self.disabled)
            .option(TYPED, typed)
            .current(secret.provider.as_deref().unwrap_or(TYPED));
        for (id, label) in &sources {
            select = select.option(id, label);
        }
        let gone = secret.provider.as_ref();
        if let Some(gone) = gone.filter(|id| !sources.iter().any(|(source, _)| source == *id)) {
            select = select.option(gone, gone);
        }
        let changed = self.changed.clone();
        let select = select.on_change(move |app, chosen, tx| {
            if let Some(secret) = access(app) {
                let at = reference(&secret.saved).filter(|(from, _)| *from == chosen);
                secret.reference = TextEdit::new(at.map_or("", |(_, at)| at));
                secret.provider = (chosen != TYPED).then(|| chosen.to_owned());
                secret.value = TextEdit::default();
                secret.check = Check::None;
            }
            changed(app, tx);
            tx.animated();
        });
        Some(select.build(app))
    }

    /// Asks the server to read the secret, so a typo shows here and not when something needs it.
    /// The answer says only whether it worked.
    fn check_button(&self, app: &App, access: impl Access) -> Option<El> {
        let provider = self.secret.provider.clone()?;
        let at = self.secret.reference.text.trim().to_owned();
        if !is_reference(&at) || !server::capability(app, self.environment, "secretSourceCheck") {
            return None;
        }
        let (mark, said) = match &self.secret.check {
            Check::None => (Icon::RefreshCw, t(app, "Check that the secret resolves", &[])),
            Check::Checking => (Icon::Ellipsis, t(app, "Checking the secret", &[])),
            Check::Resolved => (Icon::Check, t(app, "Secret resolved", &[])),
            Check::Failed(why) => (Icon::TriangleAlert, why.clone()),
        };
        let environment = self.environment.to_owned();
        let label = t(app, "Check {label}", &[("label", self.label.clone().into())]);
        let button = Button::icon(mark, label)
            .key(format!("{}-check", self.key))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .tooltip(said)
            .disabled(self.secret.check == Check::Checking)
            .on_press(move |app, _| {
                let Some(secret) = access(app) else { return };
                secret.check = Check::Checking;
                let payload = json!({"source": {"provider": provider, "reference": at}});
                let (access, asked) = (access.clone(), at.clone());
                app.call(
                    &environment,
                    "server.checkSecretSource",
                    payload,
                    move |app, _, answer| {
                        let lost = t(app, "Could not reach the server", &[]);
                        let current = access(app).filter(|secret| {
                            secret.check == Check::Checking && secret.reference.text.trim() == asked
                        });
                        let Some(secret) = current else { return };
                        secret.check = match answer {
                            Ok(answer) if answer["_tag"] == "Resolved" => Check::Resolved,
                            Ok(answer) => {
                                let why = answer["detail"].as_str().unwrap_or(&lost);
                                Check::Failed(why.to_owned())
                            }
                            Err(_) => Check::Failed(lost),
                        };
                    },
                );
            });
        Some(button.build(app))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_secret_stays_until_it_is_replaced_or_cleared() {
        let mut secret = Secret::new(&json!("redacted"));
        assert!(secret.is_saved());
        secret.value.text = " abc ".into();
        assert_eq!(secret.value(), json!("abc"));
        secret.value.text.clear();
        assert!(secret.is_saved());
        secret.cleared = true;
        assert_eq!(secret.value(), json!(""));
        assert!(!Secret::new(&json!("")).is_saved());
    }

    #[test]
    fn a_reference_is_saved_as_one() {
        let saved = json!({"provider": "team", "reference": "op://v/i/f"});
        let mut secret = Secret::new(&saved);
        assert!(secret.is_saved() && secret.is_valid());
        secret.reference.text = "op://v".into();
        assert!(!secret.is_valid());
    }
}
