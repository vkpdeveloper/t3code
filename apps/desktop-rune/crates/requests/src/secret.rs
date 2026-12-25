//! Secrets an agent asks for. The values go straight to the server: they are masked, never
//! logged, and leave this app's state as soon as they are sent.

use std::sync::Arc;

use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::Placement;
use serde_json::{Map, Value, json};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_store::{Item, ItemBody, SecretRequest};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Popover, font};
use t3_ui::{Icon, icon};

use crate::approval::problem;
use crate::machines::origin;
use crate::send;
use crate::state::{Key, Requests, SecretDraft};

const METHOD: &str = "secrets.answerRequest";
/// Names the only value of a request that has no fields of its own.
const ONLY: &str = "";

struct Field<'a> {
    name: &'a str,
    label: String,
    placeholder: Option<&'a str>,
    secret: bool,
}

fn fields<'a>(app: &App, request: &'a SecretRequest) -> Vec<Field<'a>> {
    if request.fields.is_empty() {
        return vec![Field {
            name: ONLY,
            label: request.label.clone(),
            placeholder: request.placeholder.as_deref(),
            secret: true,
        }];
    }
    let fields = request.fields.iter().map(|field| {
        let optional = field.optional == Some(true);
        let label = if optional {
            t!(app, "{label} (optional)", label = field.label.as_str())
        } else {
            field.label.clone()
        };
        Field {
            name: &field.name,
            label,
            placeholder: field.placeholder.as_deref(),
            secret: field.secret != Some(false),
        }
    });
    fields.collect()
}

/// The answer to send, or none while a value is missing.
fn answer(request: &SecretRequest, draft: &SecretDraft) -> Option<Value> {
    let typed = |name: &str| {
        let value = draft.field(name).map_or("", |edit| edit.text.trim());
        (!value.is_empty()).then(|| value.to_owned())
    };
    if request.fields.is_empty() {
        return typed(ONLY).map(|secret| json!({ "type": "save", "secret": secret }));
    }
    let mut values = Map::new();
    for field in &request.fields {
        match typed(&field.name) {
            Some(value) => {
                values.insert(field.name.clone(), value.into());
            }
            None if field.optional == Some(true) => {}
            None => return None,
        }
    }
    (!values.is_empty()).then(|| json!({ "type": "save", "values": values }))
}

fn save(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Arc<Item>) {
    let ItemBody::SecretRequest(request) = &item.body else { return };
    let key: Key = (thread.clone(), item.id.clone());
    let state = app.get_mut::<Requests>();
    if state.outbox.contains(&key) {
        return;
    }
    let Some(answer) = state.secrets.get(&key).and_then(|draft| answer(request, draft)) else {
        return;
    };
    let typed = state.secrets.remove(&key);
    send::answer_item(app, tx, thread, item, METHOD, answer, move |app, _, taken| {
        // Only a failed answer needs the values again.
        if let Some(typed) = typed.filter(|_| !taken) {
            app.get_mut::<Requests>().secrets.insert(key, typed);
        }
    });
}

fn decline(app: &mut App, tx: &mut Tx, thread: &ThreadRef, item: &Arc<Item>) {
    let key = (thread.clone(), item.id.clone());
    app.get_mut::<Requests>().secrets.remove(&key);
    send::answer_item(app, tx, thread, item, METHOD, json!({ "type": "decline" }), |_, _, _| {});
}

/// An environment variable's name, which reads better beside its field than above it.
fn is_variable(label: &str) -> bool {
    let first = label.starts_with(|c: char| c.is_ascii_uppercase() || c == '_');
    let rest = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    first && label.len() <= 48 && label.chars().all(rest)
}

pub fn view(app: &App, thread: &ThreadRef, item: &Arc<Item>, request: &SecretRequest) -> El {
    let c = &app.colors;
    let key: Key = (thread.clone(), item.id.clone());
    let state = app.get::<Requests>();
    let sent = state.outbox.contains(&key);
    let empty = SecretDraft::default();
    let draft = state.secrets.get(&key).unwrap_or(&empty);
    let fields = fields(app, request);
    let ready = answer(request, draft).is_some();

    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icon(Icon::KeyRound, 16.0).color(c.attention))
        .child(
            text(&request.label).font(font::BODY_MEDIUM).color(c.text_strong).truncate().shrink(),
        )
        .child(el().grow(1.0))
        .child(privacy(app, item, request));
    let several = fields.len() > 1 || !request.fields.is_empty();
    let site = request.url.as_deref().and_then(|url| Some((url, origin(url)?)));
    let site = site.map(|(url, origin)| {
        let host = origin.split_once("://").map_or(origin.as_str(), |(_, host)| host);
        row().child(t3_ui::link(app, host, url))
    });
    let reason = request.reason.trim();
    let inputs = fields.iter().map(|field| {
        let input = input(app, thread, item, field, draft, sent);
        if several {
            t3_ui::labelled(app, field.label.clone(), input, None).key(format!("f-{}", field.name))
        } else {
            input
        }
    });
    let inputs: Vec<El> = inputs.collect();
    let (saved, declined) = ((thread.clone(), item.clone()), (thread.clone(), item.clone()));
    let buttons = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().grow(1.0))
        .child(
            Button::new(t(app, "Decline", &[]))
                .key("decline")
                .kind(ButtonKind::Secondary)
                .size(ButtonSize::Sm)
                .disabled(sent)
                .on_press(move |app, tx| decline(app, tx, &declined.0, &declined.1))
                .build(app),
        )
        .child(
            Button::new(t(app, "Save securely", &[]))
                .key("save")
                .primary()
                .size(ButtonSize::Sm)
                .disabled(sent || !ready)
                .on_press(move |app, tx| save(app, tx, &saved.0, &saved.1))
                .build(app),
        );
    col()
        .w_full()
        .px(16.0)
        .pt(14.0)
        .pb(12.0)
        .gap(10.0)
        .child(head)
        .children(
            (!reason.is_empty())
                .then(|| text(reason).font(font::ROW).color(c.text_muted).wrap().selectable(true)),
        )
        .children(site)
        .children(inputs)
        .children(problem(app, &key))
        .child(buttons)
}

fn privacy(app: &App, item: &Item, request: &SecretRequest) -> El {
    let c = &app.colors;
    let file = request.delivery.as_deref() == Some("file");
    let label = if file { "Agent access for 24h" } else { "Hidden from agent" };
    let words = match (file, request.fields.is_empty()) {
        (false, _) => "Stored securely, never shown to the agent",
        (true, true) => {
            "Kept out of chat, in a private file this agent's commands can read for 24 hours"
        }
        (true, false) => {
            "Kept out of chat, in private files this agent's commands can read for 24 hours"
        }
    };
    let (label, words) = (t(app, label, &[]), t(app, words, &[]));
    let trigger = Button::new(label.clone())
        .key("privacy")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .lead(if file { Icon::Clock } else { Icon::EyeOff });
    Popover::new(format!("privacy-{}", item.id))
        .label(label)
        .placement(Placement::TopEnd)
        .width(260.0)
        .build(app, trigger.build(app), move || text(words).font(font::ROW).color(c.text).wrap())
}

fn input(
    app: &App,
    thread: &ThreadRef,
    item: &Arc<Item>,
    field: &Field,
    draft: &SecretDraft,
    sent: bool,
) -> El {
    let c = &app.colors;
    let key: Key = (thread.clone(), item.id.clone());
    let empty = if field.secret { TextEdit::new("").secure() } else { TextEdit::default() };
    let edit = draft.field(field.name).unwrap_or(&empty);
    let revealed = draft.revealed.contains(field.name);
    let placeholder = match field.placeholder {
        Some(words) => words.to_owned(),
        None if field.secret => t(app, "Paste the secret", &[]),
        None => String::new(),
    };
    let name = field.name.to_owned();
    let (to, asked) = (thread.clone(), item.clone());
    let mut input = t3_ui::input(edit, field.label.clone(), FieldSize::Lg)
        .placeholder(placeholder)
        .disabled(sent)
        .on_edit({
            let (key, name, secret) = (key.clone(), name.clone(), field.secret);
            move |app: &mut App| {
                let secrets = &mut app.get_mut::<Requests>().secrets;
                secrets.entry(key.clone()).or_default().field_mut(&name, secret)
            }
        })
        .on_submit(move |app: &mut App, tx: &mut Tx| save(app, tx, &to, &asked));
    if field.name == ONLY && is_variable(&field.label) {
        let name = text(&field.label).font(font::MONO).color(c.text_muted);
        input = input.leading(row().pr(4.0).child(name));
    }
    if field.secret {
        let label = if revealed {
            t!(app, "Hide {label}", label = field.label.as_str())
        } else {
            t!(app, "Show {label}", label = field.label.as_str())
        };
        let eye = Button::icon(if revealed { Icon::EyeOff } else { Icon::Eye }, label)
            .key("reveal")
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Xs)
            .pressed(revealed)
            .disabled(sent)
            .on_press(move |app, _| {
                let draft = app.get_mut::<Requests>().secrets.entry(key.clone()).or_default();
                if !draft.revealed.remove(&name) {
                    draft.revealed.insert(name.clone());
                }
            });
        input = input.secure().revealed(revealed).trailing(eye.build(app));
    }
    input.build(&app.kit).key(format!("secret-{}-{}", item.id, field.name))
}

#[cfg(test)]
mod tests {
    use t3_store::SecretField;

    use super::*;

    fn typed(values: &[(&str, &str)]) -> SecretDraft {
        let mut draft = SecretDraft::default();
        for (name, value) in values {
            *draft.field_mut(name, true) = TextEdit::new(*value).secure();
        }
        draft
    }

    #[test]
    fn sends_what_was_typed_and_waits_for_what_is_required() {
        let one = SecretRequest::default();
        assert_eq!(answer(&one, &typed(&[(ONLY, "  ")])), None);
        let sent = answer(&one, &typed(&[(ONLY, " key\n")]));
        assert_eq!(sent, Some(json!({ "type": "save", "secret": "key" })));

        let field = |name: &str, optional| SecretField {
            name: name.into(),
            optional: Some(optional),
            ..SecretField::default()
        };
        let two = SecretRequest {
            fields: vec![field("user", false), field("note", true)],
            ..SecretRequest::default()
        };
        assert_eq!(answer(&two, &typed(&[("note", "x")])), None);
        let sent = answer(&two, &typed(&[("user", "me"), ("note", "")]));
        assert_eq!(sent, Some(json!({ "type": "save", "values": { "user": "me" } })));
    }
}
