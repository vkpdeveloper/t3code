//! What new threads start with, when they snooze and settle, and how their titles are written.

use rune::{Cx, El, Tx, text};
use t3_core::{App, EnvironmentId};
use t3_prefs::server::{ResponseStreaming, RuntimeMode, ServerSettings, ThreadEnvMode};
use t3_prefs::types::ModelSelection;
use t3_prefs::{t, t_in};
use t3_ui::{CONTROL_WIDTH, FieldSize, Select, Toggle, font, input, text_area};

use super::{page, snooze};
use crate::index;
use crate::models::{self, ModelSelect};
use crate::rows::{
    Field, Scoped, advanced, choice, draft, drafting, field, mixed_word, number, section,
    take_draft,
};
use crate::scope;

const BASE_DIRECTORY: &str = "add-project-starts-in";
const TITLES: &str = "thread-title-instructions";

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let scoped = Scoped::new(app);
    let mut sections = vec![
        section(app, "New projects", new_projects(app, &scoped)),
        section(app, "New threads", new_threads(app, &scoped)).key("project-defaults"),
    ];
    if !scoped.in_project() {
        sections.push(section(app, "Snooze", [snooze::view(app, &scoped)]));
    }
    sections.push(section(app, "Usage limits", usage_limits(app, &scoped)));
    if !scoped.targets.is_empty() {
        sections.push(section(app, "Auto-settle", auto_settle(app, &scoped)));
    }
    sections.push(section(app, "Text generation", text_generation(app, &scoped)));
    page(sections)
}

fn environments(scoped: &Scoped) -> Vec<EnvironmentId> {
    let mut found: Vec<EnvironmentId> = Vec::new();
    for target in &*scoped.targets {
        if !found.contains(&target.environment) {
            found.push(target.environment.clone());
        }
    }
    found
}

/// Text that is saved when the field is left.
fn save_text(
    scoped: &Scoped,
    key: &'static str,
    field: Field<ServerSettings, String>,
) -> impl Fn(&mut App, &mut Tx) + Clone + 'static {
    let scoped = scoped.clone();
    move |app, tx| {
        let Some(typed) = take_draft(app, key) else { return };
        let shown = scoped.shown(app, field);
        let typed = typed.trim();
        if typed != shown.value || shown.mixed && !typed.is_empty() {
            scoped.set(app, tx, field, typed.to_owned());
        }
    }
}

fn new_projects(app: &App, scoped: &Scoped) -> Vec<El> {
    let folder = field!(ServerSettings, add_project_base_directory);
    let shown = scoped.shown(app, folder);
    let saved = if shown.mixed { String::new() } else { shown.value };
    let commit = save_text(scoped, BASE_DIRECTORY, folder);
    let field = input(
        &draft(app, BASE_DIRECTORY, &saved),
        index::title(app, BASE_DIRECTORY),
        FieldSize::Sm,
    )
    .placeholder(if shown.mixed { mixed_word(app) } else { "~/".into() })
    .on_edit(drafting(BASE_DIRECTORY.into(), saved))
    .on_submit(commit.clone())
    .on_blur(commit)
    .build(&app.kit)
    .key("add-project-field");
    let about = "Leave empty to use \"~/\" when the Add Project browser opens.";
    vec![
        scoped
            .row(app, BASE_DIRECTORY, "addProjectBaseDirectory", folder)
            .description(t(app, about, &[]))
            .control(rune::row().w(CONTROL_WIDTH).child(field.w_full()))
            .build(app),
        scoped
            .switch(
                app,
                "ghq-clone-layout",
                "ghqCloneLayout",
                "Clones go to github.com/owner/repo under the folder above, like ghq.",
                field!(ghq_clone_layout),
            )
            .build(app),
    ]
}

fn nothing(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::BODY).color(app.colors.text_muted).wrap().max_w(280.0)
}

fn new_threads(app: &App, scoped: &Scoped) -> Vec<El> {
    let environments = environments(scoped);
    let mut rows = vec![default_model(app, scoped, &environments)];
    if !scoped.in_project() {
        rows.push(fallback_model(app, scoped, &environments));
    }
    rows.push(permissions(app, scoped));
    rows.push(workspace(app, scoped));
    rows
}

fn default_model(app: &App, scoped: &Scoped, environments: &[EnvironmentId]) -> El {
    let set = field!(ServerSettings, default_model_selection);
    let used: Vec<_> = scoped
        .targets
        .iter()
        .zip(scoped.read(app, |settings| settings.clone()))
        .map(|(target, settings)| models::effective(app, &target.environment, &settings))
        .collect();
    let mixed = used.windows(2).any(|pair| pair[0] != pair[1]);
    let automatic = scoped.read(app, set.get).iter().all(Option::is_none);
    let words =
        mixed.then(|| if automatic { t(app, "Automatic (mixed)", &[]) } else { mixed_word(app) });
    let change = scoped.clone();
    let picker = ModelSelect::new(
        "default-model",
        environments,
        used.into_iter().next().flatten(),
        move |app, model, tx| change.set(app, tx, set, Some(model)),
    )
    .instead(words);
    let about = if scoped.in_project() {
        "Model for new threads in this project."
    } else if automatic && !scoped.targets.is_empty() {
        "Default model for new threads, selected automatically. Projects can override it."
    } else {
        "Default model for new threads. Projects can override it."
    };
    let control = if picker.is_empty(app) {
        nothing(app, "No providers available")
    } else {
        picker.build(app)
    };
    scoped
        .row(app, "default-model", "defaultModelSelection", set)
        .description(t(app, about, &[]))
        .control(control)
        .build(app)
}

fn fallback_model(app: &App, scoped: &Scoped, environments: &[EnvironmentId]) -> El {
    let set = field!(ServerSettings, fallback_model_selection);
    let shown = scoped.shown(app, set);
    let words = if shown.mixed {
        Some(mixed_word(app))
    } else {
        shown.value.is_none().then(|| t_in(app, "no fallback model", "None", &[]))
    };
    let change = scoped.clone();
    let picker =
        ModelSelect::new("fallback-model", environments, shown.value, move |app, model, tx| {
            change.set(app, tx, set, Some(model));
        })
        .instead(words);
    let about = "Used for new threads when the default model's provider is out of usage.";
    let control = if picker.is_empty(app) {
        nothing(app, "No providers available")
    } else {
        picker.build(app)
    };
    scoped
        .row(app, "fallback-model", "fallbackModelSelection", set)
        .description(t(app, about, &[]))
        .control(control)
        .build(app)
}

fn permissions(app: &App, scoped: &Scoped) -> El {
    let set = field!(ServerSettings, default_runtime_mode);
    let shown = scoped.shown(app, set);
    let modes = [
        (
            RuntimeMode::ApprovalRequired,
            t_in(app, "permission mode, agent asks before acting", "Supervised", &[]),
            "Ask before commands and file changes.",
        ),
        (
            RuntimeMode::AutoAcceptEdits,
            t(app, "Auto-accept edits", &[]),
            "Auto-approve edits, ask before other actions.",
        ),
        (
            RuntimeMode::Auto,
            t_in(app, "permission mode, provider approves routine actions", "Auto", &[]),
            "Supported providers approve routine actions; others still ask.",
        ),
        (
            RuntimeMode::FullAccess,
            t(app, "Full access", &[]),
            "Allow commands and edits without prompts.",
        ),
    ];
    let id = "default-permissions";
    let mut select = Select::new(format!("{id}-select"), index::title(app, id))
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .placeholder(mixed_word(app));
    for (at, (mode, label, about)) in modes.iter().enumerate() {
        let option = t3_ui::SelectOption::new(at.to_string(), label).detail(t(app, about, &[]));
        select = select.item(option);
        if !shown.mixed && shown.value == *mode {
            select = select.current(at.to_string());
        }
    }
    let modes = modes.map(|(mode, ..)| mode);
    let change = scoped.clone();
    let select = select.on_change(move |app, at, tx| {
        if let Some(mode) = at.parse::<usize>().ok().and_then(|at| modes.get(at)) {
            change.set(app, tx, set, *mode);
        }
    });
    let about = if scoped.in_project() {
        "Permissions for new threads in this project."
    } else {
        "Default permissions for new threads. Projects can override them."
    };
    scoped
        .row(app, id, "defaultRuntimeMode", set)
        .description(t(app, about, &[]))
        .control(select.build(app))
        .build(app)
}

fn workspace(app: &App, scoped: &Scoped) -> El {
    let set = field!(ServerSettings, default_thread_env_mode);
    let shown = scoped.shown(app, set);
    let options = vec![
        (ThreadEnvMode::Local, t(app, "Current checkout", &[])),
        (ThreadEnvMode::Worktree, t(app, "New worktree", &[])),
    ];
    let current = (!shown.mixed).then(|| shown.value.unwrap_or_default());
    let change = scoped.clone();
    let select = choice(app, "new-threads", options, current, false, move |app, mode, tx| {
        change.set(app, tx, set, Some(mode));
    });
    let about = if scoped.in_project() {
        "Where new threads in this project start."
    } else {
        "Where new threads start. Projects and their t3.json can override it."
    };
    scoped
        .row(app, "new-threads", "defaultThreadEnvMode", set)
        .description(t(app, about, &[]))
        .control(select)
        .build(app)
}

fn usage_limits(app: &App, scoped: &Scoped) -> Vec<El> {
    let switch = |id, wire, about, field| scoped.switch(app, id, wire, about, field).build(app);
    vec![
        switch(
            "auto-resume-limited-threads",
            "autoResumeLimitedThreads",
            "Automatically resume threads when their usage limits reset. You can cancel auto-resume in each thread.",
            field!(auto_resume_limited_threads),
        ),
        switch(
            "snooze-limited-threads",
            "snoozeLimitedThreads",
            "Snooze threads until their usage limits reset. Enable auto-resume to continue the agent after the reset.",
            field!(snooze_limited_threads),
        ),
    ]
}

fn auto_settle(app: &App, scoped: &Scoped) -> Vec<El> {
    const INACTIVE: &str = "auto-settle-inactive-threads";
    const DAYS: &str = "sidebarAutoSettleAfterDays";
    let merged = scoped.switch(
        app,
        "auto-settle-merged-threads",
        "sidebarAutoSettleOnMerge",
        "Settle a thread when its pull request merges. Closed pull requests still settle automatically.",
        field!(sidebar_auto_settle_on_merge),
    );
    let days = field!(ServerSettings, sidebar_auto_settle_after_days);
    let shown = scoped.shown(app, days);
    let change = scoped.clone();
    let usual = ServerSettings::default().sidebar_auto_settle_after_days;
    let control = Toggle::new(
        format!("{INACTIVE}-switch"),
        index::title(app, INACTIVE),
        shown.value.is_some(),
    )
    .mixed(shown.mixed)
    .hide_label()
    .on_change(move |app, on, tx| {
        change.set(app, tx, days, if on { usual } else { None });
    })
    .switch(app);
    let about = "Sidebar threads with no activity for this long settle automatically.";
    let inactive =
        scoped.row(app, INACTIVE, DAYS, days).description(t(app, about, &[])).control(control);
    let mut rows = vec![merged.build(app), inactive.build(app)];
    let Some(after) = shown.value else { return rows };
    let id = "days-before-auto-settle";
    let change = scoped.clone();
    let field = number(
        app,
        id.into(),
        &index::title(app, id),
        (!shown.mixed).then_some(after as u32),
        1..=90,
        72.0,
        move |app, count, tx| change.set(app, tx, days, Some(count.into())),
    );
    let about = "Any new activity un-settles a thread automatically.";
    rows.push(
        crate::rows::named(app, id)
            .description(t(app, about, &[]))
            .locked(scoped.locked(app, DAYS))
            .control(field)
            .build(app),
    );
    let has_scope = |target: &scope::Target| {
        t3_prefs::server::capability(app, &target.environment, "threadAutoSettlementScope")
    };
    if scoped.targets.iter().all(has_scope) {
        rows.push(
            scoped
                .switch(
                    app,
                    "keep-threads-with-pull-requests",
                    "sidebarAutoSettleKeepPullRequests",
                    "Inactivity does not settle threads with a pull request. Merge and close still do.",
                    field!(sidebar_auto_settle_keep_pull_requests),
                )
                .build(app),
        );
    }
    rows
}

fn text_generation(app: &App, scoped: &Scoped) -> Vec<El> {
    let suggestions = scoped.switch(
        app,
        "prompt-suggestions",
        "promptSuggestionsEnabled",
        "Show a predicted next message in the empty composer after a turn, for providers that support it. Tab uses it on web and desktop, Space on mobile. Each is an extra cached request on your plan. Open threads may need a restart to pick up a change.",
        field!(prompt_suggestions_enabled),
    );
    let more = vec![title_instructions(app, scoped), streaming(app, scoped)];
    vec![
        text_model(app, scoped),
        suggestions.build(app),
        advanced(app, "threads", &[TITLES, "response-streaming"], more),
    ]
}

fn text_model(app: &App, scoped: &Scoped) -> El {
    let set: Field<ServerSettings, ModelSelection> = field!(text_generation_model_selection);
    let shown = scoped.shown(app, set);
    let environments = environments(scoped);
    let change = scoped.clone();
    let picker = ModelSelect::new(
        "text-generation-model",
        &environments,
        (!scoped.targets.is_empty()).then_some(shown.value),
        move |app, model, tx| change.set(app, tx, set, model),
    )
    .for_text()
    .instead(shown.mixed.then(|| mixed_word(app)));
    let control = if scoped.targets.is_empty() {
        nothing(app, "Connect an environment to choose its text generation model.")
    } else if !picker.has_options(app) {
        nothing(app, "No text generation providers available.")
    } else {
        picker.build(app)
    };
    let about = "For thread titles and other generated text. Source control has its own setting. Text generators from Providers also appear here.";
    scoped
        .row(app, "text-generation-model", "textGenerationModelSelection", set)
        .description(t(app, about, &[]))
        .control(control)
        .build(app)
}

fn title_instructions(app: &App, scoped: &Scoped) -> El {
    let set = field!(ServerSettings, thread_title_instructions);
    let shown = scoped.shown(app, set);
    let placeholder = if shown.mixed {
        "Mixed. Enter instructions to apply to all selected targets."
    } else {
        "Keep titles to a few words. Lead with the main subject."
    };
    let saved = if shown.mixed { String::new() } else { shown.value };
    let area = text_area(&draft(app, TITLES, &saved), index::title(app, TITLES), 4, 10)
        .placeholder(t(app, placeholder, &[]))
        .on_edit(drafting(TITLES.into(), saved))
        .on_blur(save_text(scoped, TITLES, set))
        .build(&app.kit)
        .key("thread-title-field");
    let about = "Appended to the prompt for new and regenerated thread titles.";
    let row =
        scoped.row(app, TITLES, "threadTitleInstructions", set).description(t(app, about, &[]));
    if scoped.locked(app, "threadTitleInstructions").is_some() {
        return row.build(app);
    }
    row.below(rune::row().w_full().child(area.w_full())).build(app)
}

fn streaming(app: &App, scoped: &Scoped) -> El {
    let set = field!(ServerSettings, response_streaming_mode);
    let shown = scoped.shown(app, set);
    let options = vec![
        (ResponseStreaming::Turn, t(app, "Wait for the full response", &[])),
        (ResponseStreaming::Paragraph, t(app, "Show finished paragraphs", &[])),
    ];
    let about = match shown.value {
        _ if shown.mixed => "The selected targets use different streaming modes.",
        ResponseStreaming::Turn => "Text appears once the agent finishes its turn.",
        ResponseStreaming::Paragraph => {
            "Each paragraph or code block appears as soon as it is complete."
        }
    };
    let change = scoped.clone();
    let current = (!shown.mixed).then_some(shown.value);
    let select =
        choice(app, "response-streaming", options, current, false, move |app, mode, tx| {
            change.set(app, tx, set, mode);
        });
    scoped
        .row(app, "response-streaming", "responseStreamingMode", set)
        .description(t(app, about, &[]))
        .control(select)
        .build(app)
}
