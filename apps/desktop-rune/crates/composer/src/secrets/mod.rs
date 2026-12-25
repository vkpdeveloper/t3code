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

use crate::draft::Draft;
use crate::{Composer, input};

/// Its value is never saved with the draft and never part of what undo brings back.
pub(crate) struct PastedKey {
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

fn can_store(app: &App, thread: &ThreadRef) -> bool {
    let config = server::config(app, &thread.environment);
    config.is_some_and(|it| it.get("pastedSecretFiles").is_some_and(|on| on == true))
}

/// Keeps the keys of a paste out of the message. True when there were any; the text around them
/// is pasted.
pub(crate) fn paste(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    text: &str,
    range: Range<usize>,
) -> bool {
    if !can_store(app, thread) {
        return false;
    }
    let Some((found, rest)) = detect::in_paste(text) else { return false };
    let keys = found.into_iter().map(|it| PastedKey {
        id: new_id(),
        name: it.name,
        value: it.value,
        line: it.line,
    });
    app.get_mut::<Composer>().draft_mut(thread).keys.extend(keys);
    if !rest.is_empty() || !range.is_empty() {
        input::replace(app, tx, thread, range, &rest);
    }
    tx.animated();
    true
}

/// Whether the message has a key: one that waits, or one in a file on its machine.
pub(crate) fn has_any(app: &App, thread: &ThreadRef) -> bool {
    let draft = app.get::<Composer>().drafts.get(thread);
    draft.is_some_and(|it| !it.keys.is_empty() || !saved_secrets(&it.prompt()).is_empty())
}

/// The keys that share a name with one before them.
fn duplicates(draft: &Draft) -> HashSet<&Id> {
    let mut names: HashSet<String> =
        saved_secrets(&draft.prompt()).into_iter().map(|it| it.name).collect();
    draft.keys.iter().filter(|key| !names.insert(key.name.clone())).map(|key| &key.id).collect()
}

/// Why the message cannot go while keys wait beside it.
pub(crate) fn blocks(app: &App, thread: &ThreadRef) -> Option<String> {
    let draft = app.get::<Composer>().drafts.get(thread).filter(|it| !it.keys.is_empty())?;
    let why = match duplicates(draft).is_empty() {
        true => "Secure or remove pending keys before sending.",
        false => "Resolve duplicate key names before sending.",
    };
    Some(t(app, why, &[]))
}

fn secure(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    let composer = app.get_mut::<Composer>();
    let draft = composer.draft_mut(thread);
    if !duplicates(draft).is_empty() {
        return;
    }
    let mut keys: Vec<_> = draft.keys.iter().map(|it| (it.id.clone(), it.value.clone())).collect();
    keys.reverse();
    if composer.securing.insert(thread.clone()) {
        store(app, tx, thread.clone(), keys, Vec::new());
    }
}

/// Stores the last of `left`, then the others. The first that fails ends it.
fn store(
    app: &mut App,
    tx: &mut Tx,
    thread: ThreadRef,
    mut left: Vec<(Id, String)>,
    mut stored: Vec<(Id, String)>,
) {
    tx.animated();
    let next = left.pop().filter(|_| app.environments.contains_key(&thread.environment));
    let Some((id, value)) = next else { return finish(app, tx, &thread, stored) };
    let input = json!({ "threadId": thread.thread, "value": value });
    let environment = thread.environment.clone();
    app.call(&environment, "secrets.storePasted", input, move |app, tx, answer| {
        let file = answer.ok().and_then(|it| it["file"].as_str().map(str::to_owned));
        let Some(file) = file else {
            // What went wrong may quote the key, so it is not shown.
            let title = t(app, "Could not secure all keys. Try again.", &[]);
            t3_ui::toast(app, tx, Toast::error(title).key("pasted-keys"));
            return finish(app, tx, &thread, stored);
        };
        stored.push((id, file));
        store(app, tx, thread, left, stored);
    });
}

/// Names the stored keys at the end of the message.
fn finish(app: &mut App, tx: &mut Tx, thread: &ThreadRef, stored: Vec<(Id, String)>) {
    let composer = app.get_mut::<Composer>();
    composer.securing.remove(thread);
    // The new thread may have moved to another machine, which does not have the files.
    let Some(draft) = composer.drafts.get_mut(thread) else { return };
    let mut names = String::new();
    for (id, file) in stored {
        if let Some(at) = draft.keys.iter().position(|key| key.id == id) {
            names.push_str(&saved_secret_text(&draft.keys.remove(at).name, &file));
            names.push(' ');
        }
    }
    if names.is_empty() {
        return;
    }
    append(app, tx, thread, &names);
}

fn append(app: &mut App, tx: &mut Tx, thread: &ThreadRef, words: &str) {
    let written = &app.get_mut::<Composer>().draft_mut(thread).edit.text;
    let end = written.len();
    let joined = end > 0 && !written.ends_with(char::is_whitespace);
    let space = if joined { " " } else { "" };
    input::replace(app, tx, thread, end..end, &format!("{space}{words}"));
    crate::focus(app, tx, thread);
}

fn remove(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &Id) -> Option<PastedKey> {
    tx.animated();
    let keys = &mut app.get_mut::<Composer>().draft_mut(thread).keys;
    let at = keys.iter().position(|key| key.id == *id)?;
    Some(keys.remove(at))
}

fn paste_as_is(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &Id) {
    if let Some(key) = remove(app, tx, thread, id) {
        append(app, tx, thread, &key.line);
    }
}

/// Drops what had the name first: a key stored earlier, or one that still waits.
fn replace_existing(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &Id) {
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    let Some(name) = draft.keys.iter().find(|key| key.id == *id).map(|key| key.name.clone()) else {
        return;
    };
    let mut prompt = draft.prompt();
    if let Some(saved) = saved_secrets(&prompt).into_iter().find(|it| it.name == name) {
        prompt.replace_range(saved.range, "");
        crate::set_text(app, tx, thread, &prompt);
    } else if let Some(first) = draft.keys.iter().find(|key| key.name == name) {
        let first = first.id.clone();
        if first != *id {
            remove(app, tx, thread, &first);
        }
    }
}

fn new_name(draft: &Draft, details: &Details) -> Option<String> {
    let name = details.name.text.trim();
    let taken = draft.keys.iter().any(|key| key.name == name)
        || saved_secrets(&draft.prompt()).iter().any(|saved| saved.name == name);
    // Someone may paste the key itself here.
    let good = is_secret_name(name) && detect::key(name).is_none() && !taken;
    good.then(|| name.to_owned())
}

fn rename(app: &mut App, tx: &mut Tx, thread: &ThreadRef, id: &Id) {
    let composer = app.get::<Composer>();
    let Some(draft) = composer.drafts.get(thread) else { return };
    let details = composer.key_details.as_ref().filter(|it| it.key == *id);
    let Some(name) = details.and_then(|details| new_name(draft, details)) else { return };
    let draft = app.get_mut::<Composer>().draft_mut(thread);
    if let Some(key) = draft.keys.iter_mut().find(|key| key.id == *id) {
        key.name = name;
        tx.animated();
    }
}

/// The keys that wait, and the button that stores them. Goes between the text and the footer.
pub(crate) fn row_of_keys(app: &App, thread: &ThreadRef) -> El {
    let draft = app.get::<Composer>().drafts.get(thread).filter(|it| !it.keys.is_empty());
    let content = draft.map(|draft| {
        let busy = app.get::<Composer>().securing.contains(thread);
        let twice = duplicates(draft);
        let chips = draft.keys.iter().map(|key| {
            let chip = chip(app, thread, draft, key, twice.contains(&key.id), busy);
            chip.transition(motion::pop())
        });
        let label = match draft.keys.len() {
            1 => t(app, "Secure key", &[]),
            count => t(app, "Secure all ({count})", &[("count", count.into())]),
        };
        let of = thread.clone();
        let button = Button::new(label)
            .key("secure-keys")
            .primary()
            .size(ButtonSize::Sm)
            .disabled(!twice.is_empty() || !can_store(app, thread))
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

fn chip(
    app: &App,
    thread: &ThreadRef,
    draft: &Draft,
    key: &PastedKey,
    twice: bool,
    busy: bool,
) -> El {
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
        .build(app, trigger, || details(app, thread, draft, key, twice))
}

fn details(app: &App, thread: &ThreadRef, draft: &Draft, key: &PastedKey, twice: bool) -> El {
    let c = &app.colors;
    let id = &key.id;
    let fresh = Details::of(&key.id, &key.name);
    let shown = app.get::<Composer>().key_details.as_ref().filter(|it| it.key == *id);
    let shown = shown.unwrap_or(&fresh);
    let small = |words: &str| text(t(app, words, &[])).font(font::SMALL).wrap();
    // Acts on this key, with the thread and the key at hand.
    let act = |run: fn(&mut App, &mut Tx, &ThreadRef, &Id)| {
        let (thread, id) = (thread.clone(), id.clone());
        move |app: &mut App, tx: &mut Tx| run(app, tx, &thread, &id)
    };
    let button = |label: &str, kind| {
        Button::new(t(app, label, &[])).key(label).kind(kind).size(ButtonSize::Sm)
    };
    let content = col().key("details").w_full().gap(10.0).on_mount({
        let (id, name) = (id.clone(), key.name.clone());
        move |app: &mut App, _: &mut Tx| {
            app.get_mut::<Composer>().key_details = Some(Details::of(&id, &name));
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
            app.get_mut::<Composer>().key_details.as_mut().map(|it| &mut it.name)
        })
        .on_submit(act(rename))
        .build(&app.kit)
        .key("key-name");
    let rename = renamed.then(|| {
        button("Rename", ButtonKind::Outline)
            .disabled(new_name(draft, shown).is_none())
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
            if let Some(details) = &mut app.get_mut::<Composer>().key_details {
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
    if let Some(details) = &mut app.get_mut::<Composer>().key_details {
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
