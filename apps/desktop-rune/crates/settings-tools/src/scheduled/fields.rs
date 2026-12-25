//! What the form asks: where a task runs, what it says, and to which model.

use rune::{El, TextEdit, Tx, col, row, text};
use serde_json::json;
use t3_core::{App, EnvironmentId, ThreadRef};
use t3_prefs::{server, t_in};
use t3_store::Store;
use t3_ui::{
    ComboboxOption, FieldSize, SearchSelect, Select, SelectOption, Toggle, font, input, switch,
    text_area,
};

use super::editor::{change, first_project, form as form_mut, model, offers, projects, save};
use super::form::{Form, Place, When};
use super::logic::ThreadMode;
use super::{feed, follow, refs, schedule_fields, task};
use crate::common::{Load, muted, narrow, problem, t};
use crate::model_select::ModelSelect;

/// As tall as the other fields in the form.
pub const HEIGHT: f32 = 32.0;
const FIELDS: &str = "scheduled-task-fields";

/// A named control, with a faint note beside the name.
pub fn field(app: &App, label: String, hint: Option<String>, control: El) -> El {
    let c = &app.colors;
    let hint = hint.map(|hint| text(hint).font(font::SMALL).color(c.text_faint));
    let label = text(label).font(font::BODY_MEDIUM).color(c.text);
    let head = row().gap(6.0).items_center().child(label).children(hint);
    col().w_full().gap(6.0).child(head).child(control)
}

pub struct Entry {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: Option<String>,
    pub placeholder: String,
    pub about: Option<&'static str>,
    pub edit: fn(&mut Form) -> &mut TextEdit,
}

/// A line of text in the form.
pub fn entry(app: &App, value: &TextEdit, entry: Entry) -> El {
    let label = t(app, entry.label, &[]);
    let edit = entry.edit;
    let line = input(value, label.clone(), FieldSize::Md)
        .placeholder(entry.placeholder)
        .on_edit_opt(move |app: &mut App| form_mut(app).map(edit))
        .on_submit(save)
        .build(&app.kit)
        .key(entry.key);
    let about = entry.about.map(|about| muted(app, t(app, about, &[])));
    let line = col().w_full().gap(6.0).child(line).children(about);
    field(app, label, entry.hint, line)
}

pub fn is_narrow() -> bool {
    narrow(FIELDS, 440.0)
}

/// Two fields beside each other where there is room.
pub fn pair(first: El, second: El) -> El {
    if is_narrow() {
        return col().w_full().gap(16.0).child(first).child(second);
    }
    let half = |field: El| col().grow(1.0).w(0.0).child(field);
    row().w_full().gap(12.0).items_start().child(half(first)).child(half(second))
}

/// A switch with its name and what it does beside it.
pub fn switch_line(
    app: &App,
    key: &str,
    label: &str,
    about: &str,
    on: bool,
    change: impl Fn(&mut App, bool, &mut Tx) + 'static,
) -> El {
    let label = t(app, label, &[]);
    let control = switch(app, key, &label, on, change);
    let label = text(label).font(font::BODY_MEDIUM).color(app.colors.text);
    let words = col().grow(1.0).w(0.0).gap(4.0).child(label).child(muted(app, t(app, about, &[])));
    row().w_full().gap(16.0).items_center().child(words).child(control)
}

pub fn view(app: &App, form: &Form, calendar: &mut Vec<El>) -> El {
    let environment = &*form.environment;
    let connected = app.environments.contains_key(environment);
    let live = form.task.as_ref().and_then(|saved| task(app, environment, &saved.id));
    let loaded = feed(app, environment).and_then(Load::ready).is_some();
    let gone = loaded && form.task.is_some() && live.is_none();
    let offers = offers(app, environment);
    let note = if !connected {
        Some(muted(app, t(app, "Reconnect this environment before saving.", &[])))
    } else if let Some(Load::Failed(why)) = feed(app, environment) {
        Some(problem(app, why))
    } else {
        gone.then(|| problem(app, t(app, "This scheduled task no longer exists.", &[])))
    };
    let name = Entry {
        key: "task-name",
        label: "Name",
        hint: None,
        placeholder: t(app, "e.g. Check for Sentry issues", &[]),
        about: None,
        edit: |form| &mut form.title,
    };
    let checkout = Entry {
        key: "task-checkout",
        label: "Checkout path",
        hint: None,
        placeholder: "/path/to/checkout".into(),
        about: None,
        edit: |form| &mut form.checkout,
    };
    let gate = Entry {
        key: "task-gate",
        label: "Gate script",
        hint: Some(t(app, "optional", &[])),
        placeholder: "test -n \"$(git status --porcelain)\"".into(),
        about: Some("Runs before each scheduled run. The agent starts only if it exits 0."),
        edit: |form| &mut form.gate_script,
    };
    let place = match form.place {
        Place::Worktree => Some(base_branch(app, form)),
        Place::Checkout => Some(entry(app, &form.checkout, checkout)),
        Place::Root => None,
    };
    let gated = offers.gate_scripts && form.when != When::Webhook;
    let about = "Disabled tasks stay saved but do not run.";
    let enable = |app: &mut App, on: bool, tx: &mut Tx| change(app, tx, |form| form.enabled = on);
    let enabled = switch_line(app, "task-enabled", "Enabled", about, form.enabled, enable);
    let place_key = if form.place == Place::Worktree { "base" } else { "checkout" };
    let where_to = pair(project(app, form), workspace(app, form));
    let when = schedule_fields::view(app, form, live.map(|task| &**task), offers, calendar);
    // Parts come and go, and a key keeps what is typed and focused with its own part.
    let parts = [
        ("note", note),
        ("environment", Some(runs_on(app, form))),
        ("name", Some(entry(app, &form.title, name))),
        ("destination", Some(destination(app, form, offers.thread_modes))),
        ("delivery", delivery(app, form)),
        ("where", Some(where_to)),
        (place_key, place),
        ("prompt", Some(prompt(app, form))),
        ("model", Some(model_field(app, form))),
        ("schedule", Some(when)),
        ("gate", gated.then(|| entry(app, &form.gate_script, gate))),
        ("enabled", Some(enabled)),
    ];
    col()
        .key(FIELDS)
        .w_full()
        .gap(16.0)
        .disabled(form.saving || !connected)
        .children(parts.into_iter().filter_map(|(key, part)| Some(part?.key(key))))
}

fn runs_on(app: &App, form: &Form) -> El {
    let label = t(app, "Runs on", &[]);
    let mut known: Vec<_> = app.environments.iter().collect();
    known.sort_by(|a, b| a.1.label.cmp(&b.1.label).then(a.0.cmp(b.0)));
    let select = Select::new("task-environment", label.clone())
        .current(&*form.environment)
        .disabled(form.task.is_some())
        .fill_width();
    let select = known
        .into_iter()
        .fold(select, |select, (id, environment)| select.option(&**id, &environment.label))
        .on_change(|app, id, tx| {
            let (id, project) = (EnvironmentId::from(id), first_project(app, id));
            follow(app, &id);
            change(app, tx, |form| form.set_environment(id, project));
            refs::ask(app);
        });
    field(app, label, None, select.build(app))
}

fn destination(app: &App, form: &Form, modes: bool) -> El {
    let label = t(app, "Destination", &[]);
    let mode_label = |mode: ThreadMode| match mode {
        ThreadMode::NewThread => "New thread each run",
        ThreadMode::Continue => "One thread, continuing the conversation",
        ThreadMode::FreshSession => "One thread, fresh session each run",
    };
    let mode = modes.then(|| {
        let select = Select::new("task-thread-mode", label.clone())
            .current(form.thread_mode.id())
            .fill_width();
        let all = ThreadMode::ALL.into_iter();
        all.fold(select, |select, mode| select.option(mode.id(), t(app, mode_label(mode), &[])))
            .on_change(|app, id, tx| {
                if let Some(mode) = ThreadMode::ALL.into_iter().find(|mode| mode.id() == id) {
                    change(app, tx, |form| form.set_thread_mode(mode));
                }
            })
            .build(app)
    });
    let one = form.thread_mode != ThreadMode::NewThread;
    let about = match (form.thread_mode, form.thread.is_some()) {
        (ThreadMode::NewThread, _) => {
            "Each run starts a new thread with the workspace and model below."
        }
        (ThreadMode::Continue, false) => {
            "The first run starts a thread with the workspace and model below. Later runs continue \
             that conversation."
        }
        (ThreadMode::FreshSession, false) => {
            "The first run starts a thread with the workspace and model below. Later runs post \
             there, each in a fresh session without earlier runs' context."
        }
        (ThreadMode::Continue, true) => {
            "Each run continues this conversation, in its workspace and with its current model."
        }
        (ThreadMode::FreshSession, true) => {
            "Each run starts a fresh session in this thread, without earlier runs' context."
        }
    };
    let deletes =
        one.then(|| muted(app, t(app, "Deleting the thread also deletes this task.", &[])));
    let controls = col()
        .w_full()
        .gap(8.0)
        .children(mode)
        .children(one.then(|| thread_picker(app, form, !modes)))
        .child(col().key("about").gap(2.0).child(muted(app, t(app, about, &[]))).children(deletes));
    field(app, label, None, controls)
}

fn thread_picker(app: &App, form: &Form, disabled: bool) -> El {
    let store = app.get::<Store>();
    let untitled = || t(app, "Untitled thread", &[]);
    let named = |title: &str| Some(title.trim().to_owned()).filter(|title| !title.is_empty());
    let mut options = Vec::new();
    if let Some(id) = &form.thread {
        let thread =
            ThreadRef { environment: form.environment.clone(), thread: id.as_str().into() };
        let title = store.thread(&thread).and_then(|thread| named(&thread.title));
        let title = title.unwrap_or_else(|| t(app, "Thread {id}", &[("id", id)]));
        options.push(ComboboxOption::new(id, title));
    }
    for thread in store.threads_of(&form.environment, &form.project) {
        if form.thread.as_deref() != Some(&*thread.id) {
            let title = named(&thread.title).unwrap_or_else(untitled);
            options.push(ComboboxOption::new(&*thread.id, title));
        }
    }
    let select = SearchSelect::new("task-thread", t(app, "Destination thread", &[]))
        .options(options)
        .placeholder(t(app, "Started by the first run", &[]))
        .search_placeholder(t(app, "Search all threads...", &[]))
        .empty(t(app, "No threads found.", &[]))
        .disabled(disabled)
        .on_change(|app, id, tx| change(app, tx, |form| form.thread = Some(id.to_owned())));
    match &form.thread {
        Some(id) => select.current(id).build(app),
        None => select.build(app),
    }
}

fn delivery(app: &App, form: &Form) -> Option<El> {
    let offered = server::capability(app, &form.environment, "scheduledTaskSendMode");
    if form.thread_mode != ThreadMode::Continue || !offered {
        return None;
    }
    let label = t_in(app, "how a scheduled task sends its prompt", "Delivery", &[]);
    let about = if form.steers {
        "Steers the current turn when it can take new input. Otherwise works like Queue, which \
         starts a new turn when the thread is idle."
    } else {
        "Waits for the current turn to finish, then starts a new turn."
    };
    let select = Select::new("task-send-mode", label.clone())
        .option("queue", t(app, "Queue", &[]))
        .option("auto", t(app, "Steer or start", &[]))
        .current(if form.steers { "auto" } else { "queue" })
        .fill_width()
        .on_change(|app, id, tx| change(app, tx, |form| form.steers = id == "auto"))
        .build(app);
    let control = col().w_full().gap(6.0).child(select).child(muted(app, t(app, about, &[])));
    Some(field(app, label, None, control))
}

fn project(app: &App, form: &Form) -> El {
    let label = t(app, "Project", &[]);
    let mut known = projects(app, &form.environment);
    // A task keeps its project when that was archived.
    let own = app.get::<Store>().project(&form.environment, &form.project);
    if let Some(own) = own.filter(|own| !known.iter().any(|project| project.id == own.id)) {
        known.push(own);
    }
    let mut select = Select::new("task-project", label.clone())
        .placeholder(t(app, "Select a project", &[]))
        .fill_width();
    for project in &known {
        let same = known.iter().filter(|other| other.title == project.title).count();
        let option = SelectOption::new(&*project.id, &project.title);
        let option = if same > 1 { option.detail(project.workspace_root.clone()) } else { option };
        select = select.item(option);
    }
    if own.is_some() {
        select = select.current(&form.project);
    }
    let select = select.on_change(|app, id, tx| {
        change(app, tx, |form| form.set_project(id));
        refs::ask(app);
    });
    field(app, label, None, select.build(app))
}

fn workspace(app: &App, form: &Form) -> El {
    const PLACES: [(Place, &str, &str); 3] = [
        (Place::Worktree, "worktree", "Create a new worktree"),
        (Place::Root, "root", "Use the project checkout"),
        (Place::Checkout, "checkout", "Use a specific checkout"),
    ];
    let label = t(app, "Workspace", &[]);
    let current = PLACES.iter().find(|(place, ..)| *place == form.place);
    let select = Select::new("task-workspace", label.clone())
        .current(current.map_or("worktree", |(_, id, _)| *id))
        .fill_width();
    let select = PLACES
        .iter()
        .fold(select, |select, (_, id, label)| select.option(*id, t(app, label, &[])))
        .on_change(|app, id, tx| {
            if let Some((place, ..)) = PLACES.iter().find(|(_, known, _)| *known == id) {
                change(app, tx, |form| form.place = *place);
                refs::ask(app);
            }
        });
    field(app, label, None, select.build(app))
}

fn base_branch(app: &App, form: &Form) -> El {
    let label = t(app, "Base branch", &[]);
    let automatic = refs::default(app);
    let current = Some(form.base_ref.clone()).filter(|base| !base.is_empty()).or(automatic);
    let mut names: Vec<&str> = refs::local(app).collect();
    if let Some(current) = current.as_deref().filter(|current| !names.contains(current)) {
        names.insert(0, current);
    }
    let options = names.into_iter().map(|name| ComboboxOption::new(name, name)).collect();
    let remote =
        Toggle::new("task-from-origin", t(app, "Start from remote", &[]), form.from_origin)
            .on_change(|app, on, tx| change(app, tx, |form| form.from_origin = on))
            .checkbox(app);
    let waiting = if app.get::<Store>().project(&form.environment, &form.project).is_some() {
        "Loading branches\u{2026}"
    } else {
        "Select a project"
    };
    let select = SearchSelect::new("task-base-branch", label.clone())
        .options(options)
        .placeholder(t(app, waiting, &[]))
        .search_placeholder(t(app, "Search branches...", &[]))
        .empty(t(app, "No branches found.", &[]))
        .footer(row().w_full().px(12.0).py(8.0).child(remote))
        .on_change(|app, name, tx| change(app, tx, |form| form.base_ref = name.to_owned()));
    let select = match current {
        Some(current) => select.current(current),
        None => select,
    };
    field(app, label, None, select.build(app))
}

fn prompt(app: &App, form: &Form) -> El {
    let label = t(app, "Prompt", &[]);
    let area = text_area(&form.prompt, label.clone(), 4, 12)
        .placeholder(t(app, "What should the agent do each time this runs?", &[]))
        .on_edit_opt(|app: &mut App| form_mut(app).map(|form| &mut form.prompt))
        .build(&app.kit)
        .key("task-prompt");
    field(app, label, None, area)
}

fn model_field(app: &App, form: &Form) -> El {
    // A run in a thread uses the model that thread has, so the picker only shows it.
    let bound = form.thread.as_ref().map(|id| {
        let thread =
            ThreadRef { environment: form.environment.clone(), thread: id.as_str().into() };
        let thread = app.get::<Store>().thread(&thread)?;
        serde_json::from_value(json!(thread.model_selection)).ok()
    });
    let is_bound = bound.is_some();
    let shown = bound.unwrap_or_else(|| model(app, form));
    let select = ModelSelect::new("task-model", &form.environment, shown.as_ref())
        .disabled(is_bound)
        .on_change(|app, model, tx| change(app, tx, |form| form.model = Some(model)))
        .build(app);
    field(app, t(app, "Model", &[]), None, select)
}
