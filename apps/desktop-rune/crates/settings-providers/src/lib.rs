//! Settings > Providers: the coding agents of an environment, their accounts and models, and the
//! services that write short text.

mod accounts;
mod add;
mod add_view;
mod address;
mod advanced;
mod catalog;
mod chatgpt;
mod codex;
mod colour;
mod custom_model;
mod custom_model_view;
mod editor;
mod fields;
mod form;
mod generators;
mod generators_view;
mod instances;
mod list;
mod models;
mod models_view;
mod page;
mod policy;
mod registry;
mod scoped;
mod secret;
mod sessions;
mod setup;
mod sign_in;
mod status;
mod updates;
mod usage_sources;
mod variables;
mod wizard;

use t3_core::{App, Slot, intent};
use t3_prefs::server::{ProvidersChanged, ServerConfigChanged, ServerSettingsChanged};
use t3_settings_general::ScopeChanged;

pub use page::show;

pub fn register(app: &mut App) {
    app.insert(accounts::Accounts::default());
    app.insert(add::Adding::default());
    app.insert(chatgpt::Adding::default());
    app.insert(codex::Choice::default());
    app.insert(colour::Picking::default());
    app.insert(fields::Fields::default());
    app.insert(generators::Generators::default());
    app.insert(models_view::Models::default());
    app.insert(page::Page::default());
    app.insert(secret::Checks::default());
    app.insert(secret::Secrets::default());
    app.insert(sessions::Sessions::default());
    app.insert(updates::Updates::default());
    app.insert(usage_sources::Adding::default());
    app.insert(variables::Variables::default());
    app.fill(Slot::Settings("providers"), page::view);

    app.on::<intent::Connected>(|app, _, _| page::sync(app));
    app.on::<intent::Disconnected>(|app, _, gone| {
        page::forget_saves(app, &gone.0);
        accounts::forget(app, &gone.0);
        sessions::forget(app, &gone.0);
        updates::forget(app, &gone.0);
        page::sync(app);
    });
    app.on::<t3_prefs::server::ProviderSave>(|app, _, result| page::saved(app, result));
    app.on::<ScopeChanged>(|app, _, _| page::sync(app));
    app.on::<ProvidersChanged>(|app, _, _| page::sync(app));
    app.on::<ServerSettingsChanged>(|app, _, _| page::sync(app));
    app.on::<ServerConfigChanged>(|app, _, _| page::sync(app));
}
