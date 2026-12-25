//! The bot that lives on the desktop.

use std::collections::BTreeMap;

use rune::{Cx, El, Tx};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, Navigate};
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{client, t};
use t3_rpc::{StreamEvent, Subscription};
use t3_sidebar_chrome as chrome;

use super::{nested, page};
use crate::rows::{choice, device, device_switch, device_toggle, field, section};

const PAGE: Route = Route::Settings("pet");

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bot {
    id: String,
    name: String,
    morning_brief: Option<Value>,
}

/// Every connected server's bots, followed while the page is open.
#[derive(Default)]
struct Bots(BTreeMap<EnvironmentId, (Vec<Bot>, Option<Subscription>)>);

pub fn register(app: &mut App) {
    app.insert(Bots::default());
    app.on::<Navigate>(|app, _, Navigate(route)| {
        app.get_mut::<Bots>().0.clear();
        if *route == PAGE {
            for environment in app.environments.keys().cloned().collect::<Vec<_>>() {
                follow(app, environment);
            }
        }
    });
    app.on::<Connected>(|app, _, Connected(environment)| {
        if app.route == PAGE {
            follow(app, environment.clone());
        }
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        app.get_mut::<Bots>().0.remove(environment);
    });
}

fn follow(app: &mut App, environment: EnvironmentId) {
    #[derive(Deserialize)]
    struct List {
        bots: Vec<Bot>,
    }
    let from = environment.clone();
    let on = move |app: &mut App, tx: &mut Tx, event: StreamEvent| {
        let StreamEvent::Values(values) = event else { return };
        // Each value is the whole list.
        let list = values.into_iter().last().map(serde_json::from_value::<List>);
        let kept = app.get_mut::<Bots>().0.get_mut(&from);
        if let (Some(Ok(list)), Some((bots, _))) = (list, kept) {
            *bots = list.bots;
            tx.animated();
        }
    };
    let live = app.subscribe(&environment, "bots.subscribe", json!({}), on);
    app.get_mut::<Bots>().0.insert(environment, (Vec::new(), live));
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let settings = client::settings(app);
    let mut rows =
        vec![device_toggle(app, "desktop-pet", field!(desktop_pets_enabled), false).build(app)];
    let machines = chrome::environments(app);
    let all = &app.get::<Bots>().0;
    let several = all.values().filter(|(bots, _)| !bots.is_empty()).count() > 1;
    let listed = all.iter().flat_map(|(environment, (bots, _))| {
        bots.iter().map(move |bot| (format!("{environment}:{}", bot.id), environment, bot))
    });
    let bots: Vec<_> = listed.collect();
    let saved = settings.desktop_pet_key.as_ref();
    let chosen = bots.iter().find(|(key, ..)| Some(key) == saved).or_else(|| bots.first());
    let Some((key, _, bot)) = chosen.filter(|_| settings.desktop_pets_enabled) else {
        return page([section(app, "Desktop pet", rows)]);
    };
    let options = bots.iter().map(|(key, environment, bot)| {
        let machine = machines.iter().find(|machine| machine.id == **environment);
        let label = match machine.filter(|_| several) {
            Some(machine) => {
                let names = [("name", (&*bot.name).into()), ("machine", (&*machine.label).into())];
                t(app, "{name} on {machine}", &names)
            }
            None => bot.name.clone(),
        };
        (key.clone(), label)
    });
    let current = Some(key.clone());
    let control =
        choice(app, "desktop-pet-bot", options.collect(), current, 192.0, false, |app, key, tx| {
            client::update(app, tx, |settings| settings.desktop_pet_key = Some(key));
        });
    let which = device(app, "desktop-pet-bot", field!(desktop_pet_key)).control(control);
    rows.push(nested(app, which.build(app)));
    let speaks = device_switch(
        app,
        "pets-speak-replies",
        "Only answers to something you said to the pet, and only their first part.",
        field!(pets_speak_replies),
    );
    rows.push(nested(app, speaks));
    if bot.morning_brief.is_some() {
        let brief = device_toggle(app, "pets-speak-brief", field!(pets_speak_brief), false);
        rows.push(nested(app, brief.build(app)));
    }
    page([section(app, "Desktop pet", rows)])
}
