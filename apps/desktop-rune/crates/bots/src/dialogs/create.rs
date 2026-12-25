//! Making a bot, by hand or in a chat that asks what it should do.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, ThreadRef, intent};
use t3_model_picker::{ModelSelect, default_model};
use t3_prefs::types::ModelSelection;
use t3_prefs::{Arg, t, t_in};
use t3_store::Id;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, FieldSize, Icon, Select, Toast, close,
    disclosure_chevron, font, labelled, motion, toast,
};

pub use super::machines::ready as machines;

use super::add_pet::For;
use super::fields::{self, ANTI_JOBS, INSTRUCTIONS, NAME, area};
use super::{held, held_mut, machines::not_ready, pet_grid};
use crate::data::{self, BotRef};
use crate::model::Bot;
use crate::{copy, list, pets, rules};

pub const DIALOG: &str = "bot-create";

const EXAMPLES: [(&str, &str); 3] = [
    (
        "Watch my pull requests",
        "Keep an eye on my open pull requests. Tell me when one needs a review or a fix, in a line \
         or two.",
    ),
    (
        "Morning summary",
        "Each morning, sum up what changed in my projects yesterday in a few bullet points.",
    ),
    (
        "Fix failing tests",
        "When tests fail, find out why and suggest a fix. Ask before changing any code.",
    ),
];

/// The bot being made. Closing the dialog keeps it until the bot is made.
#[derive(Default)]
pub struct Making {
    /// None is the first machine that can have bots.
    environment: Option<EnvironmentId>,
    /// None is the first pet.
    pet: Option<Id>,
    name: TextEdit,
    instructions: TextEdit,
    anti_jobs: TextEdit,
    preset: Option<&'static str>,
    voice: TextEdit,
    model: Option<ModelSelection>,
    more: bool,
    saving: bool,
    error: Option<String>,
}

impl Making {
    fn pet(&self) -> Id {
        self.pet.clone().unwrap_or_else(|| pets::BUILT_IN[0].0.into())
    }
}

fn making(app: &mut App) -> &mut Making {
    &mut held_mut(app).create
}

fn machine(app: &App) -> Option<EnvironmentId> {
    let ready = machines(app);
    let chosen = held(app).create.environment.as_ref();
    chosen.filter(|it| ready.contains(it)).cloned().or_else(|| ready.into_iter().next())
}

fn model(app: &App, environment: &str) -> Option<ModelSelection> {
    held(app).create.model.clone().or_else(|| default_model(app, environment, None))
}

/// Puts a ready name in the field that suits the pet, another one than `current`.
fn suggest(app: &mut App, current: &str) {
    // Only a pet the user added needs its machine; Bots may still be off on all of them.
    let environment = machine(app).unwrap_or_else(|| "".into());
    let pet = held(app).create.pet();
    let taken: Vec<_> = data::all(app).map(|(_, bot)| bot.name.clone()).collect();
    let name = rules::suggest_name(pets::species(app, &environment, &pet), &taken, current);
    making(app).name = TextEdit::new(name);
}

pub fn open(app: &mut App, tx: &mut Tx) {
    if held(app).create.name.text.is_empty() {
        suggest(app, "");
    }
    let making = making(app);
    (making.saving, making.error) = (false, None);
    t3_ui::open(app, tx, DIALOG);
}

/// Picks a pet. A ready name follows it, a typed one stays.
pub fn choose_pet(app: &mut App, pet: &Id) {
    let ready = rules::is_ready_name(&held(app).create.name.text);
    making(app).pet = Some(pet.clone());
    if ready {
        suggest(app, "");
    }
}

pub fn draw(app: &App) {
    let title = t(app, "New bot", &[]);
    let making = &held(app).create;
    Dialog::new(DIALOG, title).locked(making.saving).build(app, |dialog| match machine(app) {
        Some(environment) => form(app, dialog, making, &environment),
        None => dialog.child(not_ready(app).unwrap_or_else(|| connect(app))),
    });
}

fn connect(app: &App) -> El {
    let to = Button::new(t(app, "Connect a machine", &[]))
        .key("connect")
        .primary()
        .size(ButtonSize::Sm)
        .on_press(|app: &mut App, tx: &mut Tx| leave_to(app, tx, "connections"));
    row().child(to.build(app))
}

fn leave_to(app: &mut App, tx: &mut Tx, section: &'static str) {
    close(app, tx, DIALOG);
    app.emit(tx, intent::Navigate(Route::Settings(section)));
}

fn form(app: &App, dialog: Dialog, making: &Making, environment: &EnvironmentId) -> Dialog {
    let c = &app.colors;
    let selection = model(app, environment);
    let label = copy::machine_name(app, environment).unwrap_or_default();
    let on_machine = [("machine", Arg::from(&*label))];
    let does = t(app, "What it does", &[]);
    let job = t3_ui::text_area(&making.instructions, does.clone(), 3, 8)
        .placeholder(t(app, "Its one job", &[]))
        .on_edit(|app: &mut App| &mut self::making(app).instructions)
        .on_change(|app: &mut App, _: &mut Tx| {
            fields::keep_within(&mut self::making(app).instructions, INSTRUCTIONS);
        })
        .autofocus()
        .build(&app.kit)
        .key("instructions");
    let examples = EXAMPLES.iter().map(|(label, words)| {
        Button::new(t(app, label, &[]))
            .key(*label)
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
            .pill()
            .on_press(move |app: &mut App, tx: &mut Tx| {
                add_example(app, words);
                tx.animated();
            })
            .build(app)
    });
    let job =
        col().w_full().gap(8.0).child(job).child(row().gap(6.0).flex_wrap().children(examples));
    let pet = making.pet();
    let grid = pet_grid::view(app, environment, &pet, For::Create, |app, _, pet| {
        choose_pet(app, pet);
    });
    let name = t(app, "Name", &[]);
    let field = fields::line(
        app,
        "name",
        name.clone(),
        &making.name,
        NAME,
        |app| &mut self::making(app).name,
        String::new(),
    );
    let another = Button::icon(Icon::Shuffle, t(app, "Another name", &[]))
        .key("another")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Md)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let current = held(app).create.name.text.clone();
            suggest(app, &current);
            tx.animated();
        });
    let named = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(col().grow(1.0).min_w(0.0).child(field))
        .child(another.build(app));
    let can_run = match &selection {
        Some(_) => text(t(app, "It can read and change files on {machine}.", &on_machine))
            .font(font::SMALL)
            .color(c.text_muted)
            .wrap(),
        None => {
            let words = "Sign in to Claude, Codex or another agent on {machine} first.";
            let sign_in = Button::new(t(app, "Sign in", &[]))
                .key("sign-in")
                .kind(ButtonKind::Outline)
                .size(ButtonSize::Xs)
                .on_press(|app: &mut App, tx: &mut Tx| leave_to(app, tx, "providers"));
            let words = text(t(app, words, &on_machine)).font(font::ROW).color(c.text).wrap();
            row().w_full().gap(8.0).items_center().child(words.shrink()).child(sign_in.build(app))
        }
    };
    let problem = making
        .error
        .as_ref()
        .map(|why| text(why.clone()).font(font::ROW).color(c.error).wrap().role("alert"));
    let cannot = making.saving || selection.is_none();
    let with_chat = Button::new(t(app, "Create with chat", &[]))
        .key("with-chat")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(cannot)
        .on_press(|app: &mut App, tx: &mut Tx| {
            close(app, tx, DIALOG);
            with_chat(app, tx);
        });
    let create = Button::new(t(app, "Create bot", &[]))
        .key("create")
        .primary()
        .size(ButtonSize::Sm)
        .disabled(cannot || making.name.text.trim().is_empty())
        .on_press(create);
    let dialog = dialog
        .child(labelled(app, does, job, None))
        .child(labelled(app, t(app, "Pet", &[]), grid, None))
        .child(labelled(app, name, named, None))
        .child(more(app, making, environment, selection.as_ref()))
        .child(can_run);
    let dialog = match problem {
        Some(problem) => dialog.child(problem),
        None => dialog,
    };
    dialog.footer_lead(with_chat.build(app)).action(create)
}

/// How it talks, what it leaves alone, and where and on what it runs.
fn more(
    app: &App,
    making: &Making,
    environment: &EnvironmentId,
    model: Option<&ModelSelection>,
) -> El {
    let toggle = Button::new(t_in(app, "opens the rest of a form", "More", &[]))
        .key("more")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .trail_el(disclosure_chevron(app, making.more, 14.0))
        .expanded(making.more)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let making = self::making(app);
            making.more = !making.more;
            tx.animated();
        });
    let content = || {
        let voice = fields::voice(
            app,
            making.preset,
            &making.voice,
            |app| &mut self::making(app).voice,
            |app, _, preset| {
                let making = self::making(app);
                making.preset = (making.preset != Some(preset)).then_some(preset);
            },
        );
        let not = t(app, "Things it must not do", &[]);
        let not_field = area(app, "anti-jobs", not.clone(), &making.anti_jobs, ANTI_JOBS, |app| {
            &mut self::making(app).anti_jobs
        });
        let machine = (app.environments.len() > 1).then(|| {
            let label = t(app, "Machine", &[]);
            let select = Select::new("bot-machine", label.clone())
                .size(FieldSize::Md)
                .current(&**environment)
                .on_change(|app, picked, tx| {
                    let making = self::making(app);
                    making.environment = Some(picked.into());
                    making.model = None;
                    // A pet of the user's own lives on one machine.
                    if !pets::is_built_in(&making.pet()) {
                        making.pet = None;
                    }
                    tx.animated();
                });
            let select = machines(app).into_iter().fold(select, |select, id| {
                let name = copy::machine_name(app, &id).unwrap_or_default();
                select.option(&*id, name)
            });
            let field = col().w_full().gap(8.0).child(select.build(app)).children(not_ready(app));
            labelled(app, label, field, None)
        });
        let picker = ModelSelect::new("bot-create", &**environment).current(model).on_change(
            |app, tx, model| {
                self::making(app).model = Some(model);
                tx.animated();
            },
        );
        col()
            .w_full()
            .gap(16.0)
            .pt(12.0)
            .child(labelled(app, t(app, "How it talks", &[]), voice, None))
            .child(labelled(app, not, not_field, None))
            .children(machine)
            .child(labelled(app, t(app, "Model", &[]), row().child(picker.build(app)), None))
    };
    let body = if making.more { content() } else { col().w_full() };
    col().w_full().child(row().child(toggle.build(app))).child(motion::expand(
        "more",
        making.more,
        body,
    ))
}

/// Adds an example's text, in place of another example or below what was written.
fn add_example(app: &mut App, words: &str) {
    let words = t(app, words, &[]);
    let examples = EXAMPLES.map(|(_, words)| t(app, words, &[]));
    let written = held(app).create.instructions.text.trim().to_owned();
    if written.contains(&words) {
        return;
    }
    let replaces = written.is_empty() || examples.contains(&written);
    let next = if replaces { words } else { format!("{written}\n{words}") };
    if next.chars().count() <= INSTRUCTIONS {
        making(app).instructions = TextEdit::new(next);
    }
}

fn create(app: &mut App, tx: &mut Tx) {
    let Some(environment) = machine(app) else { return };
    let Some(model) = model(app, &environment) else { return };
    let making = &held(app).create;
    let mut payload = json!({
        "name": making.name.text.trim(),
        "pet": making.pet(),
        "instructions": making.instructions.text.trim(),
        "antiJobs": making.anti_jobs.text.trim(),
        "modelSelection": model,
    });
    let voice = fields::voice_value(making.preset, &making.voice.text);
    if !voice.is_null() {
        payload["voice"] = voice;
    }
    let making = self::making(app);
    (making.saving, making.error) = (true, None);
    tx.animated();
    let at = environment.clone();
    app.call(&environment, "bots.create", payload, move |app, tx, answer| {
        self::making(app).saving = false;
        let made = answer.map(|mut answer| serde_json::from_value::<Bot>(answer["bot"].take()));
        match made {
            Ok(Ok(bot)) => {
                let made = BotRef { environment: at.clone(), bot: bot.id.clone() };
                *self::making(app) = Making::default();
                close(app, tx, DIALOG);
                data::put(app, tx, &at, bot);
                list::go_to(app, tx, made);
            }
            Ok(Err(_)) => {
                let why = t(app, "Could not create the bot.", &[]);
                self::making(app).error = Some(why);
            }
            Err(error) => self::making(app).error = Some(error.to_string()),
        }
        tx.animated();
    });
}

/// Starts a thread whose agent asks a few questions and makes the bot.
pub fn with_chat(app: &mut App, tx: &mut Tx) {
    let Some(environment) = machine(app) else { return open(app, tx) };
    let Some(model) = default_model(app, &environment, None) else {
        let title = t(app, "No model is ready on this machine.", &[]);
        return toast(app, tx, Toast::error(title));
    };
    let payload = json!({ "modelSelection": model });
    let failed = "Could not start the bot maker.";
    let at = environment.clone();
    data::ask(app, &environment, "bots.startMaker", payload, failed, move |app, tx, answer| {
        let thread = answer.as_ref().and_then(|it: &Value| it["threadId"].as_str());
        if let Some(thread) = thread {
            let thread = ThreadRef { environment: at, thread: thread.into() };
            app.emit(tx, intent::Navigate(Route::Thread(thread)));
        }
    });
}
