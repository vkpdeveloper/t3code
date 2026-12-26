//! API keys pasted into a message. They wait beside the text, in memory only, until the server has
//! put them in a private file; then the message names the file instead.

mod detect;

use std::collections::HashSet;
use std::ops::Range;

use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::Placement;
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t};
use t3_store::{Id, is_secret_name, new_id, saved_secret_text, saved_secrets};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, Popover, Toast, font, icon, motion};

use crate::state::Requests;

/// A composer or one question in a request. A late save belongs only to that field.
pub trait Target: Clone + Send + 'static {
    fn thread(&self) -> &ThreadRef;
    fn draft<'a>(&self, app: &'a App) -> Option<(&'a Keys, &'a TextEdit)>;
    fn keys_mut<'a>(&self, app: &'a mut App) -> Option<&'a mut Keys>;
    fn replace(&self, app: &mut App, tx: &mut Tx, range: Range<usize>, text: &str);
}

#[derive(Clone, Default)]
pub struct Keys {
    pending: Vec<PastedKey>,
    busy: bool,
    // Keys that went into the text on purpose. Undo can bring one back, so they are kept for good.
    plain: Vec<String>,
}

// In a rich composer a saved key is a pill, while an answer holds the reference literally.
fn saved(edit: &TextEdit) -> impl Iterator<Item = t3_store::SavedSecret> + '_ {
    let pills = edit.pills().filter_map(|(range, source)| {
        let mut key = saved_secrets(source).into_iter().next()?;
        key.range = range;
        Some(key)
    });
    saved_secrets(&edit.text).into_iter().chain(pills)
}

impl Keys {
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Returns only the text safe to insert into the field.
    pub fn intercept(&mut self, text: &str) -> Option<String> {
        let (found, rest) = detect::in_paste(text)?;
        self.pending.extend(found.into_iter().map(|it| PastedKey {
            id: new_id(),
            name: it.name,
            value: it.value,
            line: it.line,
        }));
        Some(rest)
    }

    /// The keys of a paste that goes into the field as it is, so that no draft on disk gets them.
    pub fn let_through(&mut self, text: &str) {
        let found = detect::in_paste(text).map(|(found, _)| found).unwrap_or_default();
        self.plain.extend(found.into_iter().map(|it| it.value));
    }

    pub fn can_stash(&self, prompt: &str) -> bool {
        self.is_empty() && !self.plain.iter().any(|value| prompt.contains(value))
    }

    pub fn restore_plain(&mut self, previous: Self) {
        self.plain.extend(previous.plain);
    }

    pub fn for_disk(&self, mut prompt: String) -> String {
        for value in &self.plain {
            prompt = prompt.replace(value, "");
        }
        prompt
    }

    pub fn duplicates(&self, edit: &TextEdit) -> HashSet<&Id> {
        let mut names: HashSet<String> = saved(edit).map(|it| it.name).collect();
        self.pending
            .iter()
            .filter(|key| !names.insert(key.name.clone()))
            .map(|key| &key.id)
            .collect()
    }
}

/// Its value is never saved with the draft and never part of what undo brings back.
#[derive(Clone)]
struct PastedKey {
    id: Id,
    name: String,
    value: String,
    line: String,
}

/// What the open chip shows of its key.
pub(crate) struct Details {
    key: Id,
    name: TextEdit,
    revealed: bool,
    /// Asks whether the key may go into the message after all.
    confirming: bool,
}

/// Whether a pasted key has to wait. Until the server says what it can do, it might store keys.
pub fn holds_keys(app: &App, thread: &ThreadRef) -> bool {
    server::config(app, &thread.environment).is_none() || can_store(app, thread)
}

fn can_store(app: &App, thread: &ThreadRef) -> bool {
    let config = server::config(app, &thread.environment);
    config.is_some_and(|it| it.get("pastedSecretFiles").is_some_and(|on| on == true))
}

fn secure(app: &mut App, tx: &mut Tx, target: &impl Target) {
    let Some((keys, edit)) = target.draft(app) else { return };
    if keys.busy || !keys.duplicates(edit).is_empty() {
        return;
    }
    let left = keys.pending.iter().rev().map(|it| (it.id.clone(), it.value.clone())).collect();
    if let Some(keys) = target.keys_mut(app) {
        keys.busy = true;
        store(app, tx, target.clone(), left, Vec::new());
    }
}

/// Stores the last of `left`, then the others. The first that fails ends it.
fn store(
    app: &mut App,
    tx: &mut Tx,
    target: impl Target,
    mut left: Vec<(Id, String)>,
    mut stored: Vec<(Id, String)>,
) {
    tx.animated();
    let thread = target.thread();
    let next = left.pop().filter(|_| app.environments.contains_key(&thread.environment));
    let Some((id, value)) = next else { return finish(app, tx, &target, stored) };
    let input = json!({ "threadId": thread.thread, "value": value });
    let environment = thread.environment.clone();
    app.call(&environment, "secrets.storePasted", input, move |app, tx, answer| {
        let file = answer.ok().and_then(|it| it["file"].as_str().map(str::to_owned));
        let Some(file) = file else {
            // What went wrong may quote the key, so it is not shown.
            let title = t(app, "Could not secure all keys. Try again.", &[]);
            t3_ui::toast(app, tx, Toast::error(title).key("pasted-keys"));
            return finish(app, tx, &target, stored);
        };
        stored.push((id, file));
        store(app, tx, target, left, stored);
    });
}

/// Names the stored keys at the end of the message.
fn finish(app: &mut App, tx: &mut Tx, target: &impl Target, stored: Vec<(Id, String)>) {
    let Some(keys) = target.keys_mut(app) else { return };
    keys.busy = false;
    let mut names = String::new();
    for (id, file) in stored {
        if let Some(at) = keys.pending.iter().position(|key| key.id == id) {
            names.push_str(&saved_secret_text(&keys.pending.remove(at).name, &file));
            names.push(' ');
        }
    }
    if !names.is_empty() {
        append(app, tx, target, &names);
    }
}

fn append(app: &mut App, tx: &mut Tx, target: &impl Target, words: &str) {
    let Some((_, edit)) = target.draft(app) else { return };
    let written = &edit.text;
    let end = written.len();
    let joined = end > 0 && !written.ends_with(char::is_whitespace);
    let space = if joined { " " } else { "" };
    target.replace(app, tx, end..end, &format!("{space}{words}"));
}

fn remove(app: &mut App, tx: &mut Tx, target: &impl Target, id: &Id) -> Option<PastedKey> {
    tx.animated();
    let keys = &mut target.keys_mut(app)?.pending;
    let at = keys.iter().position(|key| key.id == *id)?;
    Some(keys.remove(at))
}

fn paste_as_is(app: &mut App, tx: &mut Tx, target: &impl Target, id: &Id) {
    if let Some(key) = remove(app, tx, target, id)
        && let Some(keys) = target.keys_mut(app)
    {
        keys.plain.push(key.value);
        append(app, tx, target, &key.line);
    }
}

/// Drops what had the name first: a key stored earlier, or one that still waits.
fn replace_existing(app: &mut App, tx: &mut Tx, target: &impl Target, id: &Id) {
    let Some((keys, edit)) = target.draft(app) else { return };
    let Some(name) = keys.pending.iter().find(|key| key.id == *id).map(|key| &key.name) else {
        return;
    };
    let existing = saved(edit).find(|it| it.name == *name);
    if let Some(saved) = existing {
        target.replace(app, tx, saved.range, "");
    } else if let Some(first) = keys.pending.iter().find(|key| key.name == *name) {
        let first = first.id.clone();
        if first != *id {
            remove(app, tx, target, &first);
        }
    }
}

fn new_name(app: &App, target: &impl Target, details: &Details) -> Option<String> {
    let (keys, edit) = target.draft(app)?;
    let name = details.name.text.trim();
    let taken = keys.pending.iter().any(|key| key.name == name)
        || saved(edit).any(|saved| saved.name == name);
    let good = is_secret_name(name) && detect::key(name).is_none() && !taken;
    good.then(|| name.to_owned())
}

fn rename(app: &mut App, tx: &mut Tx, target: &impl Target, id: &Id) {
    let details = app.get::<Requests>().key_details.as_ref().filter(|it| it.key == *id);
    let Some(name) = details.and_then(|details| new_name(app, target, details)) else { return };
    if let Some(keys) = target.keys_mut(app)
        && let Some(key) = keys.pending.iter_mut().find(|key| key.id == *id)
    {
        key.name = name;
        tx.animated();
    }
}

pub fn row_of_keys(app: &App, target: &impl Target) -> El {
    let draft = target.draft(app).filter(|(keys, _)| !keys.is_empty());
    let content = draft.map(|(keys, edit)| {
        let busy = keys.busy;
        let twice = keys.duplicates(edit);
        let chips = keys.pending.iter().map(|key| {
            let chip = chip(app, target, key, twice.contains(&key.id), busy);
            chip.transition(motion::pop())
        });
        let label = match keys.pending.len() {
            1 => t(app, "Secure key", &[]),
            count => t(app, "Secure all ({count})", &[("count", count.into())]),
        };
        let of = target.clone();
        let button = Button::new(label)
            .key("secure-keys")
            .primary()
            .size(ButtonSize::Sm)
            .disabled(!twice.is_empty() || !can_store(app, target.thread()))
            .busy(busy)
            .on_press(move |app, tx| secure(app, tx, &of));
        row()
            .key("keys")
            .w_full()
            .px(12.0)
            .pb(8.0)
            .gap(8.0)
            .items_end()
            .child(row().grow(1.0).w(0.0).gap(6.0).flex_wrap().children(chips))
            .child(button.build(app))
            .transition(rune::Transition::opacity())
    });
    let open = content.is_some();
    col().key("keys-room").w_full().animated_height_auto(open, motion::LAYOUT).children(content)
}

fn chip(app: &App, target: &impl Target, key: &PastedKey, twice: bool, busy: bool) -> El {
    const LONGEST: usize = 28;
    let short = match key.name.len() > LONGEST {
        true => format!("{}\u{2026}", &key.name[..LONGEST - 1]),
        false => key.name.clone(),
    };
    let glyph = if twice { Icon::TriangleAlert } else { Icon::KeyRound };
    let trigger = Button::new(short)
        .kind(if twice { ButtonKind::WarningOutline } else { ButtonKind::Outline })
        .size(ButtonSize::Sm)
        .lead_el(icon(glyph, 14.0).color(app.colors.attention))
        .chevron()
        .disabled(busy)
        .build(app);
    Popover::new(format!("pasted-key-{}", key.id))
        .label(&key.name)
        .placement(Placement::TopStart)
        .padding(12.0)
        .width(300.0)
        .build(app, trigger, || details(app, target, key, twice))
}

fn details<T: Target>(app: &App, target: &T, key: &PastedKey, twice: bool) -> El {
    let c = &app.colors;
    let id = &key.id;
    let fresh = Details::of(&key.id, &key.name);
    let shown = app.get::<Requests>().key_details.as_ref().filter(|it| it.key == *id);
    let shown = shown.unwrap_or(&fresh);
    let small = |words: &str| text(t(app, words, &[])).font(font::SMALL).wrap();
    // Acts on this key, with the thread and the key at hand.
    let act = |run: fn(&mut App, &mut Tx, &T, &Id)| {
        let (thread, id) = (target.clone(), id.clone());
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread, &id)
    };
    let button = |label: &str, kind| {
        Button::new(t(app, label, &[])).key(label).kind(kind).size(ButtonSize::Sm)
    };
    let content = col().key("details").w_full().gap(10.0).on_mount({
        let (id, name) = (id.clone(), key.name.clone());
        move |app: &mut App, _: &mut Tx| {
            app.get_mut::<Requests>().key_details = Some(Details::of(&id, &name));
        }
    });
    if shown.confirming {
        let warning = "The full key will appear in your draft and chat history if you send it.";
        let back = button("Cancel", ButtonKind::Ghost).on_press(|app, tx| confirm(app, tx, false));
        let go = button("Paste as is", ButtonKind::Danger).on_press(act(paste_as_is));
        let buttons = row().w_full().gap(8.0).justify_end();
        return content
            .child(small(warning).color(c.text))
            .child(buttons.child(back.build(app)).child(go.build(app)));
    }
    let renamed = shown.name.text.trim() != key.name;
    let field = t3_ui::input(&shown.name, t(app, "Key name", &[]), FieldSize::Sm)
        .on_edit_opt(|app: &mut App| {
            app.get_mut::<Requests>().key_details.as_mut().map(|it| &mut it.name)
        })
        .on_submit(act(rename))
        .build(&app.kit)
        .key("key-name");
    let rename = renamed.then(|| {
        button("Rename", ButtonKind::Outline)
            .disabled(new_name(app, target, shown).is_none())
            .on_press(act(rename))
            .build(app)
    });
    let value = match shown.revealed {
        true => key.value.clone(),
        false => {
            let last = key.value.len() - 4;
            format!(
                "\u{2022}\u{2022}\u{2022}\u{2022} \u{2022}\u{2022}\u{2022}\u{2022} {}",
                &key.value[last..]
            )
        }
    };
    let eye = if shown.revealed { Icon::EyeOff } else { Icon::Eye };
    let eye = Button::icon(eye, t(app, "Show {label}", &[("label", key.name.as_str().into())]))
        .key("reveal")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .pressed(shown.revealed)
        .on_press(|app, tx| {
            if let Some(details) = &mut app.get_mut::<Requests>().key_details {
                details.revealed = !details.revealed;
            }
            tx.animated();
        });
    let value = text(value).font(font::MONO).color(c.text).wrap_anywhere().grow(1.0).w(0.0);
    let twice = twice.then(|| {
        let replace = button("Replace existing", ButtonKind::WarningOutline);
        row()
            .w_full()
            .gap(8.0)
            .items_center()
            .child(small("Duplicate key name").color(c.attention).grow(1.0).w(0.0))
            .child(replace.on_press(act(replace_existing)).build(app))
    });
    let note = "Kept out of chat, in a private file this agent's commands can read for 24 hours";
    let drop = button("Remove", ButtonKind::GhostDanger).on_press(act(|app, tx, thread, id| {
        remove(app, tx, thread, id);
    }));
    let plain = button("Paste as is", ButtonKind::Outline);
    let plain = plain.on_press(|app, tx| confirm(app, tx, true));
    content
        .child(row().w_full().gap(8.0).items_center().child(field).children(rename))
        .child(row().w_full().gap(8.0).items_center().child(value).child(eye.build(app)))
        .children(twice)
        .child(small(note).color(c.text_muted))
        .child(
            row()
                .w_full()
                .items_center()
                .child(drop.build(app))
                .child(el().grow(1.0))
                .child(plain.build(app)),
        )
}

fn confirm(app: &mut App, tx: &mut Tx, on: bool) {
    if let Some(details) = &mut app.get_mut::<Requests>().key_details {
        details.confirming = on;
    }
    tx.animated();
}

impl Details {
    fn of(key: &Id, name: &str) -> Self {
        let name = TextEdit::new(name);
        Self { key: key.clone(), name, revealed: false, confirming: false }
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;

    #[test]
    fn a_pasted_key_stays_out_of_the_saved_draft() {
        let key = format!("ghp_{}", "aB3dEF".repeat(6));
        let pasted = format!("use this\n{key}");

        let mut held = Keys::default();
        assert_eq!(held.intercept(&pasted).as_deref(), Some("use this\n"));
        assert!(!held.is_empty());

        let mut plain = Keys::default();
        plain.let_through(&pasted);
        assert!(plain.is_empty());
        assert!(!plain.can_stash(&pasted));
        assert_eq!(plain.for_disk(pasted), "use this\n");
    }
}
