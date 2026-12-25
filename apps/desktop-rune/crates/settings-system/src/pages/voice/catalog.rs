//! The speech models of one server, and the changes the page asks it for.

use std::time::Duration;

use rune::Tx;
use serde_json::{Value, json};
use t3_core::{App, EnvironmentId, Route};
use t3_prefs::t;
use t3_ui::{Toast, after, toast};

use super::state;
use crate::http::{self, Body, Failure, LONG, SHORT};
use crate::voice::remember_status;
use crate::voice::speech::{SpeechModel, SpeechStatus};

const SECOND: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Catalog {
    pub status: Option<SpeechStatus>,
    pub models: Vec<SpeechModel>,
    failed: bool,
    busy: bool,
    /// A download that was asked for and may not show in `models` yet.
    pub requested: Option<String>,
    /// Late answers to an earlier question are dropped.
    revision: u64,
    following: bool,
}

impl Catalog {
    pub fn loading(&self) -> bool {
        self.status.is_none() && !self.failed
    }

    fn downloading(&self) -> bool {
        self.requested.is_some() || self.models.iter().any(SpeechModel::working)
    }

    /// Whether another change has to wait.
    pub fn locked(&self) -> bool {
        self.busy || self.downloading()
    }

    pub fn can_cancel(&self) -> bool {
        !self.busy
    }

    /// `loaded`, `unloaded` or `busy`, from servers that tell.
    pub fn load_state(&self) -> Option<&str> {
        self.status.as_ref()?.model_load_state.as_deref()
    }

    /// The model as it stands, counting a download that has only been asked for.
    pub fn state<'a>(&self, model: &'a SpeechModel) -> &'a str {
        let asked = self.requested.as_ref() == Some(&model.id);
        if asked && model.state == "downloadable" { "downloading" } else { &model.state }
    }
}

fn catalog<'a>(app: &'a mut App, environment: &EnvironmentId) -> &'a mut Catalog {
    state(app).catalogs.entry(environment.clone()).or_default()
}

/// What went wrong, in words for a person.
pub fn words(app: &App, failure: &Failure) -> String {
    match failure.reason.as_str() {
        "speech_model_unmatched" => t(
            app,
            "No file at that path matches a supported model variant that is not installed yet.",
            &[],
        ),
        "speech_busy" => t(
            app,
            "Only one model can be downloaded or changed at a time. Wait for the current one to finish, then try again.",
            &[],
        ),
        _ if failure.message.is_empty() => t(app, "An error occurred.", &[]),
        _ => failure.message.clone(),
    }
}

fn say(app: &mut App, tx: &mut Tx, title: &str, failure: &Failure) {
    let (title, why) = (t(app, title, &[]), words(app, failure));
    toast(app, tx, Toast::error(title).description(why));
}

/// Asks what the server has. Benchmarks do not change, so `progress` leaves them out.
pub fn refresh(app: &mut App, environment: &EnvironmentId, progress: bool) {
    let state = catalog(app, environment);
    state.revision += 1;
    let (revision, of) = (state.revision, environment.clone());
    let failed = move |app: &mut App, tx: &mut Tx, of: &EnvironmentId, why: &Failure| {
        if catalog(app, of).revision == revision && !progress {
            catalog(app, of).failed = true;
            say(app, tx, "Could not load transcription models", why);
        }
        follow(app, of);
    };
    http::call(
        app,
        environment,
        "GET",
        "/api/voice/status",
        Body::Empty,
        SHORT,
        move |app, tx, r| {
            let status = match r.map(serde_json::from_value::<SpeechStatus>) {
                Ok(Ok(status)) => status,
                Ok(Err(_)) => return failed(app, tx, &of, &Failure::default()),
                Err(why) => return failed(app, tx, &of, &why),
            };
            let path =
                if progress { "/api/voice/models" } else { "/api/voice/models?benchmarks=1" };
            let from = of.clone();
            http::call(app, &from, "GET", path, Body::Empty, SHORT, move |app, tx, r| {
                let models = match r.map(|mut it| serde_json::from_value(it["models"].take())) {
                    Ok(Ok(models)) => models,
                    Ok(Err(_)) => return failed(app, tx, &of, &Failure::default()),
                    Err(why) => return failed(app, tx, &of, &why),
                };
                remember_status(app, &of, status.clone());
                let state = catalog(app, &of);
                if state.revision == revision {
                    state.accept(status, models);
                    tx.animated();
                }
                follow(app, &of);
            });
        },
    );
}

impl Catalog {
    fn accept(&mut self, status: SpeechStatus, mut models: Vec<SpeechModel>) {
        for model in models.iter_mut().filter(|model| model.benchmark.is_none()) {
            let known = self.models.iter_mut().find(|known| known.id == model.id);
            model.benchmark = known.and_then(|known| known.benchmark.take());
        }
        self.failed = false;
        self.status = Some(status);
        self.models = models;
    }
}

/// Asks again each second for as long as something downloads and the page is there to show it.
fn follow(app: &mut App, environment: &EnvironmentId) {
    let shown = app.route == Route::Settings("voice");
    let state = catalog(app, environment);
    if state.following || !shown || !state.downloading() {
        return;
    }
    state.following = true;
    let of = environment.clone();
    after(app, SECOND, move |app, _| {
        catalog(app, &of).following = false;
        refresh(app, &of, true);
    });
}

/// Changes something on the server, then reads the models again. `failed` titles the toast.
pub fn change(
    app: &mut App,
    environment: &EnvironmentId,
    failed: &'static str,
    path: &'static str,
    body: Value,
) {
    catalog(app, environment).busy = true;
    let of = environment.clone();
    http::call(app, environment, "POST", path, Body::Json(body), LONG, move |app, tx, result| {
        catalog(app, &of).busy = false;
        if let Err(why) = result {
            say(app, tx, failed, &why);
        }
        refresh(app, &of, false);
    });
}

pub fn select(app: &mut App, environment: &EnvironmentId, model: &str) {
    let body = json!({"modelId": model});
    change(app, environment, "Could not select the model", "/api/voice/models/select", body);
}

/// `then_use` also makes it the model that transcribes, when the server did not.
pub fn download(app: &mut App, environment: &EnvironmentId, model: &str, then_use: bool) {
    catalog(app, environment).requested = Some(model.to_owned());
    follow(app, environment);
    let (of, id) = (environment.clone(), model.to_owned());
    let (path, body) = ("/api/voice/models/download", Body::Json(json!({"modelId": model})));
    http::call(app, environment, "POST", path, body, LONG, move |app, tx, result| {
        catalog(app, &of).requested = None;
        let models = match result {
            Ok(mut answer) => answer["models"].take(),
            Err(why) => {
                say(app, tx, "Could not download the model", &why);
                Value::Null
            }
        };
        let models: Vec<SpeechModel> = serde_json::from_value(models).unwrap_or_default();
        let ready = models.iter().any(|it| it.id == id && it.installed() && !it.active);
        if then_use && ready {
            select(app, &of, &id);
        } else {
            refresh(app, &of, false);
        }
    });
}

/// Reads only whether a model sits in memory, which changes by itself.
pub fn check_memory(app: &mut App, environment: &EnvironmentId) {
    let of = environment.clone();
    http::call(
        app,
        environment,
        "GET",
        "/api/voice/status",
        Body::Empty,
        SHORT,
        move |app, tx, r| {
            let state = r.ok().and_then(|it| serde_json::from_value::<SpeechStatus>(it).ok());
            let state = state.and_then(|status| status.model_load_state);
            let known =
                catalog(app, &of).status.as_mut().map(|status| &mut status.model_load_state);
            match known {
                Some(known) if *known != state => *known = state,
                _ => tx.live_only(),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_keeps_the_benchmarks_it_leaves_out() {
        let model = |extra: Value| {
            let mut model = json!({
                "id": "a", "name": "A", "description": "", "size": 100, "languages": ["en"],
                "active": false, "state": "downloading",
            });
            model.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<SpeechModel>(model).unwrap()
        };
        let scored = json!({"benchmark": {"accuracy": {}, "secondsPer30s": {"cpu": 2.0}}});
        let mut catalog = Catalog::default();
        catalog.accept(SpeechStatus::default(), vec![model(scored)]);
        catalog.accept(SpeechStatus::default(), vec![model(json!({"downloaded": 50}))]);
        assert!(catalog.models[0].benchmark.is_some());
        assert_eq!(catalog.models[0].percent(), 50);
        assert!(catalog.locked());
    }
}
