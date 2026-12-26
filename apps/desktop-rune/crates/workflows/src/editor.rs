//! The dialog that creates and changes an automation.

use rune::{El, Tx, col, row, text};
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId};
use t3_prefs::{Arg, server, t, t_in, tr};
use t3_store::{Id, ModelSelection, Store};
use t3_ui::{
    Button, ComboboxOption, Dialog, FieldSize, SearchSelect, Segmented, Select, SelectOption,
    Toast, close, font, input, labelled, motion, open, switch, text_area, toast,
};

use crate::automation::{Automation, Automations, SendMode, ThreadMode, can_operate, save};
use crate::common::{environments, failed, is_connected};
use crate::draft::{
    Draft, Mode, Offers, WorkspaceKind, can_run, default_branch, default_model, default_project,
};
use crate::editor_schedule;

const DIALOG: &str = "automation-editor";

pub struct Editor {
    pub draft: Draft,
    pub saving: bool,
    /// The project's default branch. None while it is being looked up.
    branch: Option<String>,
    /// Counts lookups, so a slow answer for another project is ignored.
    lookup: u64,
}

pub fn draft(app: &mut App) -> &mut Draft {
    &mut editor(app).draft
}

fn editor(app: &mut App) -> &mut Editor {
    app.get_mut::<Automations>().editor.as_mut().expect("the form is open while it is drawn")
}

/// Opens an empty form. Without `environment` it starts on this machine.
pub fn create(app: &mut App, tx: &mut Tx, environment: Option<EnvironmentId>) {
    let first = || {
        let all = environments(app);
        all.into_iter().map(|(id, _)| id).find(|id| can_operate(app, id)).cloned()
    };
    if let Some(environment) = environment.or_else(first).filter(|id| can_operate(app, id)) {
        let project = default_project(app, &environment);
        show(app, tx, Draft::new(environment, project));
    }
}

pub fn edit(app: &mut App, tx: &mut Tx, environment: &EnvironmentId, id: &Id) {
    if can_operate(app, environment)
        && let Some(task) = app.get::<Automations>().get(environment, id).cloned()
    {
        show(app, tx, Draft::edit(environment.clone(), task));
    }
}

/// Opens the form with what `draft` holds.
pub fn show(app: &mut App, tx: &mut Tx, draft: Draft) {
    let lookup = app.get::<Automations>().editor.as_ref().map_or(0, |editor| editor.lookup);
    app.get_mut::<Automations>().editor =
        Some(Editor { draft, saving: false, branch: None, lookup });
    find_branch(app);
    open(app, tx, DIALOG);
}

fn find_branch(app: &mut App) {
    let editor = editor(app);
    editor.lookup += 1;
    editor.branch = None;
    let (lookup, environment) = (editor.lookup, editor.draft.environment.clone());
    let project = editor.draft.project.clone();
    let folder = project.and_then(|project| {
        Some(app.get::<Store>().project(&environment, &project)?.workspace_root.clone())
    });
    let Some(folder) = folder else {
        self::editor(app).branch = Some(default_branch(&[]));
        return;
    };
    let request = json!({ "cwd": folder, "limit": 100 });
    app.call(&environment, "vcs.listRefs", request, move |app, _, result| {
        let editor = self::editor(app);
        if editor.lookup == lookup {
            let refs = result.unwrap_or_default();
            let refs = refs["refs"].as_array().map(Vec::as_slice).unwrap_or_default();
            editor.branch = Some(default_branch(refs));
        }
    });
}

fn submit(app: &mut App, tx: &mut Tx) {
    let Some(editor) = app.get::<Automations>().editor.as_ref().filter(|e| !e.saving) else {
        return;
    };
    let draft = &editor.draft;
    let environment = draft.environment.clone();
    if !can_operate(app, &environment) {
        return;
    }
    let saved = draft.saved.as_ref();
    let live = saved.and_then(|saved| app.get::<Automations>().get(&environment, &saved.id));
    let model = shown_model(app, draft);
    let request = draft.request(
        &tr(app),
        Offers::of(app, &environment),
        live.map(|live| &**live),
        model.as_ref(),
        editor.branch.as_deref().unwrap_or("main"),
    );
    match request {
        Err(problems) => {
            for problem in problems {
                toast(app, tx, Toast::error(problem.title).description(problem.why));
            }
        }
        Ok(request) => {
            self::editor(app).saving = true;
            save(app, &environment, request, |app, tx, result| {
                self::editor(app).saving = false;
                match result {
                    Ok(_) => close(app, tx, DIALOG),
                    Err(error) => {
                        failed(app, tx, t(app, "Could not save scheduled task", &[]), &error);
                    }
                }
            });
        }
    }
}

fn shown_model(app: &App, draft: &Draft) -> Option<ModelSelection> {
    let picked = draft.model.clone();
    picked.or_else(|| default_model(app, &draft.environment, draft.project.as_deref()))
}

/// Draws the dialog while it is open.
pub fn dialog(app: &App) {
    let Some(editor) = &app.get::<Automations>().editor else {
        return;
    };
    let draft = &editor.draft;
    let automations = app.get::<Automations>();
    let list = automations.list(&draft.environment);
    let live = draft.saved.as_ref().and_then(|saved| list?.get(&saved.id)).map(|task| &**task);
    let connected = is_connected(app, &draft.environment);
    let missing = draft.saved.is_some() && list.is_some_and(|list| list.loaded) && live.is_none();
    let title = if draft.saved.is_some() { "Edit task" } else { "New task" };
    let action = if draft.saved.is_some() { "Save task" } else { "Create task" };
    Dialog::new(DIALOG, t(app, title, &[]))
        .description(t(app, "Run a prompt automatically on an interval, at a fixed time, once at a set date, or when a webhook is called.", &[]))
        .width(640.0)
        .alert()
        .locked(editor.saving)
        .build(app, |dialog| {
            let waiting = draft.workspace == WorkspaceKind::Worktree
                && draft.base_branch.text.trim().is_empty()
                && editor.branch.is_none();
            dialog
                .child(fields(app, editor, live, connected, missing))
                .cancel(t(app, "Cancel", &[]))
                .action(
                    Button::new(t(app, action, &[]))
                        .key("save")
                        .primary()
                        .busy(editor.saving)
                        .disabled(editor.saving || missing || !can_operate(app, &draft.environment) || waiting)
                        .on_press(submit),
                )
        });
}

/// Muted lines under a field, where its effect is not obvious.
pub fn hint(app: &App, line: impl Into<String>) -> El {
    text(line.into()).font(font::SMALL).color(app.colors.text_muted).wrap()
}

fn problem(app: &App, line: &str) -> El {
    text(t(app, line, &[])).font(font::ROW).color(app.colors.error).wrap()
}

fn fields(
    app: &App,
    editor: &Editor,
    live: Option<&Automation>,
    connected: bool,
    missing: bool,
) -> El {
    let draft = &editor.draft;
    let offers = Offers::of(app, &draft.environment);
    let mut form = col().w_full().gap(28.0);
    if !connected {
        form = form.child(problem(app, "Reconnect this environment before saving.").key("offline"));
    }
    if missing {
        form = form.child(problem(app, "This scheduled task no longer exists.").key("missing"));
    }
    let name = input(&draft.title, t(app, "Name", &[]), FieldSize::Md)
        .placeholder(t(app, "e.g. Check for Sentry issues", &[]))
        .on_edit(|app: &mut App| &mut self::draft(app).title)
        .build(&app.kit)
        .key("title");
    let prompt = text_area(&draft.prompt, t(app, "Prompt", &[]), 4, 12)
        .placeholder(t(app, "What should the agent do each time this runs?", &[]))
        .on_edit(|app: &mut App| &mut self::draft(app).prompt)
        .build(&app.kit)
        .key("prompt");
    let what = col()
        .w_full()
        .gap(16.0)
        .child(labelled(app, t(app, "Name", &[]), name, None))
        .child(labelled(app, t(app, "Prompt", &[]), prompt, None));

    let mut when =
        col().w_full().gap(16.0).child(editor_schedule::section(app, draft, live, offers));
    if offers.gate && draft.mode != Mode::Webhook {
        let gate = input(&draft.gate, t(app, "Gate script", &[]), FieldSize::Md)
            .placeholder("test -n \"$(git status --porcelain)\"")
            .on_edit(|app: &mut App| &mut self::draft(app).gate)
            .build(&app.kit)
            .key("gate");
        let why = "Runs before each scheduled run. The agent starts only if it exits 0.";
        when = when.child(
            labelled(app, t(app, "Gate script", &[]), gate, None)
                .child(hint(app, t(app, why, &[]))),
        );
    }

    let pair = |left: El, right: El| {
        row().w_full().gap(12.0).items_start().child(half(left)).child(half(right))
    };
    let mut place = col()
        .w_full()
        .gap(16.0)
        .child(heading(app, t(app, "Where it runs", &[])))
        .child(pair(
            labelled(app, t(app, "Runs on", &[]), machine(app, draft), None),
            labelled(app, t(app, "Project", &[]), project(app, draft), None),
        ))
        .child(labelled(app, t(app, "Workspace", &[]), workspace(app, draft), None));
    match draft.workspace {
        WorkspaceKind::Worktree => place = place.child(base_branch(app, editor)),
        WorkspaceKind::Checkout => {
            let field = input(&draft.checkout, t(app, "Checkout path", &[]), FieldSize::Md)
                .placeholder("/path/to/checkout")
                .on_edit(|app: &mut App| &mut self::draft(app).checkout)
                .build(&app.kit)
                .key("checkout");
            place = place.child(labelled(app, t(app, "Checkout path", &[]), field, None));
        }
        WorkspaceKind::Root => {}
    }
    place = place
        .child(labelled(app, t(app, "Model", &[]), model(app, draft), None))
        .child(destination(app, draft, offers));
    let sends = draft.thread_mode == ThreadMode::Continue
        && (offers.send_mode || draft.send_mode == SendMode::Auto);
    if sends {
        place = place.child(delivery(app, draft));
    }
    form.child(what).child(when).child(place).child(toggle_row(
        app,
        "Enabled",
        "Disabled tasks stay saved but do not run.",
        draft.enabled,
        |draft, on| draft.enabled = on,
    ))
}

/// What one step of the form is about.
pub fn heading(app: &App, title: String) -> El {
    text(title).font(font::HEADING).color(app.colors.text).role("heading")
}

/// A switch with its name and what it does, across the form.
pub fn toggle_row(
    app: &App,
    label: &'static str,
    why: &str,
    on: bool,
    set: fn(&mut Draft, bool),
) -> El {
    let name = t(app, label, &[]);
    row()
        .w_full()
        .gap(16.0)
        .items_center()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(2.0)
                .child(text(name.clone()).font(font::BODY_MEDIUM).color(app.colors.text))
                .child(text(t(app, why, &[])).font(font::ROW).color(app.colors.text_muted).wrap()),
        )
        .child(switch(app, format!("switch-{label}"), name, on, move |app, on, tx| {
            set(draft(app), on);
            tx.animated();
        }))
}

pub fn half(content: El) -> El {
    col().grow(1.0).flex_basis(0.0).shrink().min_w(0.0).child(content)
}

fn machine(app: &App, draft: &Draft) -> El {
    let options = environments(app)
        .into_iter()
        .filter(|(id, _)| can_operate(app, id) || **id == draft.environment)
        .map(|(id, environment)| SelectOption::new(&**id, environment.label.clone()));
    Select::new("automation-machine", t(app, "Runs on", &[]))
        .items(options)
        .current(&*draft.environment)
        .fill_width()
        .disabled(draft.saved.is_some())
        .on_change(|app, id, _| {
            let environment = EnvironmentId::from(id);
            let project = default_project(app, &environment);
            self::draft(app).choose_environment(environment, project);
            find_branch(app);
        })
        .build(app)
}

fn mode_label(mode: ThreadMode) -> (&'static str, &'static str) {
    match mode {
        ThreadMode::NewThread => ("new_thread", "New thread each run"),
        ThreadMode::Continue => ("continue", "One thread, continuing the conversation"),
        ThreadMode::FreshSession => ("fresh_session", "One thread, fresh session each run"),
    }
}

fn destination(app: &App, draft: &Draft, offers: Offers) -> El {
    const MODES: [ThreadMode; 3] =
        [ThreadMode::NewThread, ThreadMode::Continue, ThreadMode::FreshSession];
    let label = t(app, "Destination", &[]);
    let mut field = col().w_full().gap(6.0);
    if offers.thread_modes {
        let options = MODES.map(|mode| {
            let (id, label) = mode_label(mode);
            SelectOption::new(id, t(app, label, &[]))
        });
        field = field.child(
            Select::new("automation-destination", label.clone())
                .items(options)
                .current(mode_label(draft.thread_mode).0)
                .fill_width()
                .on_change(|app, id, tx| {
                    let picked = MODES.into_iter().find(|mode| mode_label(*mode).0 == id);
                    self::draft(app).choose_destination(picked.unwrap_or(ThreadMode::NewThread));
                    tx.animated();
                })
                .build(app),
        );
    }
    let bound = draft.thread.is_some();
    let why = match (draft.thread_mode, bound) {
        (ThreadMode::NewThread, _) => {
            "Each run starts a new thread with the workspace and model below."
        }
        (ThreadMode::Continue, false) => {
            "The first run starts a thread with the workspace and model below. Later runs continue that conversation."
        }
        (ThreadMode::FreshSession, false) => {
            "The first run starts a thread with the workspace and model below. Later runs post there, each in a fresh session without earlier runs' context."
        }
        (ThreadMode::Continue, true) => {
            "Each run continues this conversation, in its workspace and with its current model."
        }
        (ThreadMode::FreshSession, true) => {
            "Each run starts a fresh session in this thread, without earlier runs' context."
        }
    };
    if draft.thread_mode != ThreadMode::NewThread {
        field = field.child(thread(app, draft).key("thread").transition(motion::rise()));
    }
    field = field.child(hint(app, t(app, why, &[])));
    if draft.thread_mode != ThreadMode::NewThread {
        let why = "Deleting the thread also deletes this task.";
        field = field.child(hint(app, t(app, why, &[])));
    }
    labelled(app, label, field, None)
}

fn thread(app: &App, draft: &Draft) -> El {
    let store = app.get::<Store>();
    let threads = draft
        .project
        .as_deref()
        .map(|project| store.threads_of(&draft.environment, project))
        .unwrap_or_default();
    let title = |title: &str| match title.trim() {
        "" => t(app, "Untitled thread", &[]),
        title => title.to_owned(),
    };
    let options =
        threads.iter().map(|thread| ComboboxOption::new(&*thread.id, title(&thread.title)));
    let options: Vec<_> = options.collect();
    let mut select = SearchSelect::new("automation-thread", t(app, "Destination thread", &[]))
        .options(options)
        .placeholder(t(app, "Started by the first run", &[]))
        .search_placeholder(t(app, "Search all threads...", &[]))
        .empty(t(app, "No threads found.", &[]))
        .list_width(360.0)
        .on_change(|app, id, _| self::draft(app).thread = Some(id.into()));
    if let Some(thread) = &draft.thread {
        select = select.current(&**thread);
    }
    select.build(app)
}

fn delivery(app: &App, draft: &Draft) -> El {
    let context = "scheduled task delivery mode";
    let why = match draft.send_mode {
        SendMode::Queue => "Waits for the current turn to finish, then starts a new turn.",
        SendMode::Auto => {
            "Steers the current turn when it can take new input. Otherwise works like Queue, which starts a new turn when the thread is idle."
        }
    };
    let label = t_in(app, "how a scheduled task sends its prompt", "Delivery", &[]);
    let field = Select::new("automation-delivery", label.clone())
        .option("queue", t_in(app, context, "Queue", &[]))
        .option("auto", t_in(app, context, "Steer or start", &[]))
        .current(if draft.send_mode == SendMode::Queue { "queue" } else { "auto" })
        .fill_width()
        .on_change(|app, id, _| {
            self::draft(app).send_mode =
                if id == "auto" { SendMode::Auto } else { SendMode::Queue };
        })
        .build(app);
    labelled(
        app,
        label,
        col().w_full().gap(6.0).child(field).child(hint(app, t(app, why, &[]))),
        None,
    )
}

fn project(app: &App, draft: &Draft) -> El {
    let projects: Vec<_> = app
        .get::<Store>()
        .projects()
        .filter(|(id, _)| **id == draft.environment)
        .map(|(_, project)| project)
        .collect();
    let options = projects.iter().map(|project| {
        let option = ComboboxOption::new(&*project.id, project.title.clone());
        let twin = projects.iter().any(|p| p.title == project.title && p.id != project.id);
        if twin { option.detail(project.workspace_root.clone()) } else { option }
    });
    let mut select = SearchSelect::new("automation-project", t(app, "Project", &[]))
        .options(options.collect())
        .placeholder(t(app, "Select a project", &[]))
        .search_placeholder(t(app, "Search projects", &[]))
        .empty(t(app, "No matches found.", &[]))
        .on_change(|app, id, _| {
            self::draft(app).choose_project(id.into());
            find_branch(app);
        });
    if let Some(project) = &draft.project {
        select = select.current(&**project);
    }
    select.build(app)
}

fn workspace(app: &App, draft: &Draft) -> El {
    let kinds = [
        ("worktree", WorkspaceKind::Worktree, "Create a new worktree"),
        ("root", WorkspaceKind::Root, "Use the project checkout"),
        ("checkout", WorkspaceKind::Checkout, "Use a specific checkout"),
    ];
    let current = kinds.iter().find(|(_, kind, _)| *kind == draft.workspace);
    Select::new("automation-workspace", t(app, "Workspace", &[]))
        .items(kinds.map(|(id, _, label)| SelectOption::new(id, t(app, label, &[]))))
        .current(current.map_or("worktree", |(id, ..)| id))
        .fill_width()
        .on_change(move |app, picked, tx| {
            if let Some((_, kind, _)) = kinds.iter().find(|(id, ..)| *id == picked) {
                self::draft(app).workspace = *kind;
                tx.animated();
            }
        })
        .build(app)
}

fn base_branch(app: &App, editor: &Editor) -> El {
    let draft = &editor.draft;
    let label = t(app, "Base branch", &[]);
    let field = input(&draft.base_branch, label.clone(), FieldSize::Md)
        .placeholder(editor.branch.clone().unwrap_or_default())
        .on_edit(|app: &mut App| &mut self::draft(app).base_branch)
        .build(&app.kit)
        .key("base-branch");
    let origin = t3_ui::checkbox(
        app,
        "automation-from-origin",
        t(app, "Start from origin", &[]),
        draft.from_origin,
        |app, on, _| self::draft(app).from_origin = on,
    );
    let line = row()
        .w_full()
        .gap(14.0)
        .items_center()
        .child(col().grow(1.0).shrink().min_w(0.0).child(field))
        .child(origin);
    labelled(app, label, line, None)
}

fn model(app: &App, draft: &Draft) -> El {
    let bound = draft
        .thread
        .as_ref()
        .and_then(|thread| app.get::<Store>().shell(&draft.environment)?.thread(thread));
    let shown = match bound {
        Some(thread) => Some(thread.model_selection.clone()),
        None => shown_model(app, draft),
    };
    let current = shown.as_ref().map(|shown| format!("{}\n{}", shown.instance_id, shown.model));
    let providers = server::providers(app, &draft.environment);
    let options = providers.iter().filter(|provider| can_run(provider)).flat_map(|provider| {
        let group = provider.display_name.clone().unwrap_or_else(|| provider.driver.clone());
        let current = current.clone();
        provider.models.iter().filter_map(move |model| {
            let id = format!("{}\n{}", provider.instance_id, model.slug);
            let listed = !model.is_legacy || current.as_deref() == Some(&*id);
            listed.then(|| ComboboxOption::new(id, model.name.clone()).detail(group.clone()))
        })
    });
    let mut select = SearchSelect::new("automation-model", t(app, "Model", &[]))
        .options(options.collect())
        .placeholder(t(app, "Select a model", &[]))
        .search_placeholder(t(app, "Search models", &[]))
        .empty(t(app, "No matches found.", &[]))
        .width(260.0)
        .list_width(320.0)
        .disabled(draft.thread.is_some())
        .on_change(|app, id, _| {
            if let Some((instance, model)) = id.split_once('\n') {
                self::draft(app).model = Some(ModelSelection {
                    instance_id: instance.into(),
                    model: model.into(),
                    options: Value::Null,
                });
            }
        });
    if let Some(current) = &current {
        select = select.current(current.clone());
    }
    let mut line = row().w_full().gap(8.0).flex_wrap().items_center().child(select.build(app));
    if let Some(shown) = shown.filter(|_| draft.thread.is_none()) {
        line = line.children(traits(app, draft, &shown));
    }
    line
}

/// The chosen model's own options, such as its effort.
fn traits(app: &App, draft: &Draft, shown: &ModelSelection) -> Vec<El> {
    use server::ModelOptionDescriptor::{Boolean, Select as Choice};
    let model = server::provider(app, &draft.environment, &shown.instance_id)
        .and_then(|provider| provider.models.iter().find(|model| *model.slug == *shown.model));
    let Some(capabilities) = model.and_then(|model| model.capabilities.as_ref()) else {
        return Vec::new();
    };
    let chosen = |id: &str| {
        let options = shown.options.as_array()?;
        options.iter().find(|option| option["id"] == id).map(|option| option["value"].clone())
    };
    let set = |id: String| {
        let shown = shown.clone();
        move |app: &mut App, value: Value| {
            let mut options = shown.options.as_array().cloned().unwrap_or_default();
            options.retain(|option| option["id"] != *id);
            options.push(json!({ "id": id, "value": value }));
            let options = Value::Array(options);
            draft_model(app, ModelSelection { options, ..shown.clone() });
        }
    };
    let draw = |descriptor: &server::ModelOptionDescriptor| match descriptor {
        Choice { id, label, options, current_value, .. } => {
            let usual = options.iter().find(|option| option.is_default).map(|o| o.id.clone());
            let value = chosen(id).and_then(|value| value.as_str().map(str::to_owned));
            let current = value.or_else(|| current_value.clone()).or(usual).unwrap_or_default();
            let set = set(id.clone());
            Select::new(format!("automation-trait-{id}"), label.clone())
                .items(options.iter().map(|o| SelectOption::new(o.id.clone(), o.label.clone())))
                .placeholder(label.clone())
                .current(current)
                .width(132.0)
                .on_change(move |app, picked, _| set(app, picked.into()))
                .build(app)
        }
        Boolean { id, label, current_value, .. } => {
            let on = chosen(id).and_then(|value| value.as_bool()).or(*current_value);
            let set = set(id.clone());
            t3_ui::checkbox(
                app,
                format!("automation-trait-{id}"),
                label.clone(),
                on.unwrap_or(false),
                move |app, on, _| set(app, on.into()),
            )
        }
    };
    capabilities.option_descriptors.iter().map(draw).collect()
}

fn draft_model(app: &mut App, model: ModelSelection) {
    draft(app).model = Some(model);
}

/// The buttons that pick what starts a run.
pub fn mode_picker(app: &App, draft: &Draft, offers: Offers) -> El {
    let once = offers.once || draft.mode == Mode::Once;
    let modes: Vec<(Mode, &str)> = [
        (Mode::Fixed, "At a time"),
        (Mode::Once, "Once"),
        (Mode::Interval, "Every interval"),
        (Mode::Webhook, "On webhook"),
    ]
    .into_iter()
    .filter(|(mode, _)| *mode != Mode::Once || once)
    .collect();
    let labels: Vec<_> = modes.iter().map(|(_, label)| t(app, label, &[])).collect();
    let selected = modes.iter().position(|(mode, _)| *mode == draft.mode).unwrap_or(0);
    Segmented::new("automation-mode", &labels, selected)
        .on_change(move |app, index, tx| {
            self::draft(app).choose_mode(modes[index].0);
            tx.animated();
        })
        .build(app)
}

/// `{count} minutes` for a number that may be a fraction.
pub fn minutes(app: &App, count: &str) -> String {
    let count = count.trim().parse::<f64>().unwrap_or(0.0);
    let one = "{count, plural, one {minute} other {minutes}}";
    t(app, one, &[("count", Arg::from(count))])
}
