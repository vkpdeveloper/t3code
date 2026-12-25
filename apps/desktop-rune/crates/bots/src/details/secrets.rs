//! Secrets the bot's commands get as environment variables. Their values only ever go in.

use rune::{El, Key, KeyEvent, TextEdit, Tx, col, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::{Arg, t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Confirm, FieldSize, Icon, confirm, font, input};

use super::{Part, details, details_mut, listed, read_part, row_actions, row_button, small};
use crate::data::ask;
use crate::model::Secret;

const RESERVED: [&str; 14] = [
    "PATH",
    "HOME",
    "USER",
    "SHELL",
    "PWD",
    "OLDPWD",
    "TMPDIR",
    "TERM",
    "LANG",
    "IFS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
];
const RESERVED_STARTS: [&str; 7] =
    ["LD_", "DYLD_", "NODE_", "BASH_", "ANTHROPIC_", "CLAUDE_", "T3_"];
const REPLACING: &str = "secret-replacing";

fn is_name(name: &str) -> bool {
    let letters = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(letters)
        && !RESERVED.contains(&name)
        && !RESERVED_STARTS.iter().any(|start| name.starts_with(start))
}

pub fn view(app: &App) -> El {
    let secrets = listed(app, Part::Secrets, &details(app).secrets, |secrets| {
        if secrets.is_empty() {
            let words = "No secrets yet. The bot uses them by name in its commands.";
            return small(app, t(app, words, &[]));
        }
        col().w_full().gap(2.0).children(secrets.iter().map(|secret| row_of(app, secret)))
    });
    let (name, value) = (&details(app).secret_name, &details(app).secret_value);
    let bad = !name.text.is_empty() && !is_name(&name.text);
    let name_field = input(name, t(app, "Secret name", &[]), FieldSize::Sm)
        .placeholder(t(app, "NAME, like GITHUB_TOKEN", &[]))
        .invalid(bad)
        .on_edit(|app: &mut App| &mut details_mut(app).secret_name)
        .on_change(|app: &mut App, _: &mut Tx| {
            let name = &mut details_mut(app).secret_name;
            if name.text.contains(|c: char| c.is_lowercase()) {
                *name = TextEdit::new(name.text.to_uppercase());
            }
        })
        .on_submit(add)
        .build(&app.kit)
        .key("secret-name");
    let value_field = input(value, t(app, "Secret value", &[]), FieldSize::Sm)
        .secure()
        .placeholder(t(app, "Value", &[]))
        .on_edit(|app: &mut App| &mut details_mut(app).secret_value)
        .on_submit(add)
        .build(&app.kit)
        .key("secret-value");
    let button = Button::new(t(app, "Add", &[]))
        .key("add")
        .size(ButtonSize::Sm)
        .disabled(bad || name.text.is_empty() || value.text.is_empty())
        .on_press(add);
    let why = bad.then(|| {
        let words = "Use capitals, digits and underscores, like GITHUB_TOKEN, and not a name the \
                     agent uses itself.";
        small(app, t(app, words, &[])).color(app.colors.error)
    });
    col()
        .w_full()
        .gap(8.0)
        .child(secrets)
        .child(name_field)
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_center()
                .child(col().grow(1.0).min_w(0.0).child(value_field))
                .child(button.build(app)),
        )
        .children(why)
}

/// Saves one secret, then runs `then` when that worked.
fn save(app: &App, name: &str, value: &str, then: impl FnOnce(&mut App) + Send + 'static) {
    let Some(at) = details(app).of.clone() else { return };
    let payload = json!({ "botId": at.bot, "name": name, "value": value });
    let failed = "Could not save the secret";
    ask(app, &at.environment, "botSecrets.set", payload, failed, move |app, _, answer| {
        if answer.is_some() {
            then(app);
            read_part(app, Part::Secrets);
        }
    });
}

fn add(app: &mut App, _: &mut Tx) {
    let (name, value) = (&details(app).secret_name.text, &details(app).secret_value.text);
    if is_name(name) && !value.is_empty() {
        save(app, name, value, |app| {
            details_mut(app).secret_name = TextEdit::default();
            details_mut(app).secret_value = TextEdit::new("").secure();
        });
    }
}

fn replace(app: &mut App, _: &mut Tx) {
    if let Some((name, value)) = &details(app).replacing
        && !value.text.is_empty()
    {
        save(app, name, &value.text, |app| details_mut(app).replacing = None);
    }
}

fn row_of(app: &App, secret: &Secret) -> El {
    let c = &app.colors;
    let key = format!("secret-{}", secret.name);
    let named = |words: &str| t(app, words, &[("secretName", Arg::from(&*secret.name))]);
    let replacing = details(app).replacing.as_ref().filter(|(name, _)| *name == secret.name);
    if let Some((_, value)) = replacing {
        let label = named("New value for {secretName}");
        let field = input(value, label.clone(), FieldSize::Sm)
            .secure()
            .placeholder(label)
            .on_edit(|app: &mut App| {
                &mut details_mut(app).replacing.get_or_insert_with(Default::default).1
            })
            .on_submit(replace)
            .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                let leaves = event.key == Key::Escape;
                if leaves {
                    details_mut(app).replacing = None;
                    tx.animated();
                }
                leaves
            })
            .build(&app.kit)
            .key(REPLACING);
        let button = Button::new(t(app, "Save", &[]))
            .key("save")
            .size(ButtonSize::Sm)
            .disabled(value.text.is_empty())
            .on_press(replace);
        return row()
            .key(key)
            .w_full()
            .gap(6.0)
            .child(col().grow(1.0).min_w(0.0).child(field))
            .child(button.build(app));
    }
    let (edited, deleted) = (secret.name.clone(), secret.name.clone());
    let edit = named("Replace {secretName}");
    let edit = row_button("replace", Icon::Pencil, edit, ButtonKind::GhostMuted).on_press(
        move |app: &mut App, tx: &mut Tx| {
            details_mut(app).replacing = Some((edited.clone(), TextEdit::new("").secure()));
            tx.focus_when_shown(REPLACING, false);
            tx.animated();
        },
    );
    let remove = named("Delete {secretName}");
    let remove = row_button("delete", Icon::Trash2, remove, ButtonKind::GhostDanger)
        .on_press(move |app: &mut App, tx: &mut Tx| ask_delete(app, tx, &deleted));
    let when = tr(app).day_time(secret.updated_at.0, t3_prefs::now_ms());
    let actions = row_actions(&key, vec![edit.build(app), remove.build(app)]);
    row()
        .key(key)
        .hover_group()
        .w_full()
        .h(28.0)
        .gap(4.0)
        .items_center()
        .child(
            text(secret.name.clone()).font(font::MONO).color(c.text).truncate().grow(1.0).shrink(),
        )
        .child(text(when).font(font::SMALL).color(c.text_muted))
        .child(actions)
}

fn ask_delete(app: &mut App, tx: &mut Tx, name: &str) {
    let Some(at) = details(app).of.clone() else { return };
    let payload = json!({ "botId": at.bot, "name": name });
    let question = Confirm::new(t(app, "Delete {name}?", &[("name", Arg::from(name))]))
        .body(t(app, "The bot's commands stop getting it.", &[]))
        .action(t(app, "Delete", &[]))
        .danger()
        .on_confirm(move |app, _| {
            let failed = "Could not delete the secret";
            let payload = payload.clone();
            ask(app, &at.environment, "botSecrets.delete", payload, failed, |app, _, _| {
                read_part(app, Part::Secrets);
            });
        });
    confirm(app, tx, question);
}

#[cfg(test)]
mod tests {
    use super::is_name;

    #[test]
    fn names_the_agent_reads_are_refused() {
        assert!(is_name("GITHUB_TOKEN"));
        for name in ["PATH", "T3_TOKEN", "1TOKEN", "MY-TOKEN", ""] {
            assert!(!is_name(name), "{name}");
        }
    }
}
