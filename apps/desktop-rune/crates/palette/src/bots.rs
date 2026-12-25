//! The bots of each connected machine, followed once the palette has been opened.

use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route, StreamEvent, Subscription, ThreadRef, intent::Navigate};
use t3_prefs::server;
use t3_store::Id;

use crate::new_thread::{default_model, failed};
use crate::state::{palette, palette_mut, refresh};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bot {
    pub id: Id,
    pub name: String,
    pub thread_id: Id,
}

pub struct Bots {
    _stream: Subscription,
    pub list: Vec<Bot>,
}

/// Follows the bots of machines that have them on.
pub fn follow(app: &mut App) {
    let wanted: Vec<EnvironmentId> = app
        .environments
        .keys()
        .filter(|id| !palette(app).bots.contains_key(*id) && server::settings(app, id).bots_enabled)
        .cloned()
        .collect();
    for environment in wanted {
        let home = environment.clone();
        let heard = move |app: &mut App, _: &mut Tx, event| {
            let StreamEvent::Values(mut values) = event else { return };
            let Some(Value::Array(bots)) = values.pop().map(|mut last| last["bots"].take()) else {
                return;
            };
            if let Some(held) = palette_mut(app).bots.get_mut(&home) {
                held.list =
                    bots.into_iter().filter_map(|bot| serde_json::from_value(bot).ok()).collect();
                refresh(app, false);
            }
        };
        if let Some(stream) = app.subscribe(&environment, "bots.subscribe", json!({}), heard) {
            let bots = Bots { _stream: stream, list: Vec::new() };
            palette_mut(app).bots.insert(environment, bots);
        }
    }
}

/// Opens a chat with the bot that makes bots.
pub fn start_maker(app: &mut App, tx: &mut Tx, environment: &EnvironmentId) {
    let project = crate::new_thread::current_project(app).filter(|(home, _)| home == environment);
    let project = project.map(|(_, project)| project.id.to_string()).unwrap_or_default();
    let Some(model) = default_model(app, environment, &project) else {
        let title = t3_prefs::t(app, "No provider available", &[]);
        return t3_ui::toast(app, tx, t3_ui::Toast::error(title));
    };
    let home = environment.clone();
    let input = json!({ "modelSelection": model });
    app.call(environment, "bots.startMaker", input, move |app, tx, answer| match answer {
        Ok(value) => {
            let thread = value["threadId"].as_str().unwrap_or_default().into();
            let thread = ThreadRef { environment: home, thread };
            app.emit(tx, Navigate(Route::Thread(thread)));
        }
        Err(error) => failed(app, tx, "Unable to run command", &error),
    });
}
