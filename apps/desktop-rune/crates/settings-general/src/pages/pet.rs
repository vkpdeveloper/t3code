//! The bot that lives on the desktop.

use std::collections::BTreeMap;
use std::time::Duration;

use rune::privacy::{self, Permission, PermissionStatus};
use rune::{Cx, El, Tx, row, text};
use serde::Deserialize;
use serde_json::{Value, json};
use t3_core::intent::{Connected, Disconnected, ModalChanged};
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::{client, server, t, t_in};
use t3_rpc::{StreamEvent, Subscription};
use t3_sidebar_chrome as chrome;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, SettingsRow, after, font, icon, motion};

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

/// What the system said last about the microphone.
struct Microphone {
    status: PermissionStatus,
    /// The visit of the page that keeps asking. An older one stops.
    visit: u32,
}

pub fn register(app: &mut App) {
    app.insert(Bots::default());
    app.insert(Microphone { status: PermissionStatus::Unsupported, visit: 0 });
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        app.get_mut::<Bots>().0.clear();
        if *route == Some(PAGE) {
            let visit = app.get::<Microphone>().visit + 1;
            app.get_mut::<Microphone>().visit = visit;
            follow_microphone(app, None, visit);
            for environment in app.environments.keys().cloned().collect::<Vec<_>>() {
                follow(app, environment);
            }
        }
    });
    app.on::<Connected>(|app, _, Connected(environment)| {
        if app.shows(&PAGE) {
            follow(app, environment.clone());
        }
    });
    app.on::<Disconnected>(|app, _, Disconnected(environment)| {
        app.get_mut::<Bots>().0.remove(environment);
    });
}

fn follow(app: &mut App, environment: EnvironmentId) {
    if !server::settings(app, &environment).bots_enabled {
        return;
    }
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

/// Asks again while the page is open, as the answer may be given in the system's own settings.
fn follow_microphone(app: &mut App, tick: Option<&mut Tx>, visit: u32) {
    const EVERY: Duration = Duration::from_millis(1500);
    if !app.shows(&PAGE) || app.get::<Microphone>().visit != visit {
        return;
    }
    let status = privacy::status(Permission::Microphone);
    let known = &mut app.get_mut::<Microphone>().status;
    let changed = std::mem::replace(known, status) != status;
    // Opening the page must commit the navigation even if the permission stayed the same.
    if let Some(tx) = tick {
        if changed {
            tx.animated();
        } else {
            tx.live_only();
        }
    }
    // Only macOS keeps an answer for each app.
    if status.is_supported() {
        after(app, EVERY, move |app, tx| follow_microphone(app, Some(tx), visit));
    }
}

fn allow_microphone(app: &mut App, _: &mut Tx) {
    match app.get::<Microphone>().status {
        PermissionStatus::NotDetermined => privacy::request(Permission::Microphone, |_| {}),
        // The system asks only once.
        _ => _ = privacy::open_privacy_settings(Permission::Microphone),
    }
}

fn permissions(app: &App) -> El {
    let c = &app.colors;
    let status = app.get::<Microphone>().status;
    let control = if status.is_granted() || !status.is_supported() {
        row()
            .key("microphone-allowed")
            .gap(6.0)
            .items_center()
            .child(icon(Icon::Check, 14.0).color(c.success))
            .child(
                text(t_in(app, "permission status", "Allowed", &[]))
                    .font(font::SMALL)
                    .color(c.success),
            )
            .transition(motion::pop())
    } else {
        Button::new(t_in(app, "verb, grant a permission", "Allow", &[]))
            .key("microphone-allow")
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .on_press(allow_microphone)
            .build(app)
    };
    let words = t(app, "Lets you talk to it by holding it down.", &[]);
    let microphone = SettingsRow::new("pet-microphone", t(app, "Microphone", &[]))
        .description(words)
        .control(control);
    section(app, "Permissions", vec![microphone.build(app)])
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
        return page([section(app, "", rows), permissions(app)]);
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
        choice(app, "desktop-pet-bot", options.collect(), current, false, |app, key, tx| {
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
    page([section(app, "", rows), permissions(app)])
}
