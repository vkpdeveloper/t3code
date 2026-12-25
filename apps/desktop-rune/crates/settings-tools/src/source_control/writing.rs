//! How agents write commits, pull requests and review guides, and how pull requests merge.

use rune::{El, TextEdit, Tx, row};
use t3_core::App;
use t3_prefs::server::{self, ServerProvider, ServerSettings, WritingStyle, WritingStyleMode};
use t3_prefs::types::{MergeMethod, ModelSelection};
use t3_settings_general::advanced;
use t3_ui::{CONTROL_WIDTH, FieldSize, Select, SettingsRow, SettingsSection, switch, text_area};

use super::state;
use crate::common::{muted, t};
use crate::model_select::{ModelSelect, runnable};
use crate::scope;

/// Instructions being typed; each saves when it loses the keyboard.
#[derive(Default)]
pub struct Drafts {
    commits: Option<TextEdit>,
    guides: Option<TextEdit>,
}

fn drafts(app: &mut App) -> &mut Drafts {
    &mut state(app).writing
}

fn environment_wide(app: &App) -> Option<String> {
    scope::project(app)?;
    Some(t(app, "Environment-wide setting. Select All projects to change it.", &[]))
}

type Toggle = fn(&mut ServerSettings, bool);

/// A switch row that saves to the chosen project or the server.
fn toggle_row(
    app: &App,
    key: &'static str,
    title: &str,
    about: &str,
    setting: &'static str,
    on: bool,
    set: Toggle,
) -> SettingsRow {
    let title = t(app, title, &[]);
    let control =
        switch(app, format!("{key}-switch"), &title, on, move |app: &mut App, on, tx: &mut Tx| {
            scope::update(app, tx, |settings| set(settings, on));
        });
    let row = SettingsRow::new(key, title).description(t(app, about, &[])).control(control);
    if !scope::is_changed(app, setting, on) {
        return row;
    }
    row.on_reset(move |app, tx| scope::reset(app, tx, setting, |settings| set(settings, false)))
}

pub fn repositories(app: &App) -> El {
    let settings = scope::settings(app);
    let in_project = scope::project(app).is_some();
    let about = if in_project {
        "Keeps this project's default branch current when the checkout has no local changes or commits."
    } else {
        "Keeps the default branch current when the checkout has no local changes or commits. \
         Projects can override it."
    };
    let pull = toggle_row(
        app,
        "automatic-pull",
        "Automatically pull",
        about,
        "defaultAutoPull",
        settings.default_auto_pull,
        |settings, on| settings.default_auto_pull = on,
    );
    let credits = toggle_row(
        app,
        "remove-agent-credits-on-merge",
        "Remove agent credits when merging",
        "Remove recognized agent credit lines from merge and squash messages on hosts that support \
         it, keeping human co-authors. Includes auto-merge. Excludes merge queues, stack merges, \
         and existing commits.",
        "removeAgentCreditsOnMerge",
        settings.remove_agent_credits_on_merge,
        |settings, on| settings.remove_agent_credits_on_merge = on,
    );
    let title = t(app, "Default merge method", &[]);
    let method = settings.pull_request_merge_method;
    let methods = [
        (MergeMethod::Merge, "Merge"),
        (MergeMethod::Squash, "Squash and merge"),
        (MergeMethod::Rebase, "Rebase and merge"),
    ];
    let select = Select::new("merge-method", title.clone())
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .option("", t(app, "Last selected", &[]))
        .current(method.as_ref().map_or("", |method| method.as_str()));
    let select = methods
        .iter()
        .fold(select, |select, (method, label)| select.option(method.as_str(), t(app, label, &[])))
        .on_change(move |app, chosen, tx| {
            let chosen = MergeMethod::ALL.iter().find(|method| method.as_str() == chosen).copied();
            scope::update(app, tx, |settings| settings.pull_request_merge_method = chosen);
        });
    let about = if in_project {
        "Pull requests in this project start with this method."
    } else {
        "Pull requests start with this method. Last selected reuses whatever you chose most \
         recently on this device."
    };
    let mut merge = SettingsRow::new("pull-request-merge-method", title)
        .description(t(app, about, &[]))
        .control(select.build(app));
    if scope::is_changed(app, "pullRequestMergeMethod", method.is_some()) {
        merge = merge.on_reset(|app, tx| {
            scope::reset(app, tx, "pullRequestMergeMethod", |settings| {
                settings.pull_request_merge_method = None;
            });
        });
    }
    SettingsSection::new(t(app, "Repositories", &[]))
        .row(pull.build(app))
        .row(credits.build(app))
        .row(merge.build(app))
        .rows(super::accounts::project_row(app))
        .build(app)
}

/// A few lines of instructions that save when the keyboard leaves them.
fn instructions(
    app: &App,
    key: &'static str,
    (label, hint): (String, &str),
    saved: &str,
    slot: fn(&mut Drafts) -> &mut Option<TextEdit>,
    current: Option<&TextEdit>,
    set: fn(&mut ServerSettings, String),
) -> El {
    let shown = current.cloned().unwrap_or_else(|| TextEdit::new(saved));
    let was = saved.to_owned();
    let area = text_area(&shown, label, 4, 12)
        .placeholder(t(app, hint, &[]))
        .on_edit(move |app: &mut App| slot(drafts(app)).get_or_insert_with(|| TextEdit::new(&*was)))
        .build(&app.kit)
        .key(key);
    let was = saved.to_owned();
    row().w_full().child(area).on_focus_within_change(
        move |app: &mut App, inside: bool, tx: &mut Tx| {
            let Some(typed) = (!inside).then(|| slot(drafts(app)).take()).flatten() else { return };
            let typed = typed.text.trim().to_owned();
            if typed != was {
                scope::update(app, tx, |settings| set(settings, typed.clone()));
            }
        },
    )
}

fn mode_words(mode: WritingStyleMode) -> (&'static str, &'static str) {
    match mode {
        WritingStyleMode::RepoConventions => (
            "Repository conventions",
            "Commit messages and pull request titles and descriptions match each project's history.",
        ),
        WritingStyleMode::ConventionalCommits => (
            "Conventional Commits",
            "Conventional Commit prefixes, with short pull request titles and descriptions.",
        ),
        WritingStyleMode::Custom => (
            "Custom instructions",
            "Your instructions shape commit messages and pull request titles and descriptions.",
        ),
    }
}

fn style_row(app: &App, style: &WritingStyle, drafts: &Drafts) -> El {
    let title = t(app, "Commit and pull request writing", &[]);
    let (_, about) = mode_words(style.mode);
    let select = Select::new("writing-style", title.clone())
        .size(FieldSize::Sm)
        .width(CONTROL_WIDTH)
        .current(style.mode.as_str());
    let select = WritingStyleMode::ALL
        .iter()
        .fold(select, |select, mode| select.option(mode.as_str(), t(app, mode_words(*mode).0, &[])))
        .on_change(|app, chosen, tx| {
            let chosen = WritingStyleMode::ALL.iter().find(|mode| mode.as_str() == chosen).copied();
            if let Some(mode) = chosen {
                scope::update(app, tx, |settings| {
                    settings.source_control_writing_style.mode = mode
                });
                tx.animated();
            }
        });
    let mut row = SettingsRow::new("source-control-writing-style", title)
        .description(t(app, about, &[]))
        .control(select.build(app));
    let defaults = WritingStyle::default();
    let differs =
        style.mode != defaults.mode || style.custom_instructions != defaults.custom_instructions;
    if scope::is_changed(app, "sourceControlWritingStyle", differs) {
        row = row.on_reset(|app, tx| {
            drafts_drop(app);
            scope::reset(app, tx, "sourceControlWritingStyle", |settings| {
                let style = &mut settings.source_control_writing_style;
                let defaults = WritingStyle::default();
                style.mode = defaults.mode;
                style.custom_instructions = defaults.custom_instructions;
            });
        });
    }
    if style.mode == WritingStyleMode::Custom {
        row = row.below(instructions(
            app,
            "writing-instructions",
            (t(app, "Custom commit and pull request instructions", &[]),
            "Keep commit subjects under 60 characters. Keep pull request descriptions short and plain."),
            &style.custom_instructions,
            |drafts| &mut drafts.commits,
            drafts.commits.as_ref(),
            |settings, typed| settings.source_control_writing_style.custom_instructions = typed,
        ));
    }
    row.build(app)
}

fn drafts_drop(app: &mut App) {
    let drafts = drafts(app);
    drafts.commits = None;
    drafts.guides = None;
}

fn writes_text(provider: &ServerProvider) -> bool {
    provider.rest.get("supportsTextGeneration").is_none_or(|able| able != false)
}

fn reads_code(provider: &ServerProvider) -> bool {
    writes_text(provider)
        && provider.rest.get("investigatesCheckout").is_some_and(|able| able == true)
}

/// A switch for a model of its own, and the model while it is on.
fn model_row(
    app: &App,
    environment: &str,
    key: &'static str,
    [title, switch_label, about]: [&str; 3],
    (current, candidates): (Option<&ModelSelection>, &[Option<&ModelSelection>]),
    wanted: fn(&ServerProvider) -> bool,
    set: fn(&mut ServerSettings, Option<ModelSelection>),
) -> El {
    let start = seed(app, environment, wanted, candidates);
    let able = server::providers(app, environment).iter().any(|it| wanted(it) && runnable(it));
    let picker = current.map(|current| {
        if !able {
            return muted(app, t(app, "No text generation providers available.", &[]));
        }
        ModelSelect::new(key, environment, Some(current))
            .only(wanted)
            .on_change(move |app, model, tx| {
                scope::update(app, tx, |settings| set(settings, Some(model.clone())));
            })
            .build(app)
    });
    let on = current.is_some();
    let toggle = switch(
        app,
        format!("{key}-switch"),
        t(app, switch_label, &[]),
        on,
        move |app: &mut App, on, tx: &mut Tx| {
            let model = start.clone().filter(|_| on);
            scope::update(app, tx, |settings| set(settings, model.clone()));
            tx.animated();
        },
    );
    let toggle = row().disabled(!on && !able).child(toggle);
    SettingsRow::new(key, t(app, title, &[]))
        .description(t(app, about, &[]))
        .control(row().gap(8.0).items_center().flex_wrap().children(picker).child(toggle))
        .build(app)
}

/// The first of `candidates` a wanted provider can run, else that provider's own first model.
fn seed(
    app: &App,
    environment: &str,
    wanted: fn(&ServerProvider) -> bool,
    candidates: &[Option<&ModelSelection>],
) -> Option<ModelSelection> {
    let usable = |model: &&ModelSelection| {
        server::provider(app, environment, &model.instance_id)
            .is_some_and(|provider| wanted(provider) && runnable(provider))
    };
    let chosen = candidates.iter().copied().flatten().find(usable).cloned();
    chosen.or_else(|| crate::model_select::first_model(app, environment, wanted))
}

pub fn section(app: &App, environment: &str) -> El {
    let settings = scope::settings(app);
    let drafts_now = &app.get::<super::SourceControl>().writing;
    let style = &settings.source_control_writing_style;
    let mut section = SettingsSection::new(t(app, "Commits & pull requests", &[]))
        .row(style_row(app, style, drafts_now));

    let guides = toggle_row(
        app,
        "review-guides",
        "Review guides (beta)",
        "Add a Guide tab to pull requests. An agent explains the changes and points out decisions \
         that need review.",
        "reviewGuidesEnabled",
        settings.review_guides_enabled,
        |settings, on| settings.review_guides_enabled = on,
    );
    section = section.row(guides.locked(environment_wide(app)).build(app));
    let writer = settings.source_control_writer_model_selection.as_ref();
    let text_model = Some(&settings.text_generation_model_selection);
    if settings.review_guides_enabled {
        let current = settings.review_guide_model_selection.as_ref();
        section = section.row(model_row(
            app,
            environment,
            "review-guide-model",
            [
                "Review guide model",
                "Use a separate review guide model",
                "Must be a coding agent: it reads the pull request over many steps. Off uses the \
             writer model, or Codex or Claude if that model is a text generator.",
            ],
            (current, &[writer, text_model]),
            reads_code,
            |settings, model| settings.review_guide_model_selection = model,
        ));
        let title = t(app, "Review guide instructions", &[]);
        let saved = &settings.review_guide_instructions;
        let mut row = SettingsRow::new("review-guide-instructions-row", title.clone())
            .description(t(
                app,
                "Your preferences for review guides: what to show first, dwell on, or skip. The \
                 guide's format and coverage stay the same.",
                &[],
            ))
            .below(instructions(
                app,
                "review-guide-instructions",
                (
                    title,
                    "Show service interfaces before implementations. Skip test files unless they \
                 change behavior. Keep summaries to two sentences.",
                ),
                saved,
                |drafts| &mut drafts.guides,
                drafts_now.guides.as_ref(),
                |settings, typed| settings.review_guide_instructions = typed,
            ));
        if scope::is_changed(app, "reviewGuideInstructions", !saved.is_empty()) {
            row = row.on_reset(|app, tx| {
                drafts_drop(app);
                scope::reset(app, tx, "reviewGuideInstructions", |settings| {
                    settings.review_guide_instructions.clear();
                });
            });
        }
        section = section.row(row.build(app));
    }

    let templates = {
        let title = t(app, "Follow pull request templates", &[]);
        let on = style.follow_change_request_templates;
        let default = WritingStyle::default().follow_change_request_templates;
        let control =
            switch(app, "templates-switch", &title, on, |app: &mut App, on, tx: &mut Tx| {
                scope::update(app, tx, |settings| {
                    settings.source_control_writing_style.follow_change_request_templates = on;
                });
            });
        let about = "Use the repository's pull request template when it has one.";
        let row = SettingsRow::new("follow-change-request-templates", title)
            .description(t(app, about, &[]))
            .control(control);
        // In a project the whole style is one override, reset from its first row.
        let row = if scope::project(app).is_none() && on != default {
            row.on_reset(move |app, tx| {
                scope::update(app, tx, |settings| {
                    settings.source_control_writing_style.follow_change_request_templates = default;
                });
            })
        } else {
            row
        };
        row.build(app)
    };
    let writer = model_row(
        app,
        environment,
        "source-control-writer-model",
        [
            "Source control writer model",
            "Use a separate source control writer model",
            "Model for commit messages, pull request text, and branch or bookmark names. When \
         disabled, use the text generation model configured for this environment.",
        ],
        (writer, &[text_model]),
        writes_text,
        |settings, model| settings.source_control_writer_model_selection = model,
    );
    let ids = ["follow-change-request-templates", "source-control-writer-model"];
    section.row(advanced(app, "writing", &ids, vec![templates, writer])).build(app)
}
