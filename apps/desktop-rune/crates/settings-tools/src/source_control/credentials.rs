//! Tokens and server addresses saved for a code host. Secrets typed here leave memory once saved
//! or when the host's settings close.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Map, Value, json};
use t3_core::App;
use t3_prefs::server;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, font, input, link};

use super::forges::{Field, Logins, Setup, forge_label, setup};
use super::logins::{Saved, is_token};
use super::{is_saving, save, state};
use crate::common::{muted, string, t};
use crate::secrets::{SecretField, secret_field};

/// What is typed into one host's settings.
#[derive(Default)]
pub struct Draft {
    host: TextEdit,
    texts: Map<String, Value>,
    /// The field that has the keyboard, over what `texts` says.
    typing: Option<(&'static str, TextEdit)>,
    token: SecretField,
    secrets: Vec<(&'static str, SecretField)>,
}

fn saved_value<'a>(app: &'a App, environment: &str, kind: &str) -> &'a Value {
    let hosts = &server::settings(app, environment).source_control_hosts;
    hosts.get(kind).unwrap_or(&Value::Null)
}

fn draft<'a>(app: &'a mut App, kind: &str) -> Option<&'a mut Draft> {
    state(app).drafts.get_mut(kind)
}

/// Starts over from what the server holds, dropping anything typed.
pub fn start(app: &mut App, environment: &str, kind: &str) {
    let saved = saved_value(app, environment, kind).clone();
    let mut draft = Draft::default();
    match setup(kind) {
        Setup::Logins(logins) => {
            draft.host = TextEdit::new(logins.public_host);
            let tokens = Saved::read(Some(&saved)).tokens;
            draft.token = SecretField::new(tokens.get(logins.public_host).unwrap_or(&Value::Null));
        }
        Setup::Fields(fields) => {
            let secrets = fields.iter().filter(|field| field.secret);
            draft.secrets =
                secrets.map(|field| (field.key, SecretField::new(&saved[field.key]))).collect();
        }
        Setup::None => return,
    }
    state(app).drafts.insert(kind.to_owned(), draft);
}

fn token_host(draft: &Draft) -> String {
    draft.host.text.trim().to_lowercase()
}

/// Another host has another token, so what was typed for the last one goes.
fn follow_host(app: &mut App, environment: &str, kind: &str) {
    let tokens = Saved::read(Some(saved_value(app, environment, kind))).tokens;
    if let Some(draft) = draft(app, kind) {
        let saved = tokens.get(&token_host(draft)).unwrap_or(&Value::Null);
        draft.token = SecretField::new(saved);
    }
}

/// Shows what the server holds now in the secret fields nobody is typing in. A save is answered
/// before the new settings arrive, so without this a saved token would read as not set.
pub fn refresh(app: &mut App, environment: &str) {
    let kinds: Vec<_> = state(app).drafts.keys().cloned().collect();
    for kind in kinds {
        let saved = saved_value(app, environment, &kind).clone();
        let tokens = Saved::read(Some(&saved)).tokens;
        let Some(draft) = draft(app, &kind) else { continue };
        for (key, field) in &mut draft.secrets {
            if field.change().is_none() {
                *field = SecretField::new(&saved[*key]);
            }
        }
        if draft.token.change().is_none() {
            let saved = tokens.get(&token_host(draft)).unwrap_or(&Value::Null);
            draft.token = SecretField::new(saved);
        }
    }
}

fn save_token(app: &mut App, tx: &mut Tx, environment: &str, kind: &str, clear: bool) {
    if is_saving(app, kind) {
        return;
    }
    let mut tokens = Saved::read(Some(saved_value(app, environment, kind))).tokens;
    let Some(draft) = draft(app, kind) else { return };
    let host = token_host(draft);
    let token = if clear { Some(json!("")) } else { draft.token.change() };
    let Some(token) = token.filter(|_| !host.is_empty() && (clear || draft.token.is_filled()))
    else {
        return;
    };
    let typed = draft.token.typed();
    // The whole map goes: the markers of the other tokens keep their values.
    tokens.insert(host, token);
    let patch = json!({"sourceControlHosts": {kind: {"tokens": tokens}}});
    let (environment_of, kind_of) = (environment.to_owned(), kind.to_owned());
    save(app, tx, environment, kind, patch, typed, move |app, _, saved| {
        if saved {
            follow_host(app, &environment_of, &kind_of);
        }
    });
}

/// `label` with the pieces of code in it as plain words: the sentence is about names, not syntax.
pub fn token(app: &App, environment: &str, kind: &'static str, logins: &'static Logins) -> El {
    let empty = Draft::default();
    let draft_now = app.get::<super::SourceControl>().drafts.get(kind).unwrap_or(&empty);
    let saving = is_saving(app, kind);
    let tokens = Saved::read(Some(saved_value(app, environment, kind))).tokens;
    let host = token_host(draft_now);
    let is_saved = tokens.get(&host).is_some_and(is_token);
    let label = forge_label(kind);
    let about = t(
        app,
        "A token saved here is used before {variable} and the {cli} login, so {label} works \
         without the {tool}. Give it {access}.",
        &[
            ("variable", logins.variable),
            ("cli", logins.cli),
            ("label", label),
            ("tool", logins.cli_label),
            ("access", logins.access),
        ],
    );
    let page = logins.token_page(if host.is_empty() { logins.public_host } else { &host });
    let about = col()
        .w_full()
        .gap(4.0)
        .items_start()
        .child(muted(app, about).max_w(672.0))
        .child(link(app, &t(app, "Create a token", &[]), page));

    let submit = {
        let environment = environment.to_owned();
        move |app: &mut App, tx: &mut Tx| save_token(app, tx, &environment, kind, false)
    };
    let followed = environment.to_owned();
    let host_label = t(app, "Host", &[]);
    let host_field = input(&draft_now.host, host_label.clone(), FieldSize::Md)
        .placeholder(logins.public_host)
        .disabled(saving)
        .on_edit_opt(move |app: &mut App| draft(app, kind).map(|draft| &mut draft.host))
        .on_change(move |app: &mut App, _: &mut Tx| follow_host(app, &followed, kind))
        .on_submit(submit.clone())
        .build(&app.kit)
        .key(format!("{kind}-token-host"));
    let token_field = secret_field(
        app,
        environment,
        &format!("{kind}-token"),
        &t(app, "{label} token", &[("label", label)]),
        &draft_now.token,
        saving,
        move |app: &mut App| draft(app, kind).map(|draft| &mut draft.token),
        submit.clone(),
    );
    let token_label = t(app, "Token", &[]);
    let host_box = t3_ui::labelled(app, host_label, host_field, None);
    let token_box = t3_ui::labelled(app, token_label, token_field, None);
    let key = format!("{kind}-token-form");
    let boxes = if crate::common::narrow(&key, 480.0) {
        col().w_full().gap(12.0).child(host_box).child(token_box)
    } else {
        row()
            .w_full()
            .gap(12.0)
            .items_start()
            .child(row().w(192.0).child(host_box))
            .child(row().grow(1.0).w(0.0).child(token_box))
    };

    let hosts: Vec<_> =
        tokens.iter().filter(|(_, value)| is_token(value)).map(|(host, _)| &**host).collect();
    let said = if hosts.is_empty() {
        let line = "No token saved; the server uses {variable} or the {cli} login.";
        t(app, line, &[("variable", logins.variable), ("cli", logins.cli)])
    } else {
        t(app, "Saved for {hosts}.", &[("hosts", &hosts.join(", "))])
    };
    let clear = is_saved.then(|| {
        let environment = environment.to_owned();
        Button::new(t(app, "Remove", &[]))
            .key(format!("{kind}-token-remove"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(saving)
            .on_press(move |app, tx| save_token(app, tx, &environment, kind, true))
            .build(app)
    });
    let ready =
        !host.is_empty() && draft_now.token.is_filled() && draft_now.token.change().is_some();
    let done = Button::new(t(app, "Save", &[]))
        .key(format!("{kind}-token-save"))
        .primary()
        .size(ButtonSize::Xs)
        .disabled(!ready || saving)
        .on_press(submit)
        .build(app);
    let foot = row()
        .w_full()
        .gap(12.0)
        .items_center()
        .child(muted(app, said).grow(1.0).shrink())
        .children(clear)
        .child(done);
    col().key(key).w_full().gap(12.0).child(about).child(boxes).child(foot)
}

fn save_field(
    app: &mut App,
    tx: &mut Tx,
    environment: &str,
    kind: &'static str,
    field: &'static Field,
) {
    if is_saving(app, kind) {
        return;
    }
    let was = string(saved_value(app, environment, kind), field.key);
    let Some(draft) = draft(app, kind) else { return };
    let (value, typed) = if field.secret {
        let secret = draft.secrets.iter().find(|(key, _)| *key == field.key).map(|(_, it)| it);
        let Some(secret) = secret.filter(|secret| secret.is_valid()) else { return };
        let Some(value) = secret.change() else { return };
        (value, secret.typed())
    } else {
        let Some((_, edit)) = draft.typing.take_if(|(key, _)| *key == field.key) else { return };
        let typed = edit.text.trim().to_owned();
        if typed == was {
            return;
        }
        draft.texts.insert(field.key.to_owned(), json!(typed));
        (json!(typed), Vec::new())
    };
    let patch = json!({"sourceControlHosts": {kind: {field.key: value}}});
    let environment_of = environment.to_owned();
    save(app, tx, environment, kind, patch, typed, move |app, _, saved| {
        if saved || !field.secret {
            start(app, &environment_of, kind);
        }
    });
}

fn forget(app: &mut App, tx: &mut Tx, environment: &str, kind: &'static str) {
    let saved = saved_value(app, environment, kind).as_object().cloned().unwrap_or_default();
    let cleared: Map<_, _> = saved.into_iter().map(|(key, _)| (key, json!(""))).collect();
    let patch = json!({"sourceControlHosts": {kind: cleared}});
    let environment_of = environment.to_owned();
    save(app, tx, environment, kind, patch, Vec::new(), move |app, _, _| {
        start(app, &environment_of, kind);
    });
}

/// The fields of a host that needs no login per hostname. Each saves when it loses the keyboard.
pub fn fields(app: &App, environment: &str, kind: &'static str, fields: &'static [Field]) -> El {
    let empty = Draft::default();
    let draft_now = app.get::<super::SourceControl>().drafts.get(kind).unwrap_or(&empty);
    let saved = saved_value(app, environment, kind);
    let saving = is_saving(app, kind);
    let rows = fields.iter().map(|field| {
        let label = t(app, field.label, &[]);
        let key = format!("{kind}-{}", field.key);
        let commit = {
            let environment = environment.to_owned();
            move |app: &mut App, tx: &mut Tx| save_field(app, tx, &environment, kind, field)
        };
        let control = if field.secret {
            let blank = SecretField::default();
            let secret = draft_now.secrets.iter().find(|(key, _)| *key == field.key);
            let secret = secret.map_or(&blank, |(_, secret)| secret);
            secret_field(
                app,
                environment,
                &key,
                &label,
                secret,
                saving,
                move |app: &mut App| {
                    let secrets = &mut draft(app, kind)?.secrets;
                    secrets.iter_mut().find(|(key, _)| *key == field.key).map(|(_, it)| it)
                },
                commit.clone(),
            )
        } else {
            let was = draft_now.texts.get(field.key).unwrap_or(&saved[field.key]);
            let was = was.as_str().unwrap_or_default().to_owned();
            let typing = draft_now.typing.as_ref().filter(|(key, _)| *key == field.key);
            let shown = typing.map_or_else(|| TextEdit::new(&*was), |(_, edit)| edit.clone());
            input(&shown, label.clone(), FieldSize::Md)
                .placeholder(field.placeholder)
                .disabled(saving)
                .on_edit_opt(move |app: &mut App| {
                    let typing = &mut draft(app, kind)?.typing;
                    if typing.as_ref().is_none_or(|(key, _)| *key != field.key) {
                        *typing = Some((field.key, TextEdit::new(&*was)));
                    }
                    typing.as_mut().map(|(_, edit)| edit)
                })
                .on_submit(commit.clone())
                .build(&app.kit)
                .key(key.clone())
        };
        let left = move |app: &mut App, inside: bool, tx: &mut Tx| {
            if !inside {
                commit(app, tx);
            }
        };
        let page = field.link.map(|(label, page)| link(app, &t(app, label, &[]), page()));
        col()
            .key(format!("{key}-field"))
            .w_full()
            .gap(6.0)
            .items_start()
            .child(text(label).font(font::SMALL_MEDIUM).color(app.colors.text))
            .child(row().w_full().child(control).on_focus_within_change(left))
            .child(muted(app, t(app, field.description, &[])))
            .children(page)
    });
    let has_saved = saved.as_object().is_some_and(|saved| saved.values().any(|value| value != ""));
    let clear = has_saved.then(|| {
        let environment = environment.to_owned();
        let button = Button::new(t(app, "Remove", &[]))
            .key(format!("{kind}-remove"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .disabled(saving)
            .on_press(move |app, tx| forget(app, tx, &environment, kind));
        row().w_full().justify_end().child(button.build(app))
    });
    col().w_full().gap(16.0).children(rows).children(clear)
}
