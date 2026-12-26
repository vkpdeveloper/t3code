//! The text generators of an environment, the dialog that adds one, and what uses it.

use rune::{Cursor, El, GrowthSpec, Key, ScrollSpec, TextEdit, Tx, col, el, row, text};
use t3_core::{App, EnvironmentId};
use t3_model_picker::ModelSelect;
use t3_prefs::server::{self, ServerSettings};
use t3_prefs::t;
use t3_prefs::types::ModelSelection;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Dialog, FieldSize, Icon, MenuItem, SettingsRow,
    SettingsSection, brand, busy_mark, close, confirm, font, icon, input, labelled, menu,
    search_input, switch,
};

use crate::fields::error_line;
use crate::generators::{
    self, Generators, MODELS, Model, PRESETS, Saved, Viewing, WIZARD, Wizard, connect, test,
    test_key, wizard,
};
use crate::page::environment_label;
use crate::secret::SecretInput;
use crate::wizard::{Step, steps};

pub fn view(app: &App, env: &EnvironmentId) -> El {
    dialog(app);
    models_dialog(app);
    let to = env.clone();
    let title = t!(app, "Add generator");
    let add = if rune::memo::layout_size("text-generators").is_some_and(|size| size[0] < 320.0) {
        Button::icon(Icon::Plus, title.clone()).tooltip(title)
    } else {
        Button::new(title).lead(Icon::Plus)
    }
    .key("text-generators-add")
    .kind(ButtonKind::GhostMuted)
    .size(ButtonSize::Sm)
    .on_press(move |app, tx| generators::edit(app, tx, &to, None));
    let all = generators::sorted(app, env);
    let mut rows: Vec<El> =
        all.into_iter().map(|(id, saved)| generator(app, env, id, saved)).collect();
    if rows.is_empty() {
        let words = "Add a model API to write thread titles, commit messages, and other short text \
                     without starting a coding agent.";
        let none = SettingsRow::new("text-generators-none", t!(app, "No text generators yet"));
        rows.push(none.description(t!(app, words)).build(app));
    }
    let section = SettingsSection::new(t!(app, "Text generators")).action(add.build(app));
    el().key("text-generators").w_full().child(section.rows(rows).build(app))
}

fn mark(app: &App, mark: Option<t3_ui::Brand>, size: f32) -> El {
    match mark {
        Some(mark) => brand(app, mark, size),
        None => icon(Icon::Server, size).color(app.colors.text_muted),
    }
}

fn generator(app: &App, env: &EnvironmentId, id: &str, saved: Saved) -> El {
    let name = saved.name(app);
    let url = saved.base_url();
    let url = url.split_once("://").map_or(url, |(_, rest)| rest);
    let off = if saved.is_on() { String::new() } else { t!(app, "Off · ") };
    let trigger =
        Button::icon(Icon::MoreVertical, t!(app, "More actions for {name}", name = &name))
            .key(format!("generator-{id}-more"))
            .size(ButtonSize::Sm)
            .kind(ButtonKind::GhostMuted)
            .build(app);
    let more = menu(app, &format!("generator-{id}-menu"), trigger, |menu| {
        let (to, own) = (env.clone(), id.to_owned());
        let edit = MenuItem::new(t!(app, "Edit"))
            .on_select(move |app, tx| generators::edit(app, tx, &to, Some(&own)));
        let (to, own) = (env.clone(), id.to_owned());
        let show = MenuItem::new(t!(app, "Show models"))
            .disabled(!saved.is_on())
            .on_select(move |app, tx| generators::show_models(app, tx, &to, &own));
        let (to, own, name) = (env.clone(), id.to_owned(), name.clone());
        let remove = MenuItem::new(t!(app, "Remove"))
            .danger()
            .on_select(move |app, tx| ask_remove(app, tx, &to, &own, &name));
        menu.item(edit).item(show).item(remove)
    });
    let (to, own) = (env.clone(), id.to_owned());
    let label = t!(app, "Enable {name}", name = &name);
    let on = switch(app, format!("generator-{id}-on"), label, saved.is_on(), move |app, on, tx| {
        generators::set_on(app, tx, &to, &own, on);
    });
    SettingsRow::new(format!("generator-{id}"), name)
        .description(format!("{off}{url}"))
        .after_title(mark(app, saved.mark(), 14.0))
        .control(row().gap(8.0).items_center().child(more).child(on))
        .build(app)
}

fn ask_remove(app: &mut App, tx: &mut Tx, env: &EnvironmentId, id: &str, name: &str) {
    let words = "This deletes the API key stored on {environmentLabel}. Anything set to use this \
                 generator falls back to the text generation model.";
    let label = environment_label(app, env);
    let (to, id) = (env.clone(), id.to_owned());
    let question = Confirm::new(t!(app, "Remove {name}?", name = name))
        .body(t!(app, words, environmentLabel = label))
        .action(t!(app, "Remove"))
        .danger()
        .on_confirm(move |app, tx| generators::remove(app, tx, &to, &id));
    confirm(app, tx, question);
}

fn dialog(app: &App) {
    let Some(now) = &app.get::<Generators>().wizard else { return };
    let title = match &now.editing {
        Some(saved) => t!(app, "Edit {name}", name = Saved(saved).name(app)),
        None => t!(app, "Add a text generator"),
    };
    let words = "Writes thread titles, commit messages, and other short text without starting a \
                 coding agent. Your API key is stored on this environment.";
    Dialog::new(WIZARD, title).description(t!(app, words)).width(576.0).build(app, |dialog| {
        let step = |label: &str, disabled| Step { label: t!(app, label), summary: None, disabled };
        let all = vec![step("Connect", false), step("Use it", !now.is_connected)];
        let at = usize::from(now.is_connected);
        let dialog = dialog.child(steps(app, WIZARD, all, at, |app, tx, index| {
            if index == 0 {
                back(app, tx);
            }
        }));
        if now.is_connected { use_it(app, dialog, now) } else { ask(app, dialog, now) }
    });
}

fn back(app: &mut App, tx: &mut Tx) {
    if let Some(wizard) = wizard(app) {
        wizard.is_connected = false;
    }
    tx.animated();
}

/// Edits a field of the open dialog; one that has just closed takes the edit nowhere.
fn field(app: &mut App, pick: fn(&mut Wizard) -> &mut TextEdit) -> &mut TextEdit {
    let state = app.get_mut::<Generators>();
    let wizard = state.wizard.as_mut().expect("the dialog is never taken away, only replaced");
    wizard.problem = None;
    pick(wizard)
}

fn ask(app: &App, mut dialog: Dialog, now: &Wizard) -> Dialog {
    if now.editing.is_none() {
        let mut tiles = row().w_full().gap(8.0);
        for (index, preset) in PRESETS.iter().enumerate() {
            let label = if preset.id == "custom" { "Custom" } else { preset.label };
            let art = mark(app, preset.mark, 20.0);
            tiles = tiles.child(tile(app, index, t!(app, label), art, now.preset == index));
        }
        let title = t!(app, "Service");
        dialog =
            dialog.child(labelled(app, title.clone(), tiles.role("radiogroup").label(title), None));
    }
    if now.asks_address() {
        let title = t!(app, "Base URL");
        let url = input(&now.base_url, title.clone(), FieldSize::Md)
            .placeholder("http://localhost:11434/v1")
            .disabled(now.checking)
            .on_edit(|app: &mut App| field(app, |wizard| &mut wizard.base_url))
            .on_submit(connect)
            .build(&app.kit)
            .key("generator-url");
        dialog = dialog.child(labelled(app, title, url, None));
    }
    let title = if now.needs_key() { t!(app, "API key") } else { t!(app, "API key (optional)") };
    let key = SecretInput {
        key: format!("generator-key-{}", now.preset),
        label: t!(app, "API key"),
        env: &now.env,
        placeholder: String::new(),
    };
    let key = key.build(
        app,
        &now.key,
        |app: &mut App| &mut wizard(app).expect("the dialog is never taken away").key,
        None,
    );
    let hint = match &now.editing {
        Some(saved) => Saved(saved).name(app),
        None if PRESETS[now.preset].id == "custom" => t!(app, "e.g. My local model"),
        None => PRESETS[now.preset].label.to_owned(),
    };
    let label = t!(app, "Name (optional)");
    let name = input(&now.label, label.clone(), FieldSize::Md)
        .placeholder(hint)
        .disabled(now.checking)
        .on_edit(|app: &mut App| field(app, |wizard| &mut wizard.label))
        .on_submit(connect)
        .build(&app.kit)
        .key("generator-name");
    let gone = now.is_gone(app);
    let problem = if gone {
        Some(t!(app, "This text generator no longer exists."))
    } else {
        now.problem.clone()
    };
    if let Some(problem) = problem {
        dialog = dialog
            .child(labelled(app, title, key, None))
            .child(labelled(app, label, name, None))
            .child(error_line(app, problem));
    } else {
        dialog =
            dialog.child(labelled(app, title, key, None)).child(labelled(app, label, name, None));
    }
    let words = match (now.checking, &now.editing) {
        (true, _) => t!(app, "Connecting"),
        (_, Some(_)) => t!(app, "Save and continue"),
        _ => t!(app, "Connect"),
    };
    let go = Button::new(words)
        .key("generator-connect")
        .primary()
        .disabled(!now.is_ready() || now.checking || gone)
        .on_press(connect);
    dialog.cancel(t!(app, "Cancel")).action(go)
}

fn tile(app: &App, index: usize, label: String, art: El, selected: bool) -> El {
    let c = &app.colors;
    let (fill, line, ink) = if selected {
        (c.accent_soft(), c.accent, c.text_strong)
    } else {
        (c.canvas, c.hairline, c.text_muted)
    };
    col()
        .key(format!("generator-service-{index}"))
        .grow(1.0)
        .w(0.0)
        .py(12.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .fill(fill)
        .border(1.0, line)
        .hover_fill(if selected { fill } else { c.hover() })
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .role("radio")
        .label(label.clone())
        .a11y_selected(selected)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let Some(wizard) = wizard(app).filter(|wizard| !wizard.checking) else { return };
            wizard.preset = index;
            wizard.problem = None;
            let asks = wizard.asks_address();
            tx.focus(
                if asks { "generator-url".into() } else { format!("generator-key-{index}") },
                true,
            );
            tx.animated();
        })
        .child(art)
        .child(text(label).font(font::ROW).color(ink))
}

type Read = fn(&ServerSettings) -> Option<&ModelSelection>;
type Write = fn(&mut ServerSettings, ModelSelection);

struct Task {
    key: &'static str,
    label: &'static str,
    own: Read,
    set: Write,
}

const TASKS: [Task; 3] = [
    Task {
        key: "titles",
        label: "Thread titles and other generated text",
        own: |settings| Some(&settings.text_generation_model_selection),
        set: |settings, picked| settings.text_generation_model_selection = picked,
    },
    Task {
        key: "commits",
        label: "Commit messages, pull requests, and branch names",
        own: |settings| settings.source_control_writer_model_selection.as_ref(),
        set: |settings, picked| settings.source_control_writer_model_selection = Some(picked),
    },
    Task {
        key: "voice",
        label: "Voice transcript cleanup",
        own: |settings| settings.speech_post_processing_model_selection.as_ref(),
        set: |settings, picked| settings.speech_post_processing_model_selection = Some(picked),
    },
];

fn use_it(app: &App, dialog: Dialog, now: &Wizard) -> Dialog {
    let words = "{count, plural, one {{name} is connected and lists {count} model. Switch any of \
                 these to it, or keep what they use now.} other {{name} is connected and lists \
                 {count} models. Switch any of these to it, or keep what they use now.}}";
    let words = t!(app, words, count = now.models, name = now.name(app));
    let words = text(words).font(font::ROW).color(app.colors.text_muted).wrap();
    let tasks = TASKS.iter().map(|task| task_row(app, now, task));
    let back =
        Button::new(t!(app, "Back")).key("generator-back").kind(ButtonKind::Ghost).on_press(back);
    let done = Button::new(t!(app, "Done"))
        .key("generator-done")
        .primary()
        .autofocus()
        .on_press(|app, tx| close(app, tx, WIZARD));
    dialog
        .child(words.w_full())
        .child(col().w_full().gap(16.0).children(tasks))
        .footer_lead(back.build(app))
        .action(done)
}

/// What a text task uses, saved as it changes.
fn task_row(app: &App, now: &Wizard, task: &'static Task) -> El {
    let c = &app.colors;
    let settings = server::settings(app, &now.env);
    let own = (task.own)(settings);
    let selection = own.unwrap_or(&settings.text_generation_model_selection);
    let key = test_key(&selection.instance_id, &selection.model);
    let tested = now.tests.get(&key);
    let muted = |words: String| text(words).font(font::SMALL).color(c.text_muted).wrap();
    let note = match tested {
        Some(Some(Err(why))) => Some(error_line(app, why.clone())),
        Some(Some(Ok(()))) => {
            let (instance, slug) = (&selection.instance_id, &selection.model);
            let model = server::model_name(app, &now.env, instance, slug);
            Some(muted(t!(app, "{model} answered. It works.", model = model)))
        }
        _ => own.is_none().then(|| muted(t!(app, "Follows the text generation model"))),
    };
    let env = now.env.clone();
    let picker = ModelSelect::new(format!("generator-task-{}", task.key), now.env.to_string())
        .current(Some(selection))
        .for_text()
        .on_change(move |app, tx, picked| {
            server::update(app, tx, &env, |settings| (task.set)(settings, picked));
        })
        .build(app);
    // Only a text generator can be tried cheaply; an agent starts a whole session.
    let can_test = settings.text_generators.contains_key(&selection.instance_id);
    let (id, model) = (selection.instance_id.clone(), selection.model.clone());
    let testing = matches!(tested, Some(None));
    let try_it = can_test.then(|| {
        Button::new(t!(app, "Test"))
            .key(format!("generator-test-{}", task.key))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::Outline)
            .disabled(testing)
            .busy(testing)
            .on_press(move |app, _| test(app, &id, &model))
            .build(app)
    });
    let words = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(t!(app, task.label)).font(font::ROW).color(c.text).wrap())
        .children(note);
    row()
        .key(format!("generator-row-{}", task.key))
        .w_full()
        .gap(8.0)
        .items_center()
        .child(words)
        .child(picker)
        .children(try_it)
}

fn models_dialog(app: &App) {
    let Some(now) = &app.get::<Generators>().viewing else { return };
    let saved = generators::saved(app, &now.env).get(&now.id);
    let name = saved.map_or_else(|| now.id.clone(), |saved| Saved(saved).name(app));
    let available = "{count, plural, one {{count} model available. Pick one in a text generation \
                     model picker.} other {{count} models available. Pick one in a text generation \
                     model picker.}}";
    let words = match &now.models {
        None => t!(app, "Loading the model list."),
        Some(Err(_)) => t!(app, "The model list couldn't load."),
        Some(Ok(models)) => t!(app, available, count = models.len()),
    };
    let title = t!(app, "{name} models", name = name);
    Dialog::new(MODELS, title).description(words).width(448.0).build(app, |mut dialog| {
        dialog = match &now.models {
            None => {
                dialog.child(row().w_full().py(12.0).justify_center().child(busy_mark(app, 16.0)))
            }
            Some(Err(why)) => dialog.child(error_line(app, why.clone())),
            Some(Ok(models)) => list(app, dialog, now, models),
        };
        let refresh = Button::new(t!(app, "Refresh"))
            .key("generator-models-refresh")
            .kind(ButtonKind::Outline)
            .lead(Icon::RefreshCw)
            .disabled(now.refreshing || now.models.is_none())
            .on_press(|app, _| generators::load_models(app, true));
        let done = Button::new(t!(app, "Done"))
            .key("generator-models-done")
            .primary()
            .on_press(|app, tx| close(app, tx, MODELS));
        dialog.action(refresh).action(done)
    });
}

fn viewing(app: &mut App) -> Option<&mut Viewing> {
    app.get_mut::<Generators>().viewing.as_mut()
}

fn list(app: &App, mut dialog: Dialog, now: &Viewing, models: &[Model]) -> Dialog {
    let c = &app.colors;
    if models.len() > 8 {
        let search = search_input(&now.filter, t!(app, "Search models"), FieldSize::Md)
            .autofocus()
            .on_edit(|app: &mut App| &mut viewing(app).expect("set while it is open").filter)
            .on_key(|app: &mut App, key, _: &mut Tx| {
                let typed = viewing(app).filter(|now| !now.filter.text.is_empty());
                let Some(now) = typed.filter(|_| key.key == Key::Escape) else { return false };
                now.filter = TextEdit::default();
                true
            })
            .build(&app.kit)
            .key("generator-models-filter");
        dialog = dialog.child(search);
    }
    let needle = now.filter.text.trim().to_lowercase();
    let matches = |model: &&Model| {
        [&model.id, &model.name].iter().any(|text| text.to_lowercase().contains(&needle))
    };
    let shown: Vec<Model> = models.iter().filter(matches).cloned().collect();
    let body = if shown.is_empty() {
        let words = text(t!(app, "No models match.")).font(font::ROW).color(c.text_muted);
        el().px(12.0).py(8.0).child(words)
    } else {
        let shown = std::rc::Rc::new(shown);
        let keyed = shown.clone();
        col().key("generator-model-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
            shown.len(),
            44.0,
            move |_: &App, index| {
                keyed.get(index).map_or(String::new(), |model| model.id.clone()).into()
            },
            move |app: &App, index| shown.get(index).map_or_else(el, |model| model_row(app, model)),
        )
    };
    let body = col()
        .key("generator-models")
        .w_full()
        .max_h(320.0)
        .scroll(ScrollSpec::default())
        .radius(8.0)
        .border(1.0, c.hairline)
        .child(body);
    dialog.child(body)
}

fn model_row(app: &App, model: &Model) -> El {
    let c = &app.colors;
    let id = (model.name != model.id)
        .then(|| text(model.id.as_str()).font(font::MONO).color(c.text_muted).truncate());
    col()
        .w_full()
        .min_h(36.0)
        .px(12.0)
        .py(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(text(model.name.as_str()).font(font::ROW).color(c.text).truncate())
        .children(id)
}
