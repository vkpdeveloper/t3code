//! "Share with guest": makes the link and shows it once. The server never gives it out again.

use rune::{TextEdit, Tx, row, text};
use serde_json::{Value, json};
use t3_core::{App, RpcError, ThreadRef};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Dialog, FieldSize, Icon, copy_marked, font, input, is_copied};

use crate::{Guests, share};

const KEY: &str = "guest-share";
const COPY: &str = "guest-link-copy";

#[derive(Clone)]
pub enum Stage {
    Idle,
    Creating,
    Created(Box<TextEdit>),
    Failed(String),
}

pub fn open(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    app.get_mut::<Guests>().dialog = Some((thread.clone(), Stage::Idle));
    t3_ui::open(app, tx, KEY);
}

fn create(app: &mut App, tx: &mut Tx) {
    let Some((thread, stage)) = &mut app.get_mut::<Guests>().dialog else { return };
    if matches!(stage, Stage::Creating | Stage::Created(_)) {
        return;
    }
    *stage = Stage::Creating;
    let thread = thread.clone();
    tx.animated();
    let payload = json!({ "threadId": thread.thread });
    let environment = thread.environment.clone();
    app.call(&environment, "guestShare.create", payload, move |app, tx, result| {
        let next = match result.map(|answer| answer["url"].as_str().map(str::to_owned)) {
            Ok(Some(url)) => Stage::Created(Box::new(TextEdit::new(url))),
            Ok(None) => Stage::Failed(t(app, "Could not create a guest link.", &[])),
            Err(error) => Stage::Failed(reason(app, &error)),
        };
        // It may have been opened for another thread since.
        if let Some((shown, stage)) = &mut app.get_mut::<Guests>().dialog
            && *shown == thread
        {
            *stage = next;
            tx.animated();
        }
    });
}

/// The server sends only a name for what went wrong.
fn reason(app: &App, error: &RpcError) -> String {
    let name = match error {
        RpcError::Failed(value) => value.get("reason").and_then(Value::as_str),
        _ => None,
    };
    let words = match name {
        Some("disabled") => "Guest links are off. Turn them on in Settings > Labs.",
        Some("connect_unavailable") => "Guest links need a running T3 Connect tunnel.",
        Some("thread_unavailable") => "This thread cannot be shared.",
        Some("read_failed") => "Failed to read the shared thread.",
        Some("changed") => "The guest link changed while it was being created.",
        _ => return error.to_string(),
    };
    t(app, words, &[])
}

/// Draws the dialog while it is open. Call it once, from whatever is on screen with a thread.
pub fn build(app: &App) {
    let Some((thread, stage)) = &app.get::<Guests>().dialog else { return };
    let say = |words: &str| t(app, words, &[]);
    let about = "The guest sees the thread as you do, including command output and the agent's reasoning. Each message they send waits for you.";
    let creating = matches!(stage, Stage::Creating);
    let dialog = Dialog::new(KEY, say("Share with guest")).description(say(about));
    dialog.locked(creating).build(app, |dialog| {
        if let Stage::Created(url) = stage {
            let copied = is_copied(app, COPY);
            let link = url.text.clone();
            let copy = Button::new(say(if copied { "Copied" } else { "Copy" }))
                .key(COPY)
                .size(ButtonSize::Md)
                .lead(if copied { Icon::Check } else { Icon::Copy })
                .on_press(move |app, tx| copy_marked(app, tx, COPY, link.clone()))
                .build(app);
            let field = input(url, say("Guest link"), FieldSize::Md)
                .read_only(true)
                .on_edit_opt(|app: &mut App| match &mut app.get_mut::<Guests>().dialog {
                    Some((_, Stage::Created(url))) => Some(url),
                    _ => None,
                })
                .build(&app.kit);
            let done = Button::new(say("Done")).key("guest-done").primary();
            return dialog
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .items_center()
                        .child(field.grow(1.0).min_w(0.0))
                        .child(copy),
                )
                .action(done.on_press(|app, tx| t3_ui::close(app, tx, KEY)));
        }
        let note = if share(app, thread).is_some() {
            "A new link ends the current one."
        } else {
            "The link works once and expires in 24 hours."
        };
        let c = &app.colors;
        let failed = match stage {
            Stage::Failed(why) => {
                Some(text(why.clone()).font(font::SMALL).color(c.error).wrap().role("alert"))
            }
            _ => None,
        };
        let create_button = Button::new(say(if creating { "Creating..." } else { "Create link" }))
            .key("guest-create")
            .primary()
            .disabled(creating)
            .on_press(create);
        let dialog = dialog.child(text(say(note)).font(font::BODY).color(c.text_muted).wrap());
        failed.into_iter().fold(dialog, Dialog::child).cancel(say("Cancel")).action(create_button)
    });
}
