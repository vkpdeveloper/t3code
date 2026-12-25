//! The editor for one custom model.

use rune::{El, Key, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::server::{ModelOptionDescriptor, ProviderModel};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Select, SelectOption, Toggle, font, input,
};

use crate::custom_model::{Choice, Draft, Opt, Preset, choice_label, preset_label, presets};
use crate::fields::error_line;
use crate::instances::Target;
use crate::models::options;
use crate::models_view::{close_editor, draft, save_draft};

fn add_option(app: &mut App, target: &Target, preset: Option<&'static Preset>) {
    let mut option = Opt {
        key: 0,
        is_toggle: false,
        id: TextEdit::default(),
        label: TextEdit::default(),
        description: None,
        on: None,
        choices: Vec::new(),
    };
    if let Some(preset) = preset {
        fill(app, target, &mut option, preset);
    }
    let draft = draft(app, target);
    draft.error = None;
    option.key = draft.key();
    draft.options.push(option);
}

fn fill(app: &mut App, target: &Target, option: &mut Opt, preset: &'static Preset) {
    option.id = TextEdit::new(preset.id);
    option.label = TextEdit::new(preset_label(app, preset));
    option.is_toggle = preset.choices.is_empty();
    option.description = None;
    option.on = None;
    let labels: Vec<String> =
        preset.choices.iter().map(|(_, label)| choice_label(app, preset, label)).collect();
    let draft = draft(app, target);
    let choices = preset.choices.iter().zip(labels).map(|((id, _), label)| Choice {
        key: draft.key(),
        id: TextEdit::new(*id),
        label: TextEdit::new(label),
        description: None,
        is_default: *id == preset.default,
    });
    option.choices = choices.collect();
}

pub fn view(
    app: &App,
    target: &Target,
    driver: &str,
    draft_now: &Draft,
    built_in: &[&ProviderModel],
) -> El {
    let c = &app.colors;
    let muted = |words: String| text(words).font(font::SMALL).color(c.text_muted);
    let (to, on_return) = (target.clone(), target.clone());
    let name = input(&draft_now.name, t!(app, "Display name"), FieldSize::Sm)
        .placeholder(draft_now.slug.as_str())
        .autofocus()
        .on_edit(move |app: &mut App| &mut draft(app, &to).name)
        .on_submit(move |app: &mut App, tx: &mut Tx| save_draft(app, tx, &on_return))
        .build(&app.kit)
        .key(target.key("custom-name"));
    let name = col()
        .w_full()
        .gap(4.0)
        .child(muted(t!(app, "Display name")))
        .child(el().w_full().max_w(288.0).child(name));

    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .justify_between()
        .child(muted(t!(app, "Options shown in the composer")))
        .children(copy_from(app, target, driver, built_in));
    let mut all = col().w_full().gap(8.0).child(head);
    if draft_now.options.is_empty() {
        let words = "No custom options. The composer uses the provider's default options.";
        all = all.child(muted(t!(app, words)).wrap());
    }
    for (index, option) in draft_now.options.iter().enumerate() {
        all = all.child(option_card(app, target, driver, index, option));
    }
    let unused = presets(driver)
        .iter()
        .filter(|preset| !draft_now.options.iter().any(|option| option.id.text == preset.id));
    let mut adds = row().w_full().gap(4.0).flex_wrap();
    let add = |key: String, label: String| {
        let key = target.key(&format!("custom-add-{key}"));
        Button::new(label)
            .key(key)
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .lead(Icon::Plus)
    };
    for preset in unused {
        let to = target.clone();
        let button = add(preset.id.to_owned(), preset_label(app, preset))
            .on_press(move |app, _| add_option(app, &to, Some(preset)));
        adds = adds.child(button.build(app));
    }
    let to = target.clone();
    let own = add("own".into(), t!(app, "Custom option"))
        .on_press(move |app, _| add_option(app, &to, None));
    all = all.child(adds.child(own.build(app)));

    let to = target.clone();
    let save = Button::new(t_in(app, "verb", "Save", &[]))
        .key(target.key("custom-save"))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::Outline)
        .on_press(move |app, tx| save_draft(app, tx, &to));
    let to = target.clone();
    let cancel = Button::new(t!(app, "Cancel"))
        .key(target.key("custom-cancel"))
        .size(ButtonSize::Sm)
        .kind(ButtonKind::Ghost)
        .on_press(move |app, tx| close_editor(app, tx, &to));
    let to = target.clone();
    col()
        .key(target.key("custom-editor"))
        .w_full()
        .my(4.0)
        .padding(12.0)
        .gap(12.0)
        .radius(6.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .on_key(move |app: &mut App, key, tx: &mut Tx| {
            let leaves = key.key == Key::Escape;
            if leaves {
                close_editor(app, tx, &to);
            }
            leaves
        })
        .child(name)
        .child(all)
        .children(draft_now.error.clone().map(|error| error_line(app, error)))
        .child(row().gap(8.0).child(save.build(app)).child(cancel.build(app)))
}

fn copy_from(app: &App, target: &Target, driver: &str, built_in: &[&ProviderModel]) -> Option<El> {
    let models: Vec<ProviderModel> =
        built_in.iter().filter(|model| !options(model).is_empty()).map(|&it| it.clone()).collect();
    if models.is_empty() {
        return None;
    }
    let items = models.iter().map(|model| SelectOption::new(&model.slug, &model.name));
    // Claude's context sizes need a suffix on the model's name, which an added model does not have.
    let is_claude = driver == "claudeAgent";
    let to = target.clone();
    let select =
        Select::new(target.key("custom-copy"), t!(app, "Copy options from a built-in model"))
            .items(items)
            .placeholder(t!(app, "Copy from…"))
            .size(FieldSize::Compact)
            .width(176.0)
            .on_change(move |app, picked, _| {
                let Some(model) = models.iter().find(|model| model.slug == picked) else { return };
                let mut copied = options(model).to_vec();
                copied.retain(|option| !(is_claude && id_of(option) == "contextWindow"));
                let draft = draft(app, &to);
                draft.error = None;
                draft.take(&copied);
            });
    Some(select.build(app))
}

fn id_of(option: &ModelOptionDescriptor) -> &str {
    match option {
        ModelOptionDescriptor::Select { id, .. } | ModelOptionDescriptor::Boolean { id, .. } => id,
    }
}

/// What an edit of something that was just removed writes into.
fn spare(app: &mut App) -> &mut TextEdit {
    app.get_mut::<crate::models_view::Models>().spare()
}

/// A small text field of the draft that saves the whole draft on Return.
fn small_field(
    app: &App,
    target: &Target,
    (key, label): (String, String),
    edit: &TextEdit,
    placeholder: String,
    is_mono: bool,
    find: impl Fn(&mut Draft) -> Option<&mut TextEdit> + 'static,
) -> El {
    let (to, on_return) = (target.clone(), target.clone());
    let field = input(edit, label, FieldSize::Compact)
        .placeholder(placeholder)
        .on_edit(move |app: &mut App| {
            if find(draft(app, &to)).is_none() {
                return spare(app);
            }
            find(draft(app, &to)).expect("found above")
        })
        .on_submit(move |app: &mut App, tx: &mut Tx| save_draft(app, tx, &on_return));
    let field = if is_mono { field.text_style(font::MONO) } else { field };
    field.build(&app.kit).key(target.key(&key))
}

/// Tells the compiler that the text lives as long as the draft it is in.
fn as_find<F: Fn(&mut Draft) -> Option<&mut TextEdit>>(find: F) -> F {
    find
}

fn option_card(app: &App, target: &Target, driver: &str, index: usize, option: &Opt) -> El {
    let c = &app.colors;
    let key = option.key;
    let part = |name: &str| format!("custom-{key}-{name}");
    let known = presets(driver);
    let preset = known.iter().find(|preset| preset.id == option.id.text);
    let ids = (!known.is_empty()).then(|| {
        let to = target.clone();
        let items = known.iter().map(|preset| {
            SelectOption::new(preset.id, preset.id).detail(preset_label(app, preset))
        });
        Select::new(target.key(&part("preset")), t!(app, "Option id"))
            .items(items)
            .option("", t!(app, "Custom…"))
            .current(preset.map_or("", |preset| preset.id))
            .size(FieldSize::Compact)
            .width(152.0)
            .on_change(move |app, picked, _| choose_preset(app, &to, key, known, picked))
            .build(app)
    });
    let id = preset.is_none().then(|| {
        let label = t!(app, "Option id");
        let hint = "optionId".to_owned();
        let find = as_find(move |draft| Some(&mut draft.option(key)?.id));
        let field = small_field(app, target, (part("id"), label), &option.id, hint, true, find);
        el().w(136.0).child(field)
    });
    let find = as_find(move |draft| Some(&mut draft.option(key)?.label));
    let hint = t_in(app, "noun, display name", "Label", &[]);
    let name = t!(app, "Option label");
    let label = small_field(app, target, (part("label"), name), &option.label, hint, false, find);
    let to = target.clone();
    let kind = Select::new(target.key(&part("type")), t!(app, "Option type"))
        .option("select", t!(app, "Choices"))
        .option("boolean", t_in(app, "noun, on/off option type", "Toggle", &[]))
        .current(if option.is_toggle { "boolean" } else { "select" })
        .size(FieldSize::Compact)
        .width(96.0)
        .on_change(move |app, picked, _| {
            if let Some(option) = draft(app, &to).option(key) {
                option.is_toggle = picked == "boolean";
            }
        });
    let to = target.clone();
    let number = index + 1;
    let remove = Button::icon(Icon::X, t!(app, "Remove option {number}", number = number))
        .key(target.key(&part("remove")))
        .size(ButtonSize::Micro)
        .kind(ButtonKind::GhostMuted)
        .on_press(move |app, _| {
            let draft = draft(app, &to);
            draft.error = None;
            draft.options.retain(|option| option.key != key);
        });
    let title = text(t!(app, "Option {number}", number = number));
    let head = row()
        .w_full()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(title.font(font::TINY).color(c.text_muted).w(52.0))
        .children(ids)
        .children(id)
        .child(el().grow(1.0).min_w(96.0).w(0.0).child(label))
        .child(kind.build(app))
        .child(remove.build(app));
    let choices = (!option.is_toggle).then(|| {
        let lines = option.choices.iter().map(|choice| choice_line(app, target, key, choice));
        let to = target.clone();
        let add = Button::new(t!(app, "Add choice"))
            .key(target.key(&part("add-choice")))
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostMuted)
            .lead(Icon::Plus)
            .on_press(move |app, _| {
                let draft = draft(app, &to);
                let id = draft.key();
                let Some(option) = draft.option(key) else { return };
                option.choices.push(Choice {
                    key: id,
                    id: TextEdit::default(),
                    label: TextEdit::default(),
                    description: None,
                    is_default: false,
                });
            });
        col().w_full().pl(60.0).gap(6.0).items_start().children(lines).child(add.build(app))
    });
    col()
        .key(target.key(&part("card")))
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .radius(6.0)
        .fill(c.canvas)
        .border(1.0, c.hairline)
        .child(head)
        .children(choices)
}

fn choose_preset(app: &mut App, target: &Target, key: u64, known: &'static [Preset], picked: &str) {
    let draft_now = draft(app, target);
    let Some(at) = draft_now.options.iter().position(|option| option.key == key) else { return };
    let mut option = draft_now.options.remove(at);
    match known.iter().find(|preset| preset.id == picked) {
        Some(preset) => fill(app, target, &mut option, preset),
        None => option.id = TextEdit::default(),
    }
    let draft = draft(app, target);
    draft.error = None;
    draft.options.insert(at, option);
}

fn choice_line(app: &App, target: &Target, option: u64, choice: &Choice) -> El {
    let c = &app.colors;
    let key = choice.key;
    let part = |name: &str| format!("custom-{option}-{key}-{name}");
    let find = as_find(move |draft| Some(&mut draft.choice(option, key)?.id));
    let hint = t_in(app, "placeholder for a choice's stored value", "value", &[]);
    let label = t!(app, "Choice value");
    let value = small_field(app, target, (part("value"), label), &choice.id, hint, true, find);
    let find = as_find(move |draft| Some(&mut draft.choice(option, key)?.label));
    let hint = t_in(app, "noun, display name", "Label", &[]);
    let label = t!(app, "Choice label");
    let name = small_field(app, target, (part("label"), label), &choice.label, hint, false, find);
    let to = target.clone();
    let default =
        Toggle::new(target.key(&part("default")), t!(app, "Default choice"), choice.is_default)
            .hide_label()
            .on_change(move |app, on, _| {
                let Some(option) = draft(app, &to).option(option) else { return };
                for choice in &mut option.choices {
                    choice.is_default =
                        if choice.key == key { on } else { choice.is_default && !on };
                }
            });
    let words = text(t_in(app, "marks the default choice", "Default", &[]));
    let default = row()
        .gap(6.0)
        .items_center()
        .child(default.switch(app))
        .child(words.font(font::TINY).color(c.text_muted));
    let to = target.clone();
    let remove = Button::icon(Icon::X, t!(app, "Remove choice"))
        .key(target.key(&part("remove")))
        .size(ButtonSize::Micro)
        .kind(ButtonKind::GhostMuted)
        .on_press(move |app, _| {
            if let Some(option) = draft(app, &to).option(option) {
                option.choices.retain(|choice| choice.key != key);
            }
        });
    row()
        .key(target.key(&part("line")))
        .w_full()
        .gap(8.0)
        .items_center()
        .child(el().w(112.0).child(value))
        .child(el().grow(1.0).w(0.0).child(name))
        .child(default)
        .child(remove.build(app))
}
