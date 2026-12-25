//! The dialog that adds and edits a script.

use rune::{
    Chord, ChordKey, ChordMod, El, Key, KeyEvent, KeyPlatform, TextEdit, Tx, col, row, text,
};
use t3_core::{App, EnvironmentId};
use t3_prefs::{keys, t};
use t3_store::{Id, ProjectScript, ScriptIcon};
use t3_ui::{
    Button, ButtonKind, Confirm, Dialog, FieldSize, Popover, Toast, Toggle, confirm, font, input,
    labelled, text_area, toast,
};

use super::{glyph, model, save};
use crate::Header;

const DIALOG: &str = "script-editor";
const ICONS: &str = "script-icon";
const SHORTCUT: &str = "script-keybinding";

const CHOICES: [(ScriptIcon, &str); 6] = [
    (ScriptIcon::Play, "Play"),
    (ScriptIcon::Test, "Test"),
    (ScriptIcon::Lint, "Lint"),
    (ScriptIcon::Configure, "Configure"),
    (ScriptIcon::Build, "Build"),
    (ScriptIcon::Debug, "Debug"),
];

pub struct Editor {
    environment: EnvironmentId,
    project: Id,
    /// None while adding.
    id: Option<Id>,
    icon: ScriptIcon,
    name: TextEdit,
    command: TextEdit,
    preview: TextEdit,
    chord: Option<Chord>,
    on_setup: bool,
    wait: bool,
    on_settle: bool,
    stop_on_settle: bool,
    open_preview: bool,
    /// Errors show from the first try to save on.
    tried: bool,
}

pub fn register(app: &mut App) {
    // The keys being recorded must not also do what they do now.
    keys::suspend(app, |_, tx| tx.focus_within(SHORTCUT));
}

fn state(app: &mut App) -> Option<&mut Editor> {
    app.get_mut::<Header>().scripts.editor.as_mut()
}

pub fn open(
    app: &mut App,
    tx: &mut Tx,
    environment: &EnvironmentId,
    project: &Id,
    script: Option<&ProjectScript>,
) {
    let chord = script.and_then(|script| save::binding(app, &super::command(script)));
    let blank = ProjectScript::default();
    let from = script.unwrap_or(&blank);
    let preview = from.preview_url.clone().unwrap_or_default();
    app.get_mut::<Header>().scripts.editor = Some(Editor {
        environment: environment.clone(),
        project: project.clone(),
        id: script.map(|script| script.id.clone()),
        icon: from.icon,
        name: TextEdit::new(from.name.clone()),
        command: TextEdit::new(from.command.clone()),
        preview: TextEdit::new(preview),
        chord: chord.map(|binding| binding.chord),
        on_setup: from.run_on_worktree_create,
        wait: from.in_background == Some(false),
        on_settle: from.run_on_settle == Some(true),
        stop_on_settle: from.stop_on_settle == Some(true),
        open_preview: from.auto_open_preview == Some(true),
        tried: false,
    });
    t3_ui::open(app, tx, DIALOG);
}

impl Editor {
    fn script(&self, id: Id) -> Option<ProjectScript> {
        let (name, command) = (self.name.text.trim(), self.command.text.trim());
        if name.is_empty() || command.is_empty() {
            return None;
        }
        let preview = Some(self.preview.text.trim()).filter(|url| !url.is_empty());
        Some(ProjectScript {
            id,
            name: name.into(),
            command: command.into(),
            icon: self.icon,
            run_on_worktree_create: self.on_setup,
            run_on_settle: self.on_settle.then_some(true),
            stop_on_settle: self.stop_on_settle.then_some(true),
            in_background: (self.on_setup && self.wait).then_some(false),
            preview_url: preview.map(str::to_owned),
            auto_open_preview: preview.map(|_| self.open_preview),
        })
    }
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(editor) = &app.get::<Header>().scripts.editor else { return };
    let (environment, project) = (editor.environment.clone(), editor.project.clone());
    let id = editor.id.clone().unwrap_or_else(|| {
        model::next_id(&editor.name.text, &model::ids_in_use(app, &environment))
    });
    let (script, chord) = (editor.script(id), editor.chord);
    let Some(script) = script else {
        if let Some(editor) = state(app) {
            editor.tried = true;
        }
        return;
    };
    t3_ui::close(app, tx, DIALOG);
    save::save(app, tx, &environment, &project, script, chord);
}

fn delete(app: &mut App, tx: &mut Tx) {
    let Some(editor) = &app.get::<Header>().scripts.editor else { return };
    let Some(id) = editor.id.clone() else { return };
    let (environment, project) = (editor.environment.clone(), editor.project.clone());
    let name = editor.name.text.trim().to_owned();
    let question =
        Confirm::new(t3_prefs::t!(app, "Delete action \"{name}\"?", name = name.clone()))
            .body(t(app, "This action cannot be undone.", &[]))
            .action(t(app, "Delete action", &[]))
            .danger();
    let question = question.on_confirm(move |app, tx| {
        save::delete(app, tx, &environment, &project, &id);
        let done = t3_prefs::t!(app, "Deleted action \"{name}\"", name = name.clone());
        toast(app, tx, Toast::success(done));
    });
    // A question over an open dialog cannot be pressed, so the editor steps aside and comes back.
    t3_ui::close(app, tx, DIALOG);
    confirm(app, tx, question.on_cancel(|app, tx| t3_ui::open(app, tx, DIALOG)));
}

pub fn dialog(app: &App) {
    let Some(editor) = &app.get::<Header>().scripts.editor else { return };
    let say = |text: &str| t(app, text, &[]);
    let adding = editor.id.is_none();
    let about = "Actions are project-scoped commands you can run from the top bar or keybindings.";
    let dialog = Dialog::new(DIALOG, say(if adding { "Add Action" } else { "Edit Action" }));
    dialog.description(say(about)).width(512.0).build(app, |dialog| {
        let delete = (!adding).then(|| {
            Button::new(say("Delete"))
                .key("script-delete")
                .kind(ButtonKind::GhostDanger)
                .on_press(delete)
                .build(app)
        });
        let dialog = dialog
            .child(name_row(app, editor))
            .child(shortcut_field(app, editor))
            .child(command_field(app, editor))
            .child(preview_field(app, editor))
            .child(switches(app, editor))
            .cancel(say("Cancel"))
            .action(
                Button::new(say(if adding { "Save action" } else { "Save changes" }))
                    .key("script-save")
                    .primary()
                    .on_press(submit),
            );
        match delete {
            Some(delete) => dialog.footer_lead(delete),
            None => dialog,
        }
    });
}

fn name_row(app: &App, editor: &Editor) -> El {
    let say = |text: &str| t(app, text, &[]);
    let trigger =
        Button::icon(glyph(editor.icon), say("Choose icon")).kind(ButtonKind::Outline).build(app);
    let icons =
        Popover::new(ICONS).label(say("Choose icon")).padding(8.0).build(app, trigger, || {
            let tile = |(choice, label): (ScriptIcon, &str)| {
                Button::icon(glyph(choice), say(label))
                    .key(choice.as_str())
                    .kind(ButtonKind::GhostMuted)
                    .pressed(choice == editor.icon)
                    .on_press(move |app, tx| {
                        if let Some(editor) = state(app) {
                            editor.icon = choice;
                        }
                        t3_ui::close(app, tx, ICONS);
                    })
                    .build(app)
            };
            row().gap(4.0).children(CHOICES.map(tile))
        });
    let missing = editor.tried && editor.name.text.trim().is_empty();
    let field = input(&editor.name, say("Name"), FieldSize::Md)
        .placeholder(say("Test"))
        .invalid(missing)
        .autofocus()
        .on_edit_opt(|app: &mut App| state(app).map(|editor| &mut editor.name))
        .on_submit(submit)
        .build(&app.kit);
    let field = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .child(icons)
        .child(col().grow(1.0).w(0.0).child(field));
    let error = missing.then(|| say("Name is required."));
    labelled(app, say("Name"), field, error.as_deref())
}

fn command_field(app: &App, editor: &Editor) -> El {
    let missing = editor.tried && editor.command.text.trim().is_empty();
    let field = text_area(&editor.command, t(app, "Command", &[]), 2, 6)
        .placeholder("bun test")
        .invalid(missing)
        .on_edit_opt(|app: &mut App| state(app).map(|editor| &mut editor.command))
        .build(&app.kit);
    let error = missing.then(|| t(app, "Command is required.", &[]));
    labelled(app, t(app, "Command", &[]), field, error.as_deref())
}

fn preview_field(app: &App, editor: &Editor) -> El {
    let label = t(app, "Preview URL (optional)", &[]);
    let field = input(&editor.preview, label.clone(), FieldSize::Md)
        .placeholder("http://localhost:5173")
        .on_edit_opt(|app: &mut App| state(app).map(|editor| &mut editor.preview))
        .on_submit(submit)
        .build(&app.kit);
    let hint = "Open this URL in the in-app preview when this action runs.";
    col().w_full().gap(6.0).child(labelled(app, label, field, None)).child(note(app, hint))
}

fn note(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::SMALL).color(app.colors.text_muted).wrap()
}

/// What a key press does to the shortcut being recorded.
#[derive(Debug, PartialEq)]
enum Recording {
    Keep(Chord),
    Clear,
    /// Tab, Escape and typing keep their usual meaning.
    Pass,
}

fn record(chord: Chord, bare: bool) -> Recording {
    let function = matches!(chord.key(), ChordKey::Function(_));
    match chord.key() {
        ChordKey::Tab | ChordKey::Escape if bare => Recording::Pass,
        ChordKey::Backspace | ChordKey::Delete if bare => Recording::Clear,
        _ if bare && !function => Recording::Pass,
        _ => Recording::Keep(chord),
    }
}

fn shortcut_field(app: &App, editor: &Editor) -> El {
    let c = &app.colors;
    let label = t(app, "Keybinding", &[]);
    let shown = editor.chord.map(|chord| chord.label_on(KeyPlatform::current()));
    let words = match &shown {
        Some(keys) => text(keys.clone()).color(c.text),
        None => text(t(app, "Press shortcut", &[])).color(c.text_faint),
    };
    let field = row()
        .key(SHORTCUT)
        .w_full()
        .h(32.0)
        .px(11.0)
        .items_center()
        .radius(8.0)
        .fill(c.raised)
        .border(1.0, c.overlay_border)
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .role("textbox")
        .label(label.clone())
        .a11y_value(shown.unwrap_or_default())
        .child(words.font(font::BODY))
        .on_key(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let Some(chord) = keys::recorded(event, tx) else { return false };
            let held = [ChordMod::Primary, ChordMod::Ctrl, ChordMod::Alt, ChordMod::Super];
            let bare = !held.into_iter().any(|modifier| chord.has(modifier));
            let next = match record(chord, bare) {
                Recording::Keep(chord) => Some(chord),
                Recording::Clear => None,
                // A letter alone cannot be a shortcut, and must not reach the dialog either.
                Recording::Pass => return !matches!(event.key, Key::Tab | Key::Escape),
            };
            if let Some(editor) = state(app) {
                editor.chord = next;
            }
            true
        });
    let hint = "Press a shortcut. Use Backspace to clear. Shortcuts are environment-wide. \
                Projects using the same action share its shortcut.";
    col().w_full().gap(6.0).child(labelled(app, label, field, None)).child(note(app, hint))
}

fn switches(app: &App, editor: &Editor) -> El {
    let switch = |key: &str, label: &str, on: bool, set: fn(&mut Editor, bool)| {
        let label = t(app, label, &[]);
        let toggle = Toggle::new(key, label.clone(), on).on_change(move |app, on, _| {
            if let Some(editor) = state(app) {
                set(editor, on);
            }
        });
        let words = text(label).font(font::ROW).color(app.colors.text).wrap().grow(1.0).w(0.0);
        row().w_full().gap(12.0).items_center().child(words).child(toggle.switch(app))
    };
    let setup = switch(
        "on-setup",
        "Run automatically on worktree creation",
        editor.on_setup,
        |editor, on| editor.on_setup = on,
    );
    let wait = editor.on_setup.then(|| {
        switch(
            "wait",
            "Wait for it to finish before the agent starts",
            editor.wait,
            |editor, on| editor.wait = on,
        )
        .pl(16.0)
    });
    let settle = switch(
        "on-settle",
        "Run in the thread's worktree when the thread settles",
        editor.on_settle,
        |editor, on| editor.on_settle = on,
    );
    let stop = switch(
        "stop-on-settle",
        "Stop this action when the thread settles",
        editor.stop_on_settle,
        |editor, on| editor.stop_on_settle = on,
    );
    let preview = (!editor.preview.text.trim().is_empty()).then(|| {
        switch(
            "open-preview",
            "Open preview automatically when this action runs",
            editor.open_preview,
            |editor, on| editor.open_preview = on,
        )
    });
    col().w_full().gap(12.0).child(setup).children(wait).child(settle).child(stop).children(preview)
}
