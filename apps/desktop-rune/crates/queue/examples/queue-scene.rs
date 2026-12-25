//! The queue and the stash over a plain text field standing in for the composer. `ctrl+s` stashes it.

use rune::{Cx, El, TextEdit, Tx, col, el};
use serde_json::json;
use t3_core::{App, Route, ThreadRef};
use t3_queue::{Composer, Draft, EndEdit};
use t3_store::fixtures::{self, Fixtures};

struct Field {
    edit: TextEdit,
    /// What was written before a queued message took the field.
    aside: Option<TextEdit>,
    thread: ThreadRef,
}

fn main() {
    t3_core::demo::run("Queue", (820.0, 620.0), setup, view);
}

fn setup(app: &mut App) {
    let dir = std::env::temp_dir().join(format!("queue-scene-{}", std::process::id()));
    t3_prefs::register_in(app, &dir);
    t3_ui::register(app);
    t3_store::register(app);
    let Fixtures { long, .. } = fixtures::fill(app);
    let ago = |minutes: i64| t3_prefs::now_ms() - minutes * 60_000;
    let file = |kind: &str, name: &str, mime: &str| json!({ "type": kind, "id": name, "name": name, "mimeType": mime, "sizeBytes": 4000 });
    let entry = |id: &str, minutes, prompt: &str, attachments: Vec<_>| json!({ "id": id, "createdAt": ago(minutes), "environment": long.environment, "prompt": prompt, "attachments": attachments });
    let stash = json!([
        entry(
            "one",
            4,
            "Rewrite the onboarding copy so a new person knows what a project is before they are asked to pick a folder",
            vec![]
        ),
        entry(
            "two",
            95,
            "Match this spacing in [settings.rs](src/settings.rs)",
            vec![file("image", "before.png", "image/png"), file("image", "after.png", "image/png")]
        ),
        entry("three", 3000, "", vec![file("file", "crash.log", "text/plain")]),
    ]);
    t3_prefs::ui_state::set(app, "queue.stash", &stash);
    t3_queue::register(app);
    app.route = Route::Thread(long.clone());
    app.insert(Field { edit: TextEdit::default(), aside: None, thread: long });
    let composer = Composer {
        current: |_| None,
        draft,
        clear,
        restore,
        open_edit,
        close_edit,
        leave_edit,
        at_start: |_, _| true,
    };
    t3_queue::connect_composer(app, composer);
}

fn draft(app: &mut App, _: &mut Tx, _: &ThreadRef) -> Result<Draft, String> {
    Ok(Draft { prompt: app.get::<Field>().edit.text.to_string(), ..Draft::default() })
}

fn clear(app: &mut App, tx: &mut Tx, _: &ThreadRef) {
    app.get_mut::<Field>().edit = TextEdit::default();
    tx.focus("composer", false);
}

fn restore(app: &mut App, tx: &mut Tx, _: &ThreadRef, draft: Draft) {
    app.get_mut::<Field>().edit = TextEdit::new(draft.prompt);
    tx.focus("composer", false);
}

fn open_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef, draft: Draft) {
    let field = app.get_mut::<Field>();
    field.aside = Some(std::mem::take(&mut field.edit));
    restore(app, tx, thread, draft);
}

fn close_edit(app: &mut App, _: &mut Tx, _: &ThreadRef, _: EndEdit) {
    let field = app.get_mut::<Field>();
    field.edit = field.aside.take().unwrap_or_default();
}

fn leave_edit(app: &mut App, tx: &mut Tx, thread: &ThreadRef) -> Option<bool> {
    close_edit(app, tx, thread, EndEdit::Cancelled);
    None
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let field = app.get::<Field>();
    let composer = t3_ui::text_area(&field.edit, "Message", 2, 8)
        .on_edit(|app: &mut App| &mut app.get_mut::<Field>().edit)
        .on_key_preview(t3_prefs::keys::on_key)
        .build(&app.kit)
        .key("composer");
    let queued = t3_queue::queued(app, cx, &field.thread);
    let stash = t3_queue::stash(app, cx, &field.thread);
    col().w_full().h_full().px(16.0).py(16.0).child(el().grow(1.0)).child(
        col()
            .w_full()
            .max_w(736.0)
            .self_center()
            .gap(8.0)
            .child(stash)
            .children(queued)
            .child(composer),
    )
}
