//! Where speech goes to become text.

use rune::{El, Tx, text};
use serde::Deserialize;
use t3_core::{App, EnvironmentId};
use t3_prefs::{server, t, t_in};
use t3_ui::{
    Brand, Button, ButtonKind, ButtonSize, ComboboxOption, Icon, MenuItem, Placement, SearchSelect,
    font, menu,
};

use super::keys::{self, Purpose};
use super::models::quiet;
use super::{VoicePage, state};
use crate::http::{self, Body, SHORT};
use crate::pages::on_open;
use crate::pages::scoped::device_row;
use crate::voice::cloud_label;
use crate::voice::consent::{self, Destination};

pub const DEFAULT_ROUTER_MODEL: &str = "openai/whisper-large-v3-turbo";
const PROVIDERS: [&str; 4] = ["openai", "xai", "openrouter", "elevenlabs"];

#[derive(Default)]
pub enum Listed {
    #[default]
    Loading,
    Failed,
    Ready(Vec<Cloud>),
}

#[derive(Clone, Deserialize)]
pub struct Cloud {
    id: String,
    name: String,
}

pub fn brand_of(provider: &str) -> Brand {
    match provider {
        "openai" => Brand::OpenAi,
        "xai" => Brand::Xai,
        "openrouter" => Brand::OpenRouter,
        _ => Brand::ElevenLabs,
    }
}

/// Servers by name, so lists keep their order.
pub fn servers(app: &App) -> Vec<(EnvironmentId, String)> {
    let all = app.environments.iter().map(|(id, found)| (id.clone(), found.label.clone()));
    let mut all: Vec<_> = all.collect();
    all.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    all
}

/// "OpenAI via Workshop", with the server quieter, as a button that opens a list.
pub struct Trigger {
    pub key: &'static str,
    pub label: String,
    pub name: String,
    pub via: Option<String>,
    pub icon: Option<Icon>,
    pub brand: Option<Brand>,
}

impl Trigger {
    pub fn build(self, app: &App) -> El {
        let mut button = Button::new(self.name)
            .key(self.key)
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Sm)
            .chevron();
        if let Some(icon) = self.icon {
            button = button.lead(icon);
        }
        if let Some(brand) = self.brand {
            button = button.lead_el(t3_ui::brand(app, brand, 14.0));
        }
        if let Some(server) = self.via {
            let via = format!("via {server}");
            let quiet = text(via).font(font::SMALL).color(app.colors.text_muted).truncate();
            button = button.trail_el(quiet.shrink());
        }
        button.build(app).max_w(320.0).a11y_value(self.label)
    }
}

pub fn row(app: &App) -> El {
    let choice = consent::choice(app);
    let default = choice.is_none().then(|| consent::local_default(app)).flatten();
    let unset = choice.is_none();
    let chosen = choice.flatten();
    let label = |id: &str| app.environments.get(id).map(|found| found.label.clone());
    let place = chosen.as_ref().and_then(|to| label(to.environment()));
    let default = default.and_then(|to| label(to.environment()));
    let gone = || t(app, "Chosen environment (unavailable)", &[]);

    let cannot = match &chosen {
        Some(Destination::Environment { environment_id }) => place.as_ref().filter(|_| {
            server::config(app, environment_id).is_some()
                && !server::capability(app, environment_id, "voiceTranscription")
        }),
        _ => None,
    };
    let about = if let Some(label) = cannot {
        let words = "{label} can’t transcribe audio locally. Choose another destination.";
        t(app, words, &[("label", label.as_str().into())])
    } else if let Some(label) = &default {
        let words = "Your first dictation uses {label}, so audio stays on this computer.";
        t(app, words, &[("label", label.as_str().into())])
    } else {
        t(app, "Where your speech is turned into text.", &[])
    };

    let mut trigger = Trigger {
        key: "voice-destination-button",
        label: t(app, "Transcribe with", &[]),
        name: t(app, "Off", &[]),
        via: None,
        icon: Some(Icon::MicOff),
        brand: None,
    };
    match (&chosen, &default) {
        (Some(Destination::Cloud { provider, .. }), _) => {
            trigger.name = cloud_label(provider).to_owned();
            let server = place.clone().unwrap_or_else(|| t(app, "unavailable environment", &[]));
            trigger.via = Some(server);
            trigger.icon = None;
            trigger.brand = Some(brand_of(provider));
        }
        (Some(_), _) => {
            trigger.name = place.clone().unwrap_or_else(gone);
            trigger.icon = Some(Icon::Monitor);
        }
        (None, Some(label)) => {
            trigger.name = label.clone();
            trigger.icon = Some(Icon::Monitor);
        }
        (None, None) if unset => trigger.name = t(app, "Not set", &[]),
        (None, None) => {}
    }

    let picker = menu(app, "voice-destination", trigger.build(app), |menu| {
        let choose = |to: Option<Destination>| {
            move |app: &mut App, tx: &mut Tx| {
                consent::choose(app, to.clone());
                tx.animated();
            }
        };
        let mut menu = menu.placement(Placement::BottomEnd).item(
            MenuItem::new(t(app, "Off", &[]))
                .key("off")
                .icon(Icon::MicOff)
                .radio(chosen.is_none() && !unset)
                .on_select(choose(None)),
        );
        let servers = servers(app);
        if !servers.is_empty() {
            menu = menu.separator().label(t(app, "On an environment", &[]));
        }
        for (id, label) in &servers {
            let to = Destination::Environment { environment_id: id.to_string() };
            let item = MenuItem::new(label).key(format!("on:{id}")).icon(Icon::Monitor);
            let on = chosen.as_ref() == Some(&to);
            menu = menu.item(item.radio(on).on_select(choose(Some(to))));
        }
        let mut listed = matches!(chosen, Some(Destination::Environment { .. })) && place.is_some();
        for (id, label) in &servers {
            if !server::capability(app, id, "cloudVoiceTranscription") {
                continue;
            }
            let via = t(app, "Cloud via {environment}", &[("environment", label.as_str().into())]);
            menu = menu.separator().label(via);
            for provider in PROVIDERS {
                let on = chosen
                    .as_ref()
                    .is_some_and(|to| to.provider() == Some(provider) && *to.environment() == **id);
                listed |= on;
                let id = id.clone();
                let item = MenuItem::new(cloud_label(provider))
                    .key(format!("{provider}:{id}"))
                    .brand(brand_of(provider))
                    .radio(on)
                    .on_select(move |app, tx| {
                        keys::open(app, tx, Purpose::Dictation, id.clone(), provider);
                    });
                menu = menu.item(item);
            }
        }
        if chosen.is_some() && !listed {
            menu = menu.separator().item(MenuItem::new(gone()).key("gone").radio(true));
        }
        menu
    });

    let manage = chosen.as_ref().filter(|_| place.is_some()).and_then(|to| {
        let (provider, id) = (to.provider()?, EnvironmentId::from(to.environment()));
        let provider = PROVIDERS.into_iter().find(|known| *known == provider)?;
        Some(manage(app, "voice-manage-key", move |app, tx| {
            keys::open(app, tx, Purpose::Dictation, id.clone(), provider);
        }))
    });
    device_row(app, "voice-transcription-destination", "Transcribe with", "", false, |_| {})
        .description(about)
        .control(rune::row().gap(4.0).items_center().child(picker).children(manage))
        .build(app)
}

pub fn manage(app: &App, key: &str, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let label = t(app, "Manage key", &[]);
    Button::icon(Icon::KeyRound, label.clone())
        .key(key)
        .ghost()
        .size(ButtonSize::Sm)
        .tooltip(label)
        .on_press(press)
        .build(app)
}

/// The server and model of an OpenRouter choice.
fn router(app: &App) -> Option<(EnvironmentId, String)> {
    let destination = consent::choice(app)??;
    let Destination::Cloud { environment_id, provider, model } = destination else { return None };
    let model = model.unwrap_or_else(|| DEFAULT_ROUTER_MODEL.to_owned());
    (provider == "openrouter").then(|| (environment_id.into(), model))
}

pub fn router_model(app: &App) -> Option<El> {
    let (server, current) = router(app)?;
    let listed = app.get::<VoicePage>().router.get(&server);
    let control = match listed {
        None | Some(Listed::Loading) => quiet(app, t(app, "Loading transcription models…", &[])),
        Some(Listed::Failed) => {
            let server = server.clone();
            Button::new(t(app, "Retry loading models", &[]))
                .key("voice-router-retry")
                .size(ButtonSize::Sm)
                .on_press(move |app, _| fetch(app, &server))
                .build(app)
        }
        Some(Listed::Ready(models)) => picker(app, server, &current, models),
    };
    let title = t_in(app, "speech-to-text model setting", "Model", &[]);
    let about = "The OpenRouter model that transcribes your dictation.";
    let row = t3_ui::SettingsRow::new("voice-router-model", title)
        .description(t(app, about, &[]))
        .locked(crate::pages::scoped::device_locked(app))
        .control(control);
    Some(row.build(app))
}

fn picker(app: &App, server: EnvironmentId, current: &str, models: &[Cloud]) -> El {
    let options = models.iter().map(|model| ComboboxOption::new(&model.id, &model.name));
    let known = models.iter().any(|model| model.id == current);
    let picker = SearchSelect::new("voice-router-model-select", t(app, "OpenRouter model", &[]))
        .options(options.collect())
        .current(current)
        .placeholder(current)
        .search_placeholder(t(app, "Search transcription models", &[]))
        .empty(t(app, "No transcription model matches.", &[]))
        .width(240.0)
        .on_change(move |app, model, tx| {
            consent::choose(
                app,
                Some(Destination::Cloud {
                    environment_id: server.to_string(),
                    provider: "openrouter".into(),
                    model: Some(model.to_owned()),
                }),
            );
            tx.animated();
        })
        .build(app);
    let below = if known {
        quiet(app, current.to_owned())
    } else {
        let words = "OpenRouter no longer lists {model}. Dictation stays off until you choose another model.";
        let words = t(app, words, &[("model", current.into())]);
        text(words).font(font::SMALL).color(app.colors.error).wrap().max_w(240.0).role("alert")
    };
    rune::col().gap(4.0).child(picker).child(below)
}

/// Reads OpenRouter's models once it is the one that transcribes.
pub fn load(app: &App) -> Option<El> {
    let (server, _) = router(app)?;
    let key = format!("voice-router:{server}");
    app.environments.contains_key(&server).then(|| on_open(key, move |app, _| fetch(app, &server)))
}

fn fetch(app: &mut App, server: &EnvironmentId) {
    let known = state(app).router.entry(server.clone()).or_default();
    if matches!(known, Listed::Failed) {
        *known = Listed::Loading;
    }
    let of = server.clone();
    let path = "/api/voice/cloud/openrouter/models";
    http::call(app, server, "GET", path, Body::Empty, SHORT, move |app, _, result| {
        let models = result.ok().and_then(|mut answer| {
            serde_json::from_value::<Vec<Cloud>>(answer["models"].take()).ok()
        });
        let known = state(app).router.entry(of).or_default();
        match models {
            Some(models) => *known = Listed::Ready(models),
            None if !matches!(known, Listed::Ready(_)) => *known = Listed::Failed,
            None => {}
        }
    });
}
