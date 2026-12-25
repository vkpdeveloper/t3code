//! What new threads start with.

use rune::{El, text};
use t3_core::App;
use t3_prefs::server::{self, ServerSettings, ThreadEnvMode};
use t3_prefs::t;
use t3_prefs::types::ModelSelection;
use t3_settings_tools::ModelSelect;
use t3_ui::{SettingsSection, font};

use crate::pages::scoped::{Scoped, choice, field};

pub fn section(app: &App) -> El {
    let scoped = Scoped::new(app);
    SettingsSection::new(t(app, "New threads", &[]))
        .row(model(app, &scoped))
        .row(workspace(app, &scoped))
        .build(app)
}

fn model(app: &App, scoped: &Scoped) -> El {
    let field = field!(default_model_selection);
    let used = |settings: &ServerSettings, environment: &str| -> Option<ModelSelection> {
        settings.default_model_selection.clone().or_else(|| automatic(app, environment))
    };
    let used: Vec<_> = scoped
        .targets
        .iter()
        .zip(scoped.read(app, ServerSettings::clone))
        .map(|(target, settings)| used(&settings, &target.environment))
        .collect();
    let mixed = used.windows(2).any(|pair| pair[0] != pair[1]);
    let current = used.first().cloned().flatten();
    let control = match scoped.environments().first() {
        Some(environment) if current.is_some() => {
            let change = scoped.clone();
            ModelSelect::new("default-model", environment, current.as_ref().filter(|_| !mixed))
                .on_change(move |app, model, tx| change.set(app, tx, field, Some(model)))
                .build(app)
        }
        _ => text(t(app, "No providers available", &[]))
            .font(font::BODY)
            .color(app.colors.text_muted),
    };
    scoped
        .row(app, "default-model", &t(app, "Model", &[]), "defaultModelSelection", field)
        .description(t(app, "Model for new threads in this project.", &[]))
        .control(control)
        .build(app)
}

/// The model a new thread gets when no default is set: the first one offered.
fn automatic(app: &App, environment: &str) -> Option<ModelSelection> {
    let preferences = server::model_preferences(app, environment);
    let ready = server::providers(app, environment).iter().filter(|provider| {
        provider.enabled
            && provider.installed
            && provider.auth.status != server::AuthStatus::Unauthenticated
            && provider.availability.as_deref() != Some("unavailable")
    });
    ready
        .filter_map(|provider| {
            let hidden = preferences.get(&provider.instance_id).map(|p| &p.hidden_models[..]);
            let listed = |slug: &String| !hidden.unwrap_or_default().contains(slug);
            let mut models = provider.models.iter().filter(|m| !m.is_legacy && listed(&m.slug));
            let first = models.clone().find(|model| model.is_default).or_else(|| models.next())?;
            Some(ModelSelection {
                instance_id: provider.instance_id.clone(),
                model: first.slug.clone(),
                options: None,
            })
        })
        .next()
}

fn workspace(app: &App, scoped: &Scoped) -> El {
    let field = field!(default_thread_env_mode);
    let shown = scoped.shown(app, field.get);
    let options = vec![
        (ThreadEnvMode::Local, t(app, "Current checkout", &[])),
        (ThreadEnvMode::Worktree, t(app, "New worktree", &[])),
    ];
    let current = (!shown.mixed).then(|| shown.value.unwrap_or_default());
    let change = scoped.clone();
    let label = t(app, "Default workspace", &[]);
    let select = choice(
        app,
        "new-threads",
        &label,
        options,
        current.as_ref(),
        180.0,
        move |app, mode, tx| change.set(app, tx, field, Some(mode)),
    );
    scoped
        .row(app, "new-threads", &t(app, "Workspace", &[]), "defaultThreadEnvMode", field)
        .description(t(app, "Where new threads in this project start.", &[]))
        .control(select)
        .build(app)
}
